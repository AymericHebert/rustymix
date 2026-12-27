//! Puts the engine (the `engine` crate, a DLL carried in this executable) on a headset and a microphone, takes it off again and
//! tells how it is doing. Changing anything needs the administrator, so the app starts a copy of itself for that:
//! `rustymix.exe --engine [device GUIDs that shall have it]`, after which exactly those have it.
//!
//! Windows keeps the effects of each device in the registry, one class per slot. The engine takes a slot, notes what was there
//! and runs that first. The registry and permission handling is adapted from rustyeq by Özer Güzel (gelenmedya),
//! <https://github.com/gelenmedya/rustyeq>, MIT license.
use crate::shared::{Health, Shared};
use crate::studio::MIC;
use rustymix_sound::place;
use rustymix_sound::{Settings, Voice};
use std::collections::HashMap;
use std::os::windows::ffi::OsStrExt;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::Media::Audio::*;
use windows::Win32::Security::Authorization::*;
use windows::Win32::Security::*;
use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree};
use windows::Win32::System::Services::*;
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetExitCodeProcess, INFINITE, OpenProcessToken, WaitForSingleObject,
};
use windows::Win32::UI::Shell::{SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW};
use windows::core::{HRESULT, HSTRING, PCWSTR, PWSTR, w};
use windows_registry::{Key, LOCAL_MACHINE};

static ENGINE: &[u8] = include_bytes!(env!("RUSTYMIX_ENGINE"));

const ROOT_PARENT: &str = r"SOFTWARE\RustyMix";
const ROOT: &str = r"SOFTWARE\RustyMix\Engine";
/// Why the last setup failed. (Not a file: anyone could point one somewhere else, and this is written as administrator.)
const MESSAGE: &str = "SetupError";
const VERSION: &str = "Version";
const SLOT: &str = "Slot";
/// Notes of what else was changed on the device, to be undone.
const ADDED_MODES: &str = "AddedModes";
const ORIGINAL_MODES: &str = "OriginalModes";
const ADDED_KEY: &str = "AddedKey";
const ENHANCEMENTS_WERE_OFF: &str = "EnhancementsWereOff";
const UNPROTECTED: &str = "Unprotected";

const MMDEVICES: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\MMDevices\Audio";
const AUDIO: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Audio";
/// Lets Windows load effects that Microsoft has not signed.
const PROTECTED: &str = "DisableProtectedAudioDG";
const CLASSES: &str = r"SOFTWARE\Classes\CLSID";
const EFFECTS: &str = r"SOFTWARE\Classes\AudioEngine\AudioProcessingObjects";
const ENHANCEMENTS_OFF: &str = "{1da5d803-d492-4edd-8c23-e0c0ffee7f0e},5";
/// What programs may use a device for. A stream of a kind that is not listed goes past the effect. (There is also "raw", for
/// programs that ask for sound without effects.)
const MODES: [&str; 6] = [
    "{C18E2F7E-933D-4965-B7D1-1EEF228D2AF3}", // default
    "{98951333-B9CD-48B1-A0A3-FF40682D73F7}", // calls
    "{FC1CFC9B-B9D6-4CFA-B5E0-4BB2166878B2}", // speech recognition
    "{4780004E-7133-41D8-8C74-660DADD2C0EE}", // media
    "{B26FEB0D-EC94-477C-9494-D1AB8E753F6E}", // movies
    "{9CF2A70B-F377-403B-BD6B-360863E0355C}", // notifications
];
/// The slots, in the order they are tried. 7 is everything the device plays, 6 everything of one kind, 5 one app's stream; 2 and
/// 1 are what older drivers have for 7 and 5. Which of them work depends on the driver and on Windows. `own` tells which slots
/// the device came with something in.
fn slots(mic: bool, own: impl Fn(u32) -> bool) -> &'static [u32] {
    // Anything in a new slot makes Windows forget the old ones, and with them what the driver has there.
    let old = (own(1) || own(2)) && !(5..=7).any(own);
    match (mic, old) {
        (true, true) => &[1],
        (true, false) => &[5, 6, 7, 1],
        (false, true) => &[2, 1],
        (false, false) => &[7, 6, 5, 2, 1],
    }
}
/// [`slots`] for a device that does not have the engine.
fn slots_of(guid: &str) -> &'static [u32] {
    let found = endpoint(guid);
    let effects = found.as_ref().and_then(|(key, _)| LOCAL_MACHINE.open(format!(r"{key}\FxProperties")).ok());
    let own = |slot| effects.as_ref().is_some_and(|e| in_slot(e, slot));
    slots(found.as_ref().is_some_and(|(_, mic)| *mic), own)
}
fn in_slot(effects: &Key, slot: u32) -> bool {
    effects.get_string(slot_value(slot)).is_ok_and(|c| !c.trim_matches(['{', '}', '0', '-']).is_empty())
        || slot > 2 && effects.get_type(list_value(slot)).is_ok()
}

fn slot_value(slot: u32) -> String {
    format!("{{d04e05a6-594b-4fb6-a80d-01af5eed7d1d}},{slot}")
}
/// Newer drivers list several effects per slot, and Windows then ignores the plain slot.
fn list_value(slot: u32) -> String {
    slot_value(slot + 8)
}
fn modes_value(slot: u32) -> String {
    format!("{{d3993a3f-99c2-4402-b5ec-a92a0367664b}},{slot}")
}

type Done<T = ()> = Result<T, String>;
trait Say<T> {
    fn say(self, doing: &str) -> Done<T>;
}
impl<T, E: std::fmt::Display> Say<T> for Result<T, E> {
    fn say(self, doing: &str) -> Done<T> {
        self.map_err(|e| format!("{doing}: {e}"))
    }
}

/// `(endpoint key, is a microphone)`
fn endpoint(guid: &str) -> Option<(String, bool)> {
    [("Render", false), ("Capture", true)].into_iter().find_map(|(flow, mic)| {
        let key = format!(r"{MMDEVICES}\{flow}\{guid}");
        LOCAL_MACHINE.open(&key).is_ok().then_some((key, mic))
    })
}
fn note(guid: &str) -> String {
    format!(r"{}\{guid}", place::DEVICES)
}
fn is_ours(class: &str) -> bool {
    class.trim().eq_ignore_ascii_case(&place::clsid())
}

/// Whether the engine is in its slot on this device.
fn holds(effects: &Key, slot: u32) -> bool {
    effects.get_string(slot_value(slot)).is_ok_and(|c| is_ours(&c))
        || effects.get_multi_string(list_value(slot)).is_ok_and(|l| l.iter().any(|c| is_ours(c)))
}

// ------------------------------------------------------------------------------------------------ seen from the app

fn health(device: &str) -> Health {
    let Some(guid) = place::guid(device) else { return Health::Absent };
    let Ok(note) = LOCAL_MACHINE.open(note(&guid)) else { return Health::Absent };
    let effects = endpoint(&guid).and_then(|(key, _)| LOCAL_MACHINE.open(format!(r"{key}\FxProperties")).ok());
    let in_slot = |e: &Key| note.get_u32(SLOT).is_ok_and(|slot| holds(e, slot));
    let Some(effects) = effects.filter(in_slot) else { return Health::Broken("Another program or a driver update took it out") };
    if effects.get_u32(ENHANCEMENTS_OFF) == Ok(1) {
        return Health::Broken("Audio enhancements are off for this device in Windows' sound settings");
    }
    let unprotected = LOCAL_MACHINE.open(AUDIO).and_then(|k| k.get_u32(PROTECTED)) == Ok(1);
    if !unprotected || !place::program().join(place::DLL).is_file() {
        return Health::Broken("Windows no longer loads it");
    }
    if LOCAL_MACHINE.open(ROOT).and_then(|k| k.get_string(VERSION)).ok().as_deref() != Some(place::VERSION) {
        return Health::Outdated;
    }
    let status = std::fs::read(place::status(&guid)).ok().and_then(|t| serde_json::from_slice(&t).ok());
    status.map_or(Health::Waiting, Health::Working)
}

/// The devices that the engine was put on.
fn placed() -> Vec<String> {
    LOCAL_MACHINE.open(place::DEVICES).and_then(|k| Ok(k.keys()?.collect())).unwrap_or_default()
}

/// Keeps the engine's settings files as the user has set things.
#[derive(Default)]
pub struct Feeder {
    /// What the files say, by device. `None` for no file.
    files: HashMap<String, Option<Settings>>,
    /// The devices that have the engine, and whether each is a microphone.
    placed: Vec<(String, bool)>,
    /// The output and the microphone that were looked at.
    seen: [String; 2],
}
impl Feeder {
    /// `look` also checks how the engine is doing.
    pub fn feed(&mut self, shared: &Shared, studio: &crate::studio::Studio, look: bool) {
        let chosen = [&studio.headset.output, &studio.strips[MIC].source];
        let look = look || self.seen.each_ref() != chosen;
        if look {
            self.seen = chosen.map(String::clone);
            let device = |g: String| (g.to_ascii_lowercase(), endpoint(&g).is_some_and(|(_, mic)| mic));
            self.placed = placed().into_iter().map(device).collect();
            let health = chosen.map(|d| health(d));
            let mut s = shared.lock();
            s.engine = health;
            s.engine_on = self.placed.iter().map(|(guid, _)| guid.clone()).collect();
        }
        let mic = place::guid(chosen[1]);
        let settings = |(guid, is_mic): &(String, bool)| {
            if mic.as_ref() == Some(guid) {
                // (level and mute are the device's own there)
                let voice = Voice { volume: 1., muted: false, ..studio.voice.clone() };
                return Some(Settings { strip: studio.strips[MIC].clone(), voice: Some(voice) });
            }
            // A microphone that was chosen before keeps the engine until the next setup, but not the sound.
            if *is_mic {
                return None;
            }
            // Every output goes on with its own. One that was set up but never chosen since sounds as it would if it were now:
            // like the one shown (see `Studio::choose_output`).
            let strip = studio.output(guid).unwrap_or(&studio.headset);
            Some(Settings { strip: strip.clone(), voice: None })
        };
        let mut wanted: HashMap<_, _> = self.placed.iter().map(|d| (d.0.clone(), settings(d))).collect();
        for guid in self.files.keys() {
            wanted.entry(guid.clone()).or_insert(None);
        }
        for (guid, settings) in wanted {
            let path = place::settings(&guid);
            if self.files.get(&guid) == Some(&settings) && !(look && settings.is_some() && !path.exists()) {
                continue;
            }
            let done = match &settings {
                Some(s) => place::write(&path, s),
                None => std::fs::remove_file(&path),
            };
            match done {
                Err(e) if settings.is_some() => log::warn!("engine settings: {e}"),
                _ => _ = self.files.insert(guid, settings),
            }
        }
    }
    /// Leaves the sound alone from now on.
    pub fn stop(&self) {
        for guid in self.files.keys() {
            let _ = std::fs::remove_file(place::settings(guid));
        }
    }
}

/// The devices that shall have the engine when `guid` gets it (`on`) or loses it. Every output keeps it, but there is only one
/// microphone. `placed` tells of each device that has it now whether it is a microphone.
fn after(placed: Vec<(String, bool)>, guid: &str, mic: bool, on: bool) -> Vec<String> {
    let stays = |(g, m): (String, bool)| (!g.eq_ignore_ascii_case(guid) && !(mic && m)).then_some(g);
    placed.into_iter().filter_map(stays).chain(on.then(|| guid.to_string())).collect()
}

/// Asks Windows, and through it the user, to let the engine be put on this device or taken off it.
pub fn request(shared: Shared, device: String, on: bool) {
    if std::mem::replace(&mut shared.lock().setting_up, true) {
        return;
    }
    shared.lock().setup_error = None;
    std::thread::spawn(move || {
        let result = place::guid(&device).ok_or("This is not a device".to_string()).and_then(|guid| {
            let mic = endpoint(&guid).is_some_and(|(_, mic)| mic);
            // (one that is gone for good would stop the setup, and is only forgotten)
            let placed = placed().into_iter().filter_map(|g| endpoint(&g).map(|(_, mic)| (g, mic))).collect();
            elevated(&format!("--engine {}", after(placed, &guid, mic, on).join(" ")))
        });
        let mut s = shared.lock();
        s.setting_up = false;
        s.audio_restarted = true;
        s.setup_error = result.err();
    });
}

/// Whether there is anything of the engine on this PC, also what a setup that failed has left.
fn remains() -> bool {
    let keys = [ROOT_PARENT.into(), format!(r"{CLASSES}\{}", place::clsid()), format!(r"{EFFECTS}\{}", place::clsid())];
    keys.iter().any(|k| LOCAL_MACHINE.open(k).is_ok()) || place::program().exists() || place::data().exists()
}
/// Takes the engine off every device and out of Windows. Asks the user only if there is something to take out.
pub fn remove_all() -> Done {
    if !remains() {
        return Ok(());
    }
    elevated("--engine")?;
    if remains() {
        return Err("Windows still holds on to a part of the engine. Restart the PC and uninstall again".into());
    }
    Ok(())
}

fn elevated(arguments: &str) -> Done {
    let exe = std::env::current_exe().say("finding RustyMix")?;
    let (file, arguments) = (HSTRING::from(exe.as_path()), HSTRING::from(arguments));
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
        lpVerb: w!("runas"),
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: PCWSTR(arguments.as_ptr()),
        ..Default::default()
    };
    let mut code = 1;
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        if let Err(e) = ShellExecuteExW(&mut info) {
            let refused = e.code() == HRESULT::from_win32(ERROR_CANCELLED.0);
            return Err(if refused { "Windows was not given permission, so nothing changed".into() } else { e.message() });
        }
        WaitForSingleObject(info.hProcess, INFINITE);
        let _ = GetExitCodeProcess(info.hProcess, &mut code);
        let _ = CloseHandle(info.hProcess);
    }
    if code == 0 {
        return Ok(());
    }
    let message = LOCAL_MACHINE.open(ROOT_PARENT).and_then(|k| k.get_string(MESSAGE));
    Err(message.unwrap_or_else(|_| format!("The setup stopped ({code:X})")))
}

// ------------------------------------------------------------------------------------------------ as administrator

/// The other side of [`request`]. Gives the exit code.
pub fn main(devices: &[String]) -> i32 {
    let result = apply(devices);
    if let Err(e) = &result {
        eprintln!("{e}");
        let _ = LOCAL_MACHINE.create(ROOT_PARENT).and_then(|k| k.set_string(MESSAGE, e));
    } else if let Ok(key) = LOCAL_MACHINE.options().read().write().open(ROOT_PARENT) {
        let _ = key.remove_value(MESSAGE);
    }
    result.is_err() as i32
}

fn apply(devices: &[String]) -> Done {
    if !is_elevated() {
        return Err("This needs the administrator".into());
    }
    let mut wanted = Vec::new();
    for device in devices {
        let guid = place::guid(device).ok_or(format!("{device} is not a device"))?;
        let (_, mic) = endpoint(&guid).ok_or("The device is no longer there")?;
        // (what cannot be used now says nothing about the engine later)
        let usable = use_device(&guid, mic).is_ok();
        // One that has the engine and is fine is none of this setup's business.
        let fine = matches!(health(&guid), Health::Waiting | Health::Working(_));
        wanted.push((guid, mic, usable, fine));
    }
    let placed = placed();

    let audio = Paused::begin()?;
    for guid in placed.iter().filter(|g| !wanted.iter().any(|(w, ..)| w.eq_ignore_ascii_case(g))) {
        take_off(guid)?;
    }
    if wanted.is_empty() {
        unregister()?;
        audio.end()?;
        remove_files();
        return Ok(());
    }
    make_folders()?;
    register()?;
    for (guid, ..) in &wanted {
        // One that is in place stays in the slot that worked.
        if matches!(health(guid), Health::Absent | Health::Broken(_)) {
            take_off(guid)?;
            put_on(guid, slots_of(guid)[0])?;
        }
        let _ = std::fs::remove_file(place::status(guid));
    }
    audio.end()?;

    let mut failed = Ok(());
    // (a kept one may need longer than this to come back, such as a wireless headset, and must not lose the engine for it)
    for (guid, mic, usable, _) in wanted.iter().filter(|(.., fine)| !fine) {
        while !works(guid, *mic, *usable) {
            let slot = LOCAL_MACHINE.open(note(guid)).and_then(|k| k.get_u32(SLOT)).say("reading the setup")?;
            let audio = Paused::begin()?;
            take_off(guid)?;
            let next = slots_of(guid).iter().skip_while(|s| **s != slot).nth(1);
            if let Some(next) = next {
                put_on(guid, *next)?;
            } else {
                failed = Err("Windows does not load the engine for this device. Its settings are back as they were".into());
                if LOCAL_MACHINE.open(place::DEVICES).and_then(|k| Ok(k.keys()?.count())).unwrap_or(0) == 0 {
                    unregister()?;
                }
            }
            audio.end()?;
            if next.is_none() {
                break;
            }
        }
    }
    failed
}

fn put_on(guid: &str, slot: u32) -> Done {
    let (endpoint, _) = endpoint(guid).ok_or("The device is no longer there")?;
    let path = format!(r"{endpoint}\FxProperties");
    let note = LOCAL_MACHINE.create(note(guid)).say("noting the device")?;
    if LOCAL_MACHINE.open(&path).is_err() {
        note.set_u32(ADDED_KEY, 1).say("noting the device")?;
    }
    let effects = writable(&endpoint, &path)?;
    let (plain, list) = (slot_value(slot), list_value(slot));
    let classes = effects.get_multi_string(&list).ok().filter(|_| slot > 2);
    let original = if classes.is_some() { String::new() } else { effects.get_string(&plain).unwrap_or_default() };
    // The notes first: whatever fails after them can be undone.
    note.set_string(place::ORIGINAL, if is_ours(&original) { "" } else { &original }).say("noting the device's effect")?;
    note.set_u32(SLOT, slot).say("noting the slot")?;
    match classes {
        Some(mut classes) => {
            classes.retain(|c| !is_ours(c));
            classes.push(place::clsid());
            effects.set_multi_string(list, &classes)
        }
        None => effects.set_string(plain, place::clsid()),
    }
    .say("adding the engine to the device")?;
    let modes = modes_value(slot);
    if slot > 2 {
        let before = effects.get_multi_string(&modes);
        let mut now = before.as_ref().cloned().unwrap_or_default();
        now.extend(MODES.iter().filter(|m| !now.iter().any(|n| n.eq_ignore_ascii_case(m))).map(|m| m.to_string()).collect::<Vec<_>>());
        match &before {
            Err(_) => note.set_u32(ADDED_MODES, 1),
            Ok(before) => note.set_multi_string(ORIGINAL_MODES.to_string(), before),
        }
        .say("noting the modes")?;
        effects.set_multi_string(modes, &now).say("adding the engine's modes")?;
    }
    if effects.get_u32(ENHANCEMENTS_OFF) == Ok(1) {
        note.set_u32(ENHANCEMENTS_WERE_OFF, 1).say("noting the enhancements")?;
        effects.remove_value(ENHANCEMENTS_OFF).say("turning on audio enhancements")?;
    }
    Ok(())
}

fn take_off(guid: &str) -> Done {
    if let Ok(note) = LOCAL_MACHINE.open(note(guid))
        && let Ok(slot) = note.get_u32(SLOT)
        && let Some((endpoint, _)) = endpoint(guid)
    {
        let path = format!(r"{endpoint}\FxProperties");
        let effects = writable(&endpoint, &path)?;
        let (plain, list) = (slot_value(slot), list_value(slot));
        // Only what still holds the engine is put back: if another program was there since, it is that program's now.
        if effects.get_string(&plain).is_ok_and(|c| is_ours(&c)) {
            match note.get_string(place::ORIGINAL).ok().filter(|o| !o.is_empty()) {
                Some(original) => effects.set_string(plain, original),
                None => effects.remove_value(plain),
            }
            .say("putting the device's effect back")?;
        }
        if let Ok(mut classes) = effects.get_multi_string(&list)
            && classes.iter().any(|c| is_ours(c))
        {
            classes.retain(|c| !is_ours(c));
            effects.set_multi_string(list, &classes).say("putting the device's effects back")?;
        }
        if note.get_u32(ADDED_MODES).is_ok() {
            effects.remove_value(modes_value(slot)).say("removing the engine's modes")?;
        } else if let Ok(before) = note.get_multi_string(ORIGINAL_MODES) {
            effects.set_multi_string(modes_value(slot), &before).say("putting the device's modes back")?;
        }
        if note.get_u32(ENHANCEMENTS_WERE_OFF).is_ok() {
            effects.set_u32(ENHANCEMENTS_OFF, 1).say("turning audio enhancements back off")?;
        }
        // Unless somebody else has put something in it since.
        let empty = effects.values().is_ok_and(|mut v| v.next().is_none()) && effects.keys().is_ok_and(|mut k| k.next().is_none());
        drop(effects);
        if note.get_u32(ADDED_KEY).is_ok() && empty {
            let _ = LOCAL_MACHINE.remove_tree(path);
        }
    }
    let _ = std::fs::remove_file(place::settings(guid));
    let _ = std::fs::remove_file(place::status(guid));
    match LOCAL_MACHINE.remove_tree(note(guid)) {
        Err(e) if e.code() != HRESULT::from_win32(ERROR_FILE_NOT_FOUND.0) => Err(e).say("forgetting the device"),
        _ => Ok(()),
    }
}

fn register() -> Done {
    let dll = install_dll()?;
    let class = format!(r"{CLASSES}\{}", place::clsid());
    let key = LOCAL_MACHINE.create(&class).say("registering the engine")?;
    key.set_string("", place::NAME).say("registering the engine")?;
    let key = LOCAL_MACHINE.create(format!(r"{class}\InprocServer32")).say("registering the engine")?;
    key.set_string("", dll).say("registering the engine")?;
    key.set_string("ThreadingModel", "Both").say("registering the engine")?;
    let key = LOCAL_MACHINE.create(format!(r"{EFFECTS}\{}", place::clsid())).say("registering the effect")?;
    let texts = [
        ("FriendlyName", place::NAME),
        ("Copyright", "RustyMix"),
        ("APOInterface0", "{FD7F2B29-24D0-4B5C-B177-592C39F9CA10}"), // IAudioProcessingObject
    ];
    for (name, value) in texts {
        key.set_string(name, value).say("registering the effect")?;
    }
    // Works in place, on sound whose layout and rate it does not change.
    let numbers = [("MajorVersion", 1), ("MinorVersion", 0), ("Flags", 15), ("MaxInstances", u32::MAX), ("NumAPOInterfaces", 1)];
    let connections = ["MinInputConnections", "MaxInputConnections", "MinOutputConnections", "MaxOutputConnections"];
    for (name, value) in numbers.into_iter().chain(connections.map(|c| (c, 1))) {
        key.set_u32(name, value).say("registering the effect")?;
    }
    let root = LOCAL_MACHINE.create(ROOT).say("noting the version")?;
    let audio = LOCAL_MACHINE.create(AUDIO).say("opening the audio settings")?;
    if audio.get_u32(PROTECTED) != Ok(1) {
        root.set_u32(UNPROTECTED, 1).say("noting the audio settings")?;
        audio.set_u32(PROTECTED, 1).say("allowing the engine")?;
    }
    root.set_string(VERSION, place::VERSION).say("noting the version")
}

fn unregister() -> Done {
    // Another program of this kind, installed since, needs Windows as open as this one did.
    let others = [r"SOFTWARE\EqualizerAPO", r"SOFTWARE\rustyeq\Engine"].iter().any(|k| LOCAL_MACHINE.open(k).is_ok());
    if LOCAL_MACHINE.open(ROOT).is_ok_and(|k| k.get_u32(UNPROTECTED).is_ok())
        && !others
        && let Ok(audio) = LOCAL_MACHINE.create(AUDIO)
    {
        audio.remove_value(PROTECTED).say("protecting Windows' audio again")?;
    }
    for key in [format!(r"{CLASSES}\{}", place::clsid()), format!(r"{EFFECTS}\{}", place::clsid()), ROOT_PARENT.into()] {
        if LOCAL_MACHINE.open(&key).is_ok() {
            LOCAL_MACHINE.remove_tree(key).say("removing the engine's registration")?;
        }
    }
    Ok(())
}

/// Writes the DLL out. One that some program still has open cannot be overwritten, but it can be moved aside.
fn install_dll() -> Done<String> {
    let folder = place::program();
    let dll = folder.join(place::DLL);
    std::fs::create_dir_all(&folder).say("creating the engine's folder")?;
    for old in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
        if old.path() != dll {
            let _ = std::fs::remove_file(old.path());
        }
    }
    if std::fs::read(&dll).is_ok_and(|now| now == ENGINE) {
        return Ok(dll.display().to_string());
    }
    if dll.exists() {
        let aside = (0..).map(|i| folder.join(format!("old{i}"))).find(|p| !p.exists()).unwrap();
        std::fs::rename(&dll, aside).say("moving the old engine aside")?;
    }
    std::fs::write(&dll, ENGINE).say("writing the engine")?;
    Ok(dll.display().to_string())
}

fn remove_files() {
    for folder in [place::program(), place::data()] {
        // (audiodg.exe can take a moment to let go)
        for _ in 0..20 {
            if !folder.exists() || std::fs::remove_dir_all(&folder).is_ok() {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        let _ = std::fs::remove_dir(folder.with_file_name(""));
    }
}

/// The folder that the app and the engine share: Windows' audio process (LOCAL SERVICE) and whoever is signed in may write.
fn make_folders() -> Done {
    let data = place::data();
    for folder in [data.parent().unwrap(), &data, &data.join("status")] {
        // Anyone may create folders there, also one that leads elsewhere. Do not open that up.
        if std::fs::symlink_metadata(folder).is_ok_and(|m| m.is_symlink()) {
            return Err(format!("{} leads to another folder. Remove it first", folder.display()));
        }
        std::fs::create_dir_all(folder).say("creating the settings folder")?;
    }
    let rights = w!("D:(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;0x1301bf;;;LS)(A;OICI;0x1301bf;;;IU)");
    unsafe {
        let mut described = PSECURITY_DESCRIPTOR::default();
        ConvertStringSecurityDescriptorToSecurityDescriptorW(rights, SDDL_REVISION_1, &mut described, None)
            .say("reading the folder's rights")?;
        let (mut present, mut defaulted, mut list) = (false.into(), false.into(), std::ptr::null_mut());
        GetSecurityDescriptorDacl(described, &mut present, &mut list, &mut defaulted).say("reading the folder's rights")?;
        let path: Vec<u16> = data.as_os_str().encode_wide().chain([0]).collect();
        let what = DACL_SECURITY_INFORMATION | UNPROTECTED_DACL_SECURITY_INFORMATION;
        let done = SetNamedSecurityInfoW(PCWSTR(path.as_ptr()), SE_FILE_OBJECT, what, None, None, Some(list), None);
        let _ = LocalFree(Some(HLOCAL(described.0)));
        done.ok().say("setting the folder's rights")
    }
}

const READ: u32 = 0x20019;
const SET_VALUE: u32 = 2;

/// Opens the device's effects for writing. Windows owns them, and on some PCs even the administrator has to take them first.
fn writable(endpoint: &str, path: &str) -> Done<Key> {
    let open = || LOCAL_MACHINE.options().access(READ | SET_VALUE).open(path);
    if LOCAL_MACHINE.open(path).is_err() {
        // A device that never had an effect.
        let create = || LOCAL_MACHINE.options().read().write().create().open(path);
        return create().or_else(|_| take_ownership(endpoint).and_then(|_| create().say("creating the device's effects")));
    }
    open().or_else(|_| take_ownership(path).and_then(|_| open().say("opening the device's effects")))
}

/// Makes the administrators the owner of a key and lets them write to it.
fn take_ownership(path: &str) -> Done {
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY, &mut token).say("reading my rights")?;
        let mut privilege = LUID_AND_ATTRIBUTES { Attributes: SE_PRIVILEGE_ENABLED, ..Default::default() };
        LookupPrivilegeValueW(None, w!("SeTakeOwnershipPrivilege"), &mut privilege.Luid).say("finding a right")?;
        let privileges = TOKEN_PRIVILEGES { PrivilegeCount: 1, Privileges: [privilege] };
        let taken = AdjustTokenPrivileges(token, false, Some(&privileges), 0, None, None);
        let _ = CloseHandle(token);
        taken.say("using a right")?;

        let mut admins = PSID::default();
        ConvertStringSidToSidW(w!("S-1-5-32-544"), &mut admins).say("finding the administrators")?;
        let (owner, rights) = (0x80000, 0x40000 | 0x20000); // WRITE_OWNER, WRITE_DAC | READ_CONTROL
        let key = LOCAL_MACHINE.options().access(owner).open(path).say("taking the device's effects")?;
        SetSecurityInfo(HANDLE(key.as_raw()), SE_REGISTRY_KEY, OWNER_SECURITY_INFORMATION, Some(admins), None, None, None)
            .ok()
            .say("taking the device's effects")?;
        let key = LOCAL_MACHINE.options().access(rights).open(path).say("opening the device's effects")?;
        let (mut old, mut described) = (std::ptr::null_mut(), PSECURITY_DESCRIPTOR::default());
        let what = DACL_SECURITY_INFORMATION;
        GetSecurityInfo(HANDLE(key.as_raw()), SE_REGISTRY_KEY, what, None, None, Some(&mut old), None, Some(&mut described))
            .ok()
            .say("reading who may change the device's effects")?;
        let entry = EXPLICIT_ACCESS_W {
            grfAccessPermissions: 0xf003f, // KEY_ALL_ACCESS
            grfAccessMode: GRANT_ACCESS,
            grfInheritance: SUB_CONTAINERS_AND_OBJECTS_INHERIT,
            Trustee: TRUSTEE_W {
                TrusteeForm: TRUSTEE_IS_SID,
                TrusteeType: TRUSTEE_IS_WELL_KNOWN_GROUP,
                ptstrName: PWSTR(admins.0.cast()),
                ..Default::default()
            },
        };
        let mut new = std::ptr::null_mut();
        let done = SetEntriesInAclW(Some(&[entry]), Some(old), &mut new).ok().and_then(|_| {
            SetSecurityInfo(HANDLE(key.as_raw()), SE_REGISTRY_KEY, what, None, None, Some(new), None).ok()
        });
        for p in [admins.0, described.0, new.cast()] {
            let _ = LocalFree(Some(HLOCAL(p)));
        }
        done.say("changing who may change the device's effects")
    }
}

fn is_elevated() -> bool {
    unsafe {
        let mut token = HANDLE::default();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
            return false;
        }
        let (mut elevation, mut len) = (TOKEN_ELEVATION::default(), 0);
        let size = size_of::<TOKEN_ELEVATION>() as u32;
        let read = GetTokenInformation(token, TokenElevation, Some((&raw mut elevation).cast()), size, &mut len);
        let _ = CloseHandle(token);
        read.is_ok() && elevation.TokenIsElevated != 0
    }
}

/// Windows' audio stands still while this lives: only when it starts does it look at the effects, and a DLL in use cannot be
/// replaced. It is started again whatever happens.
struct Paused {
    manager: SC_HANDLE,
    /// The audio service, then the services that need it.
    services: Vec<SC_HANDLE>,
}
impl Paused {
    fn begin() -> Done<Self> {
        unsafe {
            let manager = OpenSCManagerW(None, None, SC_MANAGER_CONNECT).say("opening Windows' services")?;
            let mut paused = Self { manager, services: Vec::new() };
            let access = SERVICE_STOP | SERVICE_START | SERVICE_QUERY_STATUS | SERVICE_ENUMERATE_DEPENDENTS;
            let audio = OpenServiceW(manager, w!("Audiosrv"), access).say("opening Windows' audio service")?;
            paused.services.push(audio);
            let (mut size, mut count) = (0, 0);
            // (fails, saying how much room the list needs, unless it is empty)
            if EnumDependentServicesW(audio, SERVICE_ACTIVE, None, 0, &mut size, &mut count).is_err() && size > 0 {
                let mut list = vec![0u64; (size as usize).div_ceil(8)];
                let first = list.as_mut_ptr().cast::<ENUM_SERVICE_STATUSW>();
                let all = (list.len() * 8) as u32;
                EnumDependentServicesW(audio, SERVICE_ACTIVE, Some(first), all, &mut size, &mut count)
                    .say("listing the services that need Windows' audio")?;
                for service in std::slice::from_raw_parts(first, count as usize) {
                    if let Ok(s) = OpenServiceW(manager, PCWSTR(service.lpServiceName.0), access) {
                        paused.services.push(s);
                    }
                }
            }
            for service in paused.services.iter().rev() {
                let mut status = SERVICE_STATUS::default();
                match ControlService(*service, SERVICE_CONTROL_STOP, &mut status) {
                    Err(e) if e.code() != HRESULT::from_win32(ERROR_SERVICE_NOT_ACTIVE.0) => {
                        return Err(e).say("stopping Windows' audio");
                    }
                    _ => reaches(*service, SERVICE_STOPPED)?,
                }
            }
            Ok(paused)
        }
    }
    fn end(self) -> Done {
        let done = self.resume();
        std::mem::forget(self);
        done
    }
    fn resume(&self) -> Done {
        let mut result = Ok(());
        for (i, service) in self.services.iter().enumerate() {
            let started = match unsafe { StartServiceW(*service, None) } {
                Err(e) if e.code() != HRESULT::from_win32(ERROR_SERVICE_ALREADY_RUNNING.0) => {
                    Err(e).say("starting Windows' audio. Restart the PC if there is no sound")
                }
                _ => reaches(*service, SERVICE_RUNNING),
            };
            // One of the others not coming back does not concern the sound.
            if i == 0 {
                result = started
            }
        }
        for handle in self.services.iter().chain([&self.manager]) {
            let _ = unsafe { CloseServiceHandle(*handle) };
        }
        result
    }
}
impl Drop for Paused {
    fn drop(&mut self) {
        let _ = self.resume();
    }
}
fn reaches(service: SC_HANDLE, state: SERVICE_STATUS_CURRENT_STATE) -> Done {
    let since = Instant::now();
    loop {
        let mut status = SERVICE_STATUS::default();
        unsafe { QueryServiceStatus(service, &mut status) }.say("asking after Windows' audio")?;
        if status.dwCurrentState == state {
            return Ok(());
        }
        if since.elapsed() > Duration::from_secs(30) {
            return Err("Windows' audio service does not answer. Restart the PC and try again".into());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Uses the device, playing nothing, until the result is dropped.
fn use_device(guid: &str, mic: bool) -> windows::core::Result<IAudioClient> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let device = devices.GetDevice(&HSTRING::from(format!("{{0.0.{}.00000000}}.{guid}", mic as u8)))?;
        let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
        let format = client.GetMixFormat()?;
        let ready = client.Initialize(AUDCLNT_SHAREMODE_SHARED, 0, 2_000_000, 0, format, None);
        CoTaskMemFree(Some(format.cast()));
        ready?;
        if !mic {
            let render: IAudioRenderClient = client.GetService()?;
            let frames = client.GetBufferSize()?;
            render.GetBuffer(frames)?;
            render.ReleaseBuffer(frames, AUDCLNT_BUFFERFLAGS_SILENT.0 as u32)?;
        }
        client.Start()?;
        Ok(client)
    }
}

/// Whether Windows starts the engine when the device is used, and the device still works with it. One that could not be used
/// before either (taken by a program for itself, or forbidden) gets the benefit of the doubt.
fn works(guid: &str, mic: bool, usable: bool) -> bool {
    let status = place::status(guid);
    // (devices come back a moment after the service, but with the first sound Windows has started all it is going to start)
    let (mut until, mut client) = (Instant::now() + Duration::from_secs(5), None);
    while Instant::now() < until {
        if client.is_none() {
            client = use_device(guid, mic).map_err(|e| eprintln!("using the device: {e}")).ok();
            if client.is_some() {
                until = Instant::now() + Duration::from_secs(2);
            }
        }
        if client.is_some() && status.exists() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    client.is_none() && !usable
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outputs_keep_the_engine_and_microphones_take_turns() {
        let now = || vec![("a".to_string(), false), ("b".to_string(), false), ("m".to_string(), true)];
        assert_eq!(after(vec![], "a", false, true), ["a"]);
        assert_eq!(after(now(), "c", false, true), ["a", "b", "m", "c"]);
        assert_eq!(after(now(), "A", false, true), ["b", "m", "A"]);
        assert_eq!(after(now(), "a", false, false), ["b", "m"]);
        assert_eq!(after(now(), "n", true, true), ["a", "b", "n"]);
        assert_eq!(after(now(), "m", true, false), ["a", "b"]);
        assert!(after(vec![("a".into(), false)], "a", false, false).is_empty());
    }

    #[test]
    fn the_drivers_own_effects_decide_the_slots() {
        let first = |mic, own: &[u32]| slots(mic, |s| own.contains(&s))[0];
        assert_eq!((first(false, &[]), first(true, &[])), (7, 5));
        // Old effects would be lost beside a new one, unless new ones have replaced them already.
        assert_eq!((first(false, &[1, 2]), first(true, &[1])), (2, 1));
        assert_eq!((first(false, &[1, 2, 5]), first(true, &[1, 6])), (7, 5));
    }
}
