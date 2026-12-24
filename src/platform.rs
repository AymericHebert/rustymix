//! What only Windows has: one copy running at a time, starting with Windows, the notification-area icon. Elsewhere (a Linux desktop
//! during development) each is a no-op, so the window can still be tried there.

#[cfg(windows)]
mod imp {
    use windows::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, WAIT_OBJECT_0, HWND};
    use windows::Win32::UI::WindowsAndMessaging::{ShowWindow, SW_HIDE, SW_SHOW};
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, REG_SZ, RegDeleteKeyValueW, RegSetKeyValueW};
    use windows::Win32::System::Threading::{CreateEventW, INFINITE, SetEvent, WaitForSingleObject};
    use windows::core::w;

    const RUN_KEY: windows::core::PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");
    const RUN_VALUE: windows::core::PCWSTR = w!("rustymix");

    /// `true` if this is the only copy: it then calls `on_show` each time another copy is started (rustyfiles' Open button on an
    /// already running mixer brings its window up). `false` if another copy runs: it has been asked to show itself, and this one
    /// should end.
    pub fn single_instance(on_show: impl Fn() + Send + 'static) -> bool {
        unsafe {
            let Ok(event) = CreateEventW(None, false, false, w!(r"Local\rustymix-show")) else { return true };
            if GetLastError() == ERROR_ALREADY_EXISTS {
                let _ = SetEvent(event);
                let _ = CloseHandle(event);
                return false;
            }
            let raw = event.0 as usize;
            std::thread::Builder::new()
                .name("rustymix-show".into())
                .spawn(move || {
                    let event = HANDLE(raw as *mut _);
                    while WaitForSingleObject(event, INFINITE) == WAIT_OBJECT_0 {
                        on_show();
                    }
                })
                .ok();
            true
        }
    }

    /// Says something without a window of our own.
    pub fn tell(text: &str) {
        use windows::Win32::UI::WindowsAndMessaging::{MB_ICONWARNING, MessageBoxW};
        unsafe { MessageBoxW(None, &windows::core::HSTRING::from(text), w!("RustyMix"), MB_ICONWARNING) };
    }

    /// Hides or restores the existing HWND without destroying GPUI's window state.
    pub fn set_window_visible(hwnd: isize, visible: bool) {
        if hwnd == 0 { return; }
        unsafe {
            let _ = ShowWindow(HWND(hwnd as *mut _), if visible { SW_SHOW } else { SW_HIDE });
        }
    }

    /// Puts this program (as it is now: an update moves it to a new folder, so this is written again at every start) in the
    /// user's Run key, or takes it out.
    pub fn set_start_with_windows(on: bool) -> Result<(), String> {
        unsafe {
            let err = if on {
                let exe = std::env::current_exe().map_err(|e| e.to_string())?;
                let command: Vec<u16> = format!("\"{}\" --tray", exe.display()).encode_utf16().chain([0]).collect();
                RegSetKeyValueW(HKEY_CURRENT_USER, RUN_KEY, RUN_VALUE, REG_SZ.0, Some(command.as_ptr().cast()), (command.len() * 2) as u32)
            } else {
                let e = RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN_KEY, RUN_VALUE);
                // (already gone is fine)
                if e.0 == 2 { windows::Win32::Foundation::WIN32_ERROR(0) } else { e }
            };
            if err.0 == 0 { Ok(()) } else { Err(windows::core::Error::from_hresult(windows::core::HRESULT::from_win32(err.0)).message()) }
        }
    }
}

#[cfg(not(windows))]
mod imp {
    pub fn single_instance(_on_show: impl Fn() + Send + 'static) -> bool {
        true
    }

    pub fn tell(text: &str) {
        eprintln!("{text}");
    }

    pub fn set_window_visible(_hwnd: isize, _visible: bool) {}

    pub fn set_start_with_windows(_on: bool) -> Result<(), String> {
        Ok(())
    }
}

pub use imp::*;
