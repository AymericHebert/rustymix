//! The engine: finds every app's audio session on every playback device and sets its volume to category × wheel × app.
//!
//! No virtual devices and no driver: each app keeps playing where it plays, and Windows' own per-app volume (the one its volume
//! mixer shows) does the mixing. That needs no administrator rights and works on any playback output.
//!
//! Its own thread, COM in the multithreaded apartment. Every 50 ms it reads the levels and applies what changed; every second it
//! looks again for sessions (an app that opened sound, a device plugged in).

use std::collections::HashMap;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{CloseHandle, S_OK};
use windows::Win32::Media::Audio::Endpoints::IAudioMeterInformation;
use windows::Win32::Media::Audio::{
    AudioSessionStateActive, AudioSessionStateExpired, DEVICE_STATE_ACTIVE, IAudioSessionControl, IAudioSessionControl2,
    IAudioSessionManager2, IMMDeviceEnumerator, ISimpleAudioVolume, MMDeviceEnumerator, eRender,
};
use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree};
use windows::Win32::System::Threading::{OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW};
use windows::core::{GUID, Interface, PWSTR};

use crate::model::{AppKey, SYSTEM_SOUNDS};
use crate::shared::{LiveApp, Shared};

/// Marks the volume changes this engine makes, so they can be told from anyone else's.
const OUR_CONTEXT: GUID = GUID::from_u128(0x6d1f_6a43_3b2e_4f0c_9a57_1e2c_7d4b_9a10);

const TICK: Duration = Duration::from_millis(50);
const RESCAN: Duration = Duration::from_secs(1);

struct Session {
    key: AppKey,
    control: IAudioSessionControl,
    volume: ISimpleAudioVolume,
    meter: Option<IAudioMeterInformation>,
    /// What this engine last set; `None` until it has set anything.
    last_set: Option<f32>,
    seen: bool,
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
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok()? };
    let devices: IMMDeviceEnumerator = unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)? };
    let mut sessions: HashMap<String, Session> = HashMap::new();
    let mut names: HashMap<u32, Option<AppKey>> = HashMap::new();
    let mut last_scan: Option<Instant> = None;

    loop {
        let started = Instant::now();
        if last_scan.is_none_or(|t| t.elapsed() >= RESCAN) {
            if let Err(e) = scan(&devices, &mut sessions, &mut names) {
                log::warn!("looking for sessions: {e}");
            }
            last_scan = Some(Instant::now());
            // (a process id can be used again by another program: forget names now and then)
            if names.len() > 512 {
                names.clear();
            }
        }

        let (stop, mut config, balance) = {
            let s = shared.lock();
            (s.restore_and_stop, s.config.clone(), s.balance())
        };

        if stop {
            for s in sessions.values() {
                let back = config.app_volume(&s.key);
                let _ = unsafe { s.volume.SetMasterVolume(back, &OUR_CONTEXT) };
            }
            shared.lock().stopped = true;
            log::info!("volumes given back, engine stopped");
            return Ok(());
        }

        let mut learnt: Vec<AppKey> = Vec::new();
        let mut live: HashMap<AppKey, LiveApp> = HashMap::new();
        for s in sessions.values_mut() {
            let Ok(current) = (unsafe { s.volume.GetMasterVolume() }) else { continue };

            match s.last_set {
                // first sight of an app never seen before: the volume Windows has for it is the user's own, keep it as the app's
                None if !config.app_volume.contains_key(&s.key) => {
                    config.app_volume.insert(s.key.clone(), if current > 0.02 { current.clamp(0.0, 1.0) } else { 1.0 });
                    learnt.push(s.key.clone());
                }
                // someone else moved it since (Windows' volume mixer, the app): that becomes the app's own volume
                Some(last) if (current - last).abs() > 0.01 => {
                    if config.adopt_outside_change(&s.key, current, balance) {
                        learnt.push(s.key.clone());
                    }
                }
                _ => {}
            }

            let target = config.session_level(&s.key, balance);
            if s.last_set.is_none_or(|l| (l - target).abs() > 0.001) || (current - target).abs() > 0.01
                || (target == 0.0 && current > 0.0)
            {
                match unsafe { s.volume.SetMasterVolume(target, &OUR_CONTEXT) } {
                    Ok(()) => s.last_set = Some(target),
                    Err(e) => log::debug!("{}: {e}", s.key),
                }
            }

            let active = unsafe { s.control.GetState() }.is_ok_and(|st| st == AudioSessionStateActive);
            let peak = s.meter.as_ref().and_then(|m| unsafe { m.GetPeakValue() }.ok()).unwrap_or(0.0);
            let e = live.entry(s.key.clone()).or_insert_with(|| LiveApp { key: s.key.clone(), active: false, peak: 0.0 });
            e.active |= active;
            e.peak = e.peak.max(peak);
        }

        let mut apps: Vec<LiveApp> = live.into_values().collect();
        apps.sort_by_cached_key(|a| crate::model::display_name(&a.key).to_lowercase());
        {
            let mut s = shared.lock();
            s.apps = apps;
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
fn scan(devices: &IMMDeviceEnumerator, sessions: &mut HashMap<String, Session>, names: &mut HashMap<u32, Option<AppKey>>) -> windows::core::Result<()> {
    for s in sessions.values_mut() {
        s.seen = false;
    }
    let endpoints = unsafe { devices.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)? };
    for i in 0..unsafe { endpoints.GetCount()? } {
        let Ok(device) = (unsafe { endpoints.Item(i) }) else { continue };
        let Ok(manager) = (unsafe { device.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) }) else { continue };
        let Ok(list) = (unsafe { manager.GetSessionEnumerator() }) else { continue };
        for j in 0..unsafe { list.GetCount() }.unwrap_or(0) {
            let Ok(control) = (unsafe { list.GetSession(j) }) else { continue };
            if let Err(e) = add(control, sessions, names) {
                log::debug!("a session was skipped: {e}");
            }
        }
    }
    sessions.retain(|_, s| s.seen);
    Ok(())
}

fn add(control: IAudioSessionControl, sessions: &mut HashMap<String, Session>, names: &mut HashMap<u32, Option<AppKey>>) -> windows::core::Result<()> {
    if unsafe { control.GetState()? } == AudioSessionStateExpired {
        return Ok(());
    }
    let c2: IAudioSessionControl2 = control.cast()?;
    let id = unsafe { take_string(c2.GetSessionInstanceIdentifier()?) };
    if let Some(s) = sessions.get_mut(&id) {
        s.seen = true;
        return Ok(());
    }
    let key = if unsafe { c2.IsSystemSoundsSession() } == S_OK {
        SYSTEM_SOUNDS.to_string()
    } else {
        let pid = unsafe { c2.GetProcessId()? };
        // (a program Windows will not name, such as a protected one, is left alone)
        let Some(key) = names.entry(pid).or_insert_with(|| program_name(pid)).clone() else { return Ok(()) };
        key
    };
    let volume: ISimpleAudioVolume = control.cast()?;
    let meter: Option<IAudioMeterInformation> = control.cast().ok();
    log::info!("session: {key}");
    sessions.insert(id, Session { key, control, volume, meter, last_set: None, seen: true });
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
