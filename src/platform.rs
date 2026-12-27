//! What only Windows has: one copy running at a time, starting with Windows, the notification-area icon. Elsewhere (a Linux desktop
//! during development) each is a no-op, so the window can still be tried there.

#[cfg(windows)]
mod imp {
    use windows::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, WAIT_OBJECT_0, HWND};
    use windows::Win32::Foundation::{POINT, RECT};
    use windows::Win32::Graphics::Dwm::{DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute};
    use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromPoint};
    use windows::Win32::UI::HiDpi::{GetDpiForMonitor, GetSystemMetricsForDpi, MDT_EFFECTIVE_DPI};
    use windows::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow, IsWindowVisible, SM_CXSMICON, ShowWindow, SW_HIDE, SW_SHOW};
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_DWORD, RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW};
    use windows::Win32::System::Threading::{CreateEventW, INFINITE, SetEvent, WaitForSingleObject};
    use windows::core::w;

    use crate::corner::Area;

    const RUN_KEY: windows::core::PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");
    const RUN_VALUE: windows::core::PCWSTR = w!("rustymix");

    /// `true` if this is the only copy: it then calls `on_show` each time another copy is started (rustyfiles' Open button on an
    /// already running mixer brings its window up). `false` if another copy runs: it has been asked to show itself, and this one
    /// should end.
    pub fn single_instance(on_show: impl Fn() + Send + 'static) -> bool {
        unsafe {
            let Ok(event) = CreateEventW(None, false, false, w!(r"Local\rustymix-show")) else { return true };
            if GetLastError() == ERROR_ALREADY_EXISTS {
                // (only the program the user just started may put a window in front, so it passes that on)
                let _ = AllowSetForegroundWindow(ASFW_ANY);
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

    pub fn window_visible(hwnd: isize) -> bool {
        unsafe { IsWindowVisible(HWND(hwnd as *mut _)) }.as_bool()
    }

    /// Asks for Windows 11's round corners. `false` where windows have none.
    pub fn round_corners(hwnd: isize) -> bool {
        let round = DWMWCP_ROUND;
        // SAFETY: Windows reads one value of that size during the call
        unsafe {
            DwmSetWindowAttribute(HWND(hwnd as *mut _), DWMWA_WINDOW_CORNER_PREFERENCE, (&raw const round).cast(), size_of_val(&round) as u32)
        }
        .is_ok()
    }

    /// The screen the icon is on, or the main one: which it is, all of it, the part without the taskbar, and its scale.
    pub fn screen(icon: Option<Area>) -> Option<(u64, Area, Area, f32)> {
        let area = |r: RECT| Area { left: r.left, top: r.top, right: r.right, bottom: r.bottom };
        let (at, or) = match icon {
            Some(i) => (POINT { x: (i.left + i.right) / 2, y: (i.top + i.bottom) / 2 }, MONITOR_DEFAULTTONEAREST),
            None => (POINT::default(), MONITOR_DEFAULTTOPRIMARY),
        };
        unsafe {
            let monitor = MonitorFromPoint(at, or);
            let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            let (mut x, mut y) = (96, 96);
            GetMonitorInfoW(monitor, &mut info).as_bool().then_some(())?;
            GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut x, &mut y).ok()?;
            Some((monitor.0 as u64, area(info.rcMonitor), area(info.rcWork), x as f32 / 96.))
        }
    }

    /// Whether the taskbar is light, and how many pixels wide an icon by the clock is.
    pub fn taskbar() -> (bool, u32) {
        let (mut light, mut len) = (0u32, 4);
        let key = w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
        // SAFETY: Windows writes at most `len` bytes, and only during the call
        unsafe {
            // (where the value is missing the taskbar is dark)
            let _ = RegGetValueW(HKEY_CURRENT_USER, key, w!("SystemUsesLightTheme"), RRF_RT_REG_DWORD, None, Some((&raw mut light).cast()), Some(&mut len));
            let scale = screen(None).map_or(1., |s| s.3);
            (light != 0, GetSystemMetricsForDpi(SM_CXSMICON, (scale * 96.).round() as u32).max(16) as u32)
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

    pub fn window_visible(_hwnd: isize) -> bool {
        true
    }

    pub fn round_corners(_hwnd: isize) -> bool {
        false
    }

    pub fn screen(_icon: Option<crate::corner::Area>) -> Option<(u64, crate::corner::Area, crate::corner::Area, f32)> {
        None
    }

    pub fn set_start_with_windows(_on: bool) -> Result<(), String> {
        Ok(())
    }
}

pub use imp::*;
