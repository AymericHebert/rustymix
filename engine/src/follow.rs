//! The thread that follows a device's settings file while the device is in use, and says that the engine is there. The audio
//! thread never waits for it.
use rustymix_sound::place::{self, Status};
use rustymix_sound::stream::Control;
use std::thread::JoinHandle;
use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
use windows::Win32::Storage::FileSystem::{
    FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE, FindCloseChangeNotification, FindFirstChangeNotificationW,
    FindNextChangeNotification,
};
use windows::Win32::System::Threading::{CreateEventW, SetEvent, WaitForMultipleObjects};
use windows::core::{HSTRING, Owned, Result};

/// Look this often whatever the folder says: a notification can be lost.
const LOOK: u32 = 2000;
/// Far more than any settings need. The file can be written by any program the user runs.
const LARGEST: u64 = 64 * 1024;

struct Event(Owned<HANDLE>);
// SAFETY: an event is only a number to the kernel, usable from any thread.
unsafe impl Send for Event {}
unsafe impl Sync for Event {}

pub struct Follower {
    stop: std::sync::Arc<Event>,
    thread: Option<JoinHandle<()>>,
}
impl Drop for Follower {
    fn drop(&mut self) {
        unsafe {
            let _ = SetEvent(*self.stop.0);
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Follower {
    pub fn start(guid: String, status: Status, control: Option<Control>) -> Result<Self> {
        // SAFETY: an unnamed manual-reset event, closed when both sides are done with it.
        let stop = std::sync::Arc::new(Event(unsafe { Owned::new(CreateEventW(None, true, false, None)?) }));
        let seen = stop.clone();
        let thread = std::thread::Builder::new().name("rustymix-settings".into()).spawn(move || {
            let _ = place::write(&place::status(&guid), &status);
            if let Some(control) = control {
                follow(&guid, control, *seen.0)
            }
        })?;
        Ok(Self { stop, thread: Some(thread) })
    }
}

fn follow(guid: &str, mut control: Control, stop: HANDLE) {
    let path = place::settings(guid);
    let mut last = None;
    // SAFETY: the notification is ours, and closed below.
    let change = unsafe {
        let what = FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_LAST_WRITE;
        FindFirstChangeNotificationW(&HSTRING::from(place::data().as_path()), false, what).ok()
    };
    loop {
        // A file that is missing means "leave the sound alone". One that cannot be read this moment means nothing.
        let text = match std::fs::metadata(&path) {
            Ok(m) if m.len() <= LARGEST => std::fs::read(&path).ok(),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(Vec::new()),
            _ => None,
        };
        if text.is_some() && text != last {
            let settings = text.as_deref().filter(|t| !t.is_empty()).map(serde_json::from_slice);
            match settings.transpose() {
                Ok(settings) => control.set(settings.unwrap_or_default()),
                Err(e) => crate::log(|| format!("settings: {e}")),
            }
            last = text;
        }
        crate::timing();
        let events: Vec<HANDLE> = [stop].into_iter().chain(change).collect();
        let woken = unsafe { WaitForMultipleObjects(&events, false, LOOK) };
        if woken == WAIT_OBJECT_0 {
            break;
        }
        if woken.0 == WAIT_OBJECT_0.0 + 1
            && let Some(change) = change
        {
            let _ = unsafe { FindNextChangeNotification(change) };
        }
    }
    if let Some(change) = change {
        let _ = unsafe { FindCloseChangeNotification(change) };
    }
}
