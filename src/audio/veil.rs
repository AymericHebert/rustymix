//! Hides an app's own sound so its processed copy can play in its place, with no driver and no virtual device.
//!
//! Windows' process loopback copies an app *after* its session volume (measured on builds 20348 and 26100), so muting the app
//! mutes the copy too. But the audio engine mixes in 32-bit float: turned down by [`CUT`] the app is inaudible, and turning the
//! copy up by the same amount gives the original back with noise near -150 dB.
//!
//! The cut sits on the session's per-channel volumes. Windows' volume mixer does not show those, so the volume the user knows
//! keeps its meaning, and the copy already carries it. Windows does remember them after the app closes, hence the care here:
//! a veil is lifted when dropped (which works even once the app is gone), at quit, at sign-out, after a panic, and by a
//! small watcher process if rustymix is killed.
use super::OUR_CONTEXT;
use std::sync::atomic::{AtomicBool, Ordering};
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx};
use windows::Win32::System::Threading::{INFINITE, OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{Interface, Result, w};

/// -180 dB. Far below the smallest step of even 24-bit audio, so sound that has not been turned down is not mistaken for sound
/// that has: see [`is_veiled`].
pub const CUT: f32 = 1e-9;

/// Whether a captured packet can have been through the cut. One that has not must never be turned up by 180 dB.
pub fn is_veiled(peak: f32) -> bool {
    peak <= CUT * 4.
}

pub struct Veil {
    channels: IChannelAudioVolume,
    on: bool,
}
impl Veil {
    pub fn new(session: &impl Interface) -> Result<Self> {
        let channels: IChannelAudioVolume = session.cast()?;
        // A cut left by a run that could not clean up: take it over, to be lifted or kept like any other.
        let on = loudest(&channels)?.is_some_and(|v| v <= CUT * 1.5);
        Ok(Self { channels, on })
    }
    /// Called every tick: the app or another program may have set the volumes since.
    pub fn set(&mut self, on: bool) -> Result<()> {
        let Some(loudest) = loudest(&self.channels)? else { return Ok(()) };
        let is = loudest <= CUT * 1.5;
        if is != on && (on || self.on || is) {
            // Scaled rather than overwritten, so a left/right balance comes back as it was.
            scale(&self.channels, if on { CUT } else { 1. / CUT })?;
        }
        self.on = on;
        Ok(())
    }
}
impl Drop for Veil {
    fn drop(&mut self) {
        if self.on {
            let _ = self.set(false);
        }
    }
}

/// `None` if every channel is at zero, which is never this program's doing.
fn loudest(c: &IChannelAudioVolume) -> Result<Option<f32>> {
    let mut max = 0f32;
    unsafe {
        for i in 0..c.GetChannelCount()? {
            max = max.max(c.GetChannelVolume(i)?);
        }
    }
    Ok((max > 0.).then_some(max))
}

fn scale(c: &IChannelAudioVolume, by: f32) -> Result<()> {
    unsafe {
        for i in 0..c.GetChannelCount()? {
            c.SetChannelVolume(i, (c.GetChannelVolume(i)? * by).clamp(0., 1.), &OUR_CONTEXT)?;
        }
    }
    Ok(())
}

/// Lifts every veil on every device. Needs nothing from the engine, so it also serves when the engine is gone.
pub fn lift_all() -> Result<()> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let list = devices.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
        for i in 0..list.GetCount()? {
            let Ok(manager) = list.Item(i).and_then(|d| d.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None)) else { continue };
            let Ok(sessions) = manager.GetSessionEnumerator() else { continue };
            for j in 0..sessions.GetCount().unwrap_or(0) {
                // Taking a leftover over and dropping it lifts it.
                drop(sessions.GetSession(j).and_then(|s| Veil::new(&s)));
            }
        }
    }
    Ok(())
}

/// The watcher: waits for the mixer to end, however it ends, then lifts what it left.
pub fn guard(pid: u32) {
    unsafe {
        if let Ok(mixer) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) {
            WaitForSingleObject(mixer, INFINITE);
            let _ = CloseHandle(mixer);
        }
    }
    let _ = lift_all();
}

/// Starts the watcher the first time an app is veiled; a mixer used only for volumes never needs one.
pub fn start_guard() {
    static STARTED: AtomicBool = AtomicBool::new(false);
    if cfg!(test) || STARTED.swap(true, Ordering::Relaxed) {
        return;
    }
    let started = std::env::current_exe()
        .and_then(|exe| std::process::Command::new(exe).arg("--guard").arg(std::process::id().to_string()).spawn());
    if let Err(e) = started {
        log::warn!("no crash guard: {e}");
    }
}

/// Lifts the veils when the program panics (release builds abort, so nothing is dropped) and when Windows signs out or shuts
/// down (it ends the program without asking the app to quit).
pub fn install(shared: crate::shared::Shared) {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        previous(info);
        // (its own thread: the panicking one may be inside a COM call)
        let _ = std::thread::spawn(lift_all).join();
    }));
    let started = std::thread::Builder::new().name("rustymix-session-end".into()).spawn(move || {
        if let Err(e) = watch_session_end(shared) {
            log::warn!("sign-out is not watched: {e}");
        }
    });
    if let Err(e) = started {
        log::warn!("sign-out is not watched: {e}");
    }
}

static ENDING: std::sync::OnceLock<crate::shared::Shared> = std::sync::OnceLock::new();

/// Message-only windows are not told about the end of the session, so this is an ordinary one that is never shown.
fn watch_session_end(shared: crate::shared::Shared) -> Result<()> {
    let _ = ENDING.set(shared);
    unsafe {
        let class = WNDCLASSW { lpfnWndProc: Some(on_message), lpszClassName: w!("rustymix-session-end"), ..Default::default() };
        RegisterClassW(&class);
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class.lpszClassName,
            w!(""),
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            None,
            None,
            None,
            None,
        )?;
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() {
            DispatchMessageW(&m);
        }
    }
    Ok(())
}

unsafe extern "system" fn on_message(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if message == WM_ENDSESSION
        && w.0 != 0
        && let Some(shared) = ENDING.get()
    {
        shared.lock().restore_and_stop = true;
        for _ in 0..150 {
            if shared.lock().stopped {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        return LRESULT(0);
    }
    unsafe { DefWindowProcW(window, message, w, l) }
}
