//! The engine: finds every app's audio session on every playback device and sets its volume to category × wheel × app.
//!
//! Direct routing uses Windows app defaults. The headset's EQ and the microphone's processing happen inside Windows (see
//! `setup`); optional dedicated buses carry processed PCM for a single group.
mod apps;
mod bridge;
mod loopback;
mod policy;
use crate::streams::Route;
use crate::studio::{DEFAULT, Device, MIC};
use std::collections::HashMap;
use std::time::{Duration, Instant};
use windows::Win32::Devices::FunctionDiscovery::{PKEY_Device_FriendlyName, PKEY_DeviceInterface_FriendlyName};
use windows::Win32::Media::Audio::{eCapture, eConsole};
use windows::Win32::System::Com::{
    STGM_READ,
    StructuredStorage::{PropVariantClear, PropVariantToStringAlloc, PropVariantToUInt32},
};
use windows::Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize};

use windows::Win32::Foundation::{CloseHandle, PROPERTYKEY, S_OK};
use windows::Win32::Media::Audio::Endpoints::IAudioMeterInformation;
use windows::Win32::Media::Audio::{
    AudioSessionStateActive, AudioSessionStateExpired, DEVICE_STATE_ACTIVE, IAudioSessionControl, IAudioSessionControl2,
    IAudioSessionManager2, IMMDeviceEnumerator, ISimpleAudioVolume, MMDeviceEnumerator, eRender,
};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance, CoTaskMemFree};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::core::{GUID, Interface, PWSTR};

use crate::model::{AppKey, SYSTEM_SOUNDS};
use crate::shared::{LiveApp, Shared};

/// Marks the volume changes this engine makes, so they can be told from anyone else's.
const OUR_CONTEXT: GUID = GUID::from_u128(0x6d1f_6a43_3b2e_4f0c_9a57_1e2c_7d4b_9a10);

const TICK: Duration = Duration::from_millis(50);
const RESCAN: Duration = Duration::from_secs(1);

struct Session {
    key: AppKey,
    pid: u32,
    route_error: bool,
    endpoint: String,
    unique: bool,
    control: IAudioSessionControl,
    volume: ISimpleAudioVolume,
    meter: Option<IAudioMeterInformation>,
    /// What this engine last set; `None` until it has set anything.
    last_set: Option<f32>,
    seen: bool,
    /// When it was last playing.
    played: Option<Instant>,
}

pub fn spawn(shared: Shared) {
    std::thread::Builder::new()
        .name("rustymix-audio".into())
        .spawn(move || {
            if let Err(e) = run(&shared) {
                log::error!("audio engine: {e}");
                let mut s = shared.lock();
                s.engine_error = Some(e.to_string());
                s.stopped = true;
            }
        })
        .expect("audio thread");
}

fn run(shared: &Shared) -> windows::core::Result<()> {
    unsafe { RoInitialize(RO_INIT_MULTITHREADED)? };
    let devices: IMMDeviceEnumerator = unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)? };
    let mut sessions: HashMap<String, Session> = HashMap::new();
    let mut names: HashMap<u32, Option<AppKey>> = HashMap::new();
    let original = shared.lock().config.studio.previous_outputs.clone();
    let mut router = policy::Router::open(original).ok();
    let mut endpoints = Vec::new();
    let mut bridges: [Option<bridge::Bridge>; 5] = Default::default();
    let mut streams = apps::Apps::default();
    let mut last_scan: Option<Instant> = None;
    let mut engine = crate::setup::Feeder::default();

    loop {
        let started = Instant::now();
        if std::mem::take(&mut shared.lock().audio_restarted) {
            sessions.clear();
            streams = Default::default();
            bridges = Default::default();
            last_scan = None;
        }
        let rescan = last_scan.is_none_or(|t| t.elapsed() >= RESCAN);
        if rescan {
            names.clear();
            endpoints = enumerate(&devices).unwrap_or_default();
            shared.lock().devices = endpoints.clone();
            if let Err(e) = scan(&devices, &mut sessions, &mut names) {
                log::warn!("looking for sessions: {e}");
            }
            last_scan = Some(Instant::now());
        }

        let (stop, mut config, balance, monitor) = {
            let s = shared.lock();
            (s.restore_and_stop, s.config.clone(), s.balance(), s.monitor_until.is_some_and(|t| t > started))
        };

        engine.feed(shared, &config.studio, rescan);
        if stop {
            if !config.studio.keep_engine {
                engine.stop();
            }
            drop(streams);
            for s in sessions.values_mut() {
                if s.pid != 0
                    && let Some(r) = &mut router
                    && program_name(s.pid).as_ref() == Some(&s.key)
                {
                    let _ = r.apply(s.pid, &s.key, "");
                }
                // (one that was never seen before has been left alone)
                let Some(back) = config.app_volume.get(&s.key).map(|v| v.clamp(0., 1.)) else { continue };
                let _ = unsafe { s.volume.SetMasterVolume(back, &OUR_CONTEXT) };
            }
            if let Some(r) = &mut router {
                r.save(shared)
            }
            drop(bridges);
            shared.lock().stopped = true;
            log::info!("volumes given back, engine stopped");
            return Ok(());
        }

        let studio = &config.studio;
        let input = &studio.strips[MIC].source;
        if endpoints.iter().any(|d| d.input && !d.native && &d.id == input) {
            // With a software send the strip uses the DSP meter, not the hardware meter.
            let meter = studio.strips[MIC].output.is_empty();
            if (meter || rescan || shared.lock().mic_request.is_some()) && hardware(&devices, shared, input, meter).is_err()
            {
                shared.lock().hardware = None
            }
        } else {
            let mut s = shared.lock();
            s.hardware = None;
            s.mic_request = None;
        }
        let mut voice = studio.voice.clone();
        let mut mic_strip = studio.strips[MIC].clone();
        // Where the engine is, the microphone's sound arrives processed.
        let engine_mic = shared.lock().engine[1] != crate::shared::Health::Absent;
        if engine_mic {
            voice = crate::studio::Voice { monitor: voice.monitor, ..Default::default() };
            mic_strip = Default::default();
        }
        if monitor {
            voice.volume *= voice.monitor.clamp(0., 1.)
        }
        let mut status: [String; 5] = Default::default();
        let mut targets: [String; 4] = Default::default();
        let mut mic_peak = 0.;
        let mut per_app: [Option<crate::studio::Patch>; MIC] = Default::default();
        for i in 0..5 {
            if i == MIC && engine_mic && !monitor {
                bridges[i] = None;
                continue;
            }
            let strip = if i == MIC { &mic_strip } else { &studio.strips[i] };
            if i < MIC && !strip.output.is_empty() {
                if studio.strips[..MIC].iter().any(|s| s.source == strip.output) {
                    status[i] = "Output reserved as effects bus".into();
                } else if endpoints
                    .iter()
                    .any(|d| !d.native && !d.input && (d.id == strip.output || (strip.output == DEFAULT && d.default)))
                {
                    targets[i] = strip.output.clone();
                } else {
                    status[i] = "Output disconnected".into()
                }
            }
            let patch = studio.patch(i, &endpoints, monitor).unwrap_or_else(|e| {
                status[i] = e.into();
                None
            });
            if i < MIC && strip.per_app {
                bridges[i] = None;
                per_app[i] = patch;
                continue;
            }
            let Some(patch) = patch else {
                bridges[i] = None;
                continue;
            };
            if bridges[i].as_ref().is_none_or(|b| b.patch != patch) {
                bridges[i] = None;
                bridges[i] = Some(bridge::Bridge::new(i, patch, strip, &voice));
            }
            let bridge = bridges[i].as_ref().unwrap();
            let (ready, peak, error) = bridge.update(strip, &voice);
            if let Some(error) = error {
                status[i] = error;
                if rescan {
                    bridges[i] = None
                }
            } else if ready {
                if i == MIC {
                    mic_peak = peak
                } else {
                    targets[i] = strip.source.clone()
                }
                status[i] = if i == MIC && monitor { "Testing on default output" } else { "Processing" }.into();
            } else {
                status[i] = "Starting…".into()
            }
        }
        let report = streams.update(&config, balance, &sessions, &per_app, rescan);
        for (i, rows) in report.rows.iter().enumerate() {
            if per_app[i].is_some() && status[i].is_empty() {
                status[i] = match rows.as_slice() {
                    [] => "Waiting for an app".into(),
                    [one] => one.state.clone(),
                    _ => format!("Live EQ · {}/{}", report.live[i], rows.len()),
                };
            }
        }
        let mut learnt: Vec<AppKey> = Vec::new();
        let mut live: HashMap<AppKey, LiveApp> = HashMap::new();
        for s in sessions.values_mut() {
            if rescan && s.pid != 0 && program_name(s.pid).as_ref() == Some(&s.key) {
                let i = config.category_of(&s.key).index();
                let decision = if per_app[i].is_some() {
                    report.decisions.route(&s.key)
                } else {
                    Route::Direct
                };
                if decision != Route::Hold {
                    let target = if decision == Route::Bus { &config.studio.strips[i].source } else { &targets[i] };
                    s.route_error = match &mut router {
                        Some(r) => r.apply(s.pid, &s.key, target).is_err(),
                        None => !target.is_empty(),
                    };
                }
            }
            if s.route_error {
                status[config.category_of(&s.key).index()] = "Windows routing unavailable".into()
            }
            let Ok(current) = (unsafe { s.volume.GetMasterVolume() }) else { continue };

            match s.last_set {
                // first sight of an app never seen before: the volume Windows has for it is the user's own, keep it as the app's
                None if !config.app_volume.contains_key(&s.key) => {
                    config.app_volume.insert(s.key.clone(), if current > 0.02 { current.clamp(0.0, 1.0) } else { 1.0 });
                    learnt.push(s.key.clone());
                }
                // someone else moved it since (Windows' volume mixer, the app): that becomes the app's own volume
                Some(last) if (current - last).abs() > 0.01 && config.adopt_outside_change(&s.key, current, balance) => {
                    learnt.push(s.key.clone());
                }
                _ => {}
            }

            let target = config.session_level(&s.key, balance);
            if s.last_set.is_none_or(|l| (l - target).abs() > 0.001)
                || (current - target).abs() > 0.01
                || (target == 0.0 && current > 0.0)
            {
                match unsafe { s.volume.SetMasterVolume(target, &OUR_CONTEXT) } {
                    Ok(()) => s.last_set = Some(target),
                    Err(e) => log::debug!("{}: {e}", s.key),
                }
            }

            let active = unsafe { s.control.GetState() }.is_ok_and(|st| st == AudioSessionStateActive);
            if active {
                s.played = Some(started);
            }
            let peak = s.meter.as_ref().and_then(|m| unsafe { m.GetPeakValue() }.ok()).unwrap_or(0.0);
            let e = live.entry(s.key.clone()).or_insert_with(|| LiveApp { key: s.key.clone(), active: false, peak: 0.0 });
            e.active |= active;
            e.peak = e.peak.max(peak);
        }

        if let Some(r) = &mut router {
            r.save(shared)
        }
        let mut apps: Vec<LiveApp> = live.into_values().collect();
        apps.sort_by_cached_key(|a| crate::model::display_name(&a.key).to_lowercase());
        {
            let mut s = shared.lock();
            s.apps = apps;
            s.status = status;
            s.streams = report.rows;
            s.mic_peak = mic_peak;
            // only the app volumes it learnt are the engine's to write: anything the window changed meanwhile stays
            for key in learnt {
                let v = config.app_volume(&key);
                s.config.app_volume.insert(key, v);
                s.dirty = true;
            }
        }

        std::thread::sleep(TICK.saturating_sub(started.elapsed()));
    }
}

/// Finds the sessions of every active playback device: new ones are added, ended ones dropped.
fn scan(
    devices: &IMMDeviceEnumerator,
    sessions: &mut HashMap<String, Session>,
    names: &mut HashMap<u32, Option<AppKey>>,
) -> windows::core::Result<()> {
    for s in sessions.values_mut() {
        s.seen = false;
    }
    let endpoints = unsafe { devices.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)? };
    for i in 0..unsafe { endpoints.GetCount()? } {
        let Ok(device) = (unsafe { endpoints.Item(i) }) else { continue };
        let Ok(id) = (unsafe { device.GetId() }) else { continue };
        let endpoint = unsafe { take_string(id) };
        let Ok(manager) = (unsafe { device.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) }) else { continue };
        let Ok(list) = (unsafe { manager.GetSessionEnumerator() }) else { continue };
        for j in 0..unsafe { list.GetCount() }.unwrap_or(0) {
            let Ok(control) = (unsafe { list.GetSession(j) }) else { continue };
            if let Err(e) = add(control, sessions, names, &endpoint) {
                log::debug!("a session was skipped: {e}");
            }
        }
    }
    sessions.retain(|_, s| s.seen);
    Ok(())
}

fn add(
    control: IAudioSessionControl,
    sessions: &mut HashMap<String, Session>,
    names: &mut HashMap<u32, Option<AppKey>>,
    endpoint: &str,
) -> windows::core::Result<()> {
    if unsafe { control.GetState()? } == AudioSessionStateExpired {
        return Ok(());
    }
    let c2: IAudioSessionControl2 = control.cast()?;
    let id = unsafe { take_string(c2.GetSessionInstanceIdentifier()?) };
    let system = unsafe { c2.IsSystemSoundsSession() } == S_OK;
    let mut pid = 0;
    // GetProcessId can succeed with AUDCLNT_S_NO_SINGLE_PROCESS. The generated
    // Result<u32> wrapper loses that distinction, so preserve the HRESULT here.
    let unique = !system
        && unsafe {
            let hr = (c2.vtable().GetProcessId)(c2.as_raw(), &mut pid);
            hr.ok()?;
            hr == S_OK
        };
    if let Some(s) = sessions.get_mut(&id)
        && s.pid == pid
        && s.endpoint == endpoint
    {
        s.seen = true;
        s.unique = unique;
        return Ok(());
    }
    if !system && pid == 0 {
        return Ok(());
    }
    if pid == std::process::id() {
        return Ok(());
    }
    let key = if pid == 0 {
        SYSTEM_SOUNDS.to_string()
    } else {
        // (a program Windows will not name, such as a protected one, is left alone)
        let Some(key) = names.entry(pid).or_insert_with(|| program_name(pid)).clone() else { return Ok(()) };
        key
    };
    let volume: ISimpleAudioVolume = control.cast()?;
    let meter: Option<IAudioMeterInformation> = control.cast().ok();
    let _ = unhide(&control);
    log::info!("session: {key}");
    sessions.insert(
        id,
        Session {
            key,
            pid,
            unique,
            endpoint: endpoint.into(),
            route_error: false,
            control,
            volume,
            meter,
            last_set: None,
            seen: true,
            played: None,
        },
    );
    Ok(())
}

/// A test version of RustyMix hid apps behind their processed copy by turning their channels down to a billionth, which Windows
/// remembers. If it could not undo that (the PC lost power, say) the app is still silent.
fn unhide(session: &IAudioSessionControl) -> windows::core::Result<()> {
    const HIDDEN: f32 = 1e-9;
    let channels: windows::Win32::Media::Audio::IChannelAudioVolume = session.cast()?;
    unsafe {
        for i in 0..channels.GetChannelCount()? {
            let volume = channels.GetChannelVolume(i)?;
            if volume > 0. && volume <= HIDDEN * 1.5 {
                channels.SetChannelVolume(i, (volume / HIDDEN).min(1.), &OUR_CONTEXT)?;
            }
        }
    }
    Ok(())
}

/// A string COM gave and the caller frees.
unsafe fn take_string(p: PWSTR) -> String {
    if p.is_null() {
        return String::new();
    }
    let s = unsafe { p.to_string() }.unwrap_or_default();
    unsafe { CoTaskMemFree(Some(p.0 as *const _)) };
    s
}

/// A process's program file name, lower case (`discord.exe`).
fn program_name(pid: u32) -> Option<AppKey> {
    if pid == 0 {
        return None;
    }
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let got = QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len);
        let _ = CloseHandle(process);
        got.ok()?;
        let path = String::from_utf16_lossy(&buf[..len as usize]);
        let name = path.rsplit(['\\', '/']).next()?.to_lowercase();
        (!name.is_empty()).then_some(name)
    }
}

// Mirrors PKEY_RustyMixRole in RustyMixMic.inx. Never select a microphone
// destination by matching a substring of the user-editable endpoint name.
const MIC_ROLE: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0xbb063b64_a913_418a_9b5b_e783184d48a9), pid: 1 };

fn recording_active(device: &windows::Win32::Media::Audio::IMMDevice) -> windows::core::Result<bool> {
    unsafe {
        let manager: IAudioSessionManager2 = device.Activate(CLSCTX_ALL, None)?;
        let list = manager.GetSessionEnumerator()?;
        for j in 0..list.GetCount()? {
            if list.GetSession(j)?.GetState()? == AudioSessionStateActive {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

fn enumerate(devices: &IMMDeviceEnumerator) -> windows::core::Result<Vec<Device>> {
    let mut result = Vec::new();
    unsafe {
        for flow in [eRender, eCapture] {
            let default = devices
                .GetDefaultAudioEndpoint(flow, eConsole)
                .and_then(|d| d.GetId())
                .map(|p| take_string(p))
                .unwrap_or_default();
            let list = devices.EnumAudioEndpoints(flow, DEVICE_STATE_ACTIVE)?;
            for i in 0..list.GetCount()? {
                let Ok(device) = list.Item(i) else { continue };
                let Ok(ptr) = device.GetId() else { continue };
                let id = take_string(ptr);
                let input = flow == eCapture;
                let Ok(store) = device.OpenPropertyStore(STGM_READ) else { continue };
                let string = |key: &PROPERTYKEY| {
                    let mut v = store.GetValue(key).ok()?;
                    let value = PropVariantToStringAlloc(&v).map(|p| take_string(p));
                    let _ = PropVariantClear(&mut v);
                    value.ok()
                };
                let name = string(&PKEY_Device_FriendlyName).unwrap_or_else(|| id.clone());
                let role = store.GetValue(&MIC_ROLE).ok().and_then(|mut v| {
                    let value = PropVariantToUInt32(&v);
                    let _ = PropVariantClear(&mut v);
                    value.ok()
                });
                let adapter = string(&PKEY_DeviceInterface_FriendlyName).unwrap_or_default();
                let native = match role {
                    Some(1) => input,
                    Some(2) => !input,
                    _ => matches!(
                        adapter.as_str(),
                        "RustyMix Microphone" | "RustyMix Mic Feed"
                    ),
                };
                let mut found = Device { input, default: id == default, id, name, native, listening: None, adapter };
                if input && (native || found.is_cable()) {
                    found.listening = recording_active(&device).ok();
                }
                result.push(found);
            }
        }
    }
    Ok(result)
}

// Read the selected endpoint, but write only in response to an explicit device control.
// In particular, loading a saved configuration must never unmute a microphone.
fn hardware(devices: &IMMDeviceEnumerator, shared: &Shared, id: &str, meter: bool) -> windows::core::Result<()> {
    use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
    let command = shared.lock().mic_request.take();
    if id.is_empty() {
        shared.lock().hardware = None;
        return Ok(());
    }
    unsafe {
        let device = devices.GetDevice(&windows::core::HSTRING::from(id))?;
        let volume: IAudioEndpointVolume = device.Activate(CLSCTX_ALL, None)?;
        if let Some((requested, change)) = command
            && requested == id
        {
            match change {
                crate::shared::MicChange::Level(v) => volume.SetMasterVolumeLevelScalar(v.clamp(0., 1.), &OUR_CONTEXT)?,
                crate::shared::MicChange::Mute(m) => volume.SetMute(m, &OUR_CONTEXT)?,
            }
        }
        let value = volume.GetMasterVolumeLevelScalar()?;
        let muted = volume.GetMute()?.as_bool();
        let peak = if meter {
            device.Activate::<IAudioMeterInformation>(CLSCTX_ALL, None).and_then(|m| m.GetPeakValue()).unwrap_or(0.)
        } else {
            0.
        };
        shared.lock().hardware = Some((id.to_string(), value, muted, peak));
    }
    Ok(())
}

/// Run on a Windows lab host with the signed adapter installed and other clients closed.
/// Opens only the virtual capture endpoint. Neither records samples nor touches a physical mic.
#[test]
#[ignore = "requires the signed RustyMix virtual microphone on an idle Windows host"]
fn virtual_mic_session_lifecycle() -> windows::core::Result<()> {
    use windows::Win32::Media::Audio::{AUDCLNT_SHAREMODE_SHARED, IAudioClient};
    use windows::Win32::System::WinRT::RoUninitialize;
    unsafe {
        RoInitialize(RO_INIT_MULTITHREADED)?;
        struct Apartment;
        impl Drop for Apartment {
            fn drop(&mut self) {
                unsafe { RoUninitialize() };
            }
        }
        let _guard = Apartment;
        let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let endpoints = enumerate(&devices)?;
        let (mic, _) = crate::studio::mic_pair(&endpoints).expect("missing or ambiguous adapter");
        assert_eq!(mic.listening, Some(false), "close all other recording applications");
        let device = devices.GetDevice(&windows::core::HSTRING::from(&mic.id))?;
        let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
        let format = client.GetMixFormat()?;
        let result = client.Initialize(AUDCLNT_SHAREMODE_SHARED, 0, 400000, 0, format, None);
        CoTaskMemFree(Some(format.cast()));
        result?;
        let wait_for_session = |active| -> windows::core::Result<()> {
            for _ in 0..40 {
                if recording_active(&device)? == active {
                    return Ok(());
                }
                std::thread::sleep(TICK);
            }
            panic!("expected recording session active = {active}");
        };
        client.Start()?;
        wait_for_session(true)?;
        client.Stop()?;
        wait_for_session(false)
    }
}
