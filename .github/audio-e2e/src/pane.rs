//! RustyMix's small window, used as a person does: with the mouse, the keyboard and the icon by the clock.
use crate::*;
use std::path::PathBuf;
use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::Shell::{NOTIFYICONIDENTIFIER, Shell_NotifyIconGetRect};
use windows::Win32::UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*};

/// Where things are in the window. A new layout needs new places here.
pub const EQUALIZER: (i32, i32) = (119, 22);
const SETTINGS: (i32, i32) = (449, 22);
/// The button on the card in the middle of the graph. (It is lower with a longer name of the output, but never by more than itself.)
pub const SET_UP: (i32, i32) = (150, 280);
/// The light and the word beside it, and the button in the menu that opens there.
pub const STATUS: (i32, i32) = (460, 68);
pub const REMOVE: (i32, i32) = (300, 166);
/// With Settings scrolled to its end.
const QUIT: (i32, i32) = (454, 401);

pub struct Pane {
    pub mixer: PathBuf,
}
impl Pane {
    fn window(&self) -> Result<HWND> {
        unsafe { FindWindowW(None, w!("rustymix")) }
    }
    pub fn visible(&self) -> bool {
        self.window().is_ok_and(|w| unsafe { IsWindowVisible(w).as_bool() })
    }
    /// Waits until the window is there or gone.
    pub fn becomes(&self, visible: bool) -> bool {
        (0..50).any(|_| {
            sleep(100);
            self.visible() == visible
        })
    }
    /// Brings the window up if something took the focus from it, by starting the program once more.
    pub fn show(&self) -> Result<HWND> {
        if !self.visible() {
            let _ = Command::new(&self.mixer).status();
            println!("     the window came up again: {}", self.becomes(true));
        }
        let window = self.window()?;
        let _ = unsafe { SetForegroundWindow(window) };
        sleep(500);
        Ok(window)
    }
    pub fn click(&self, (x, y): (i32, i32)) -> Result<()> {
        let window = self.show()?;
        let mut at = POINT { x, y };
        let _ = unsafe { ClientToScreen(window, &mut at) };
        click_at(at)?;
        sleep(700);
        Ok(())
    }
    /// Quits with the button in Settings.
    pub fn quit(&self) -> Result<()> {
        self.click(SETTINGS)?;
        self.scroll_down()?;
        self.click(QUIT)
    }
    fn scroll_down(&self) -> Result<()> {
        let mut at = POINT { x: 250, y: 300 };
        let _ = unsafe { ClientToScreen(self.show()?, &mut at) };
        unsafe { SetCursorPos(at.x, at.y)? };
        sleep(200);
        for _ in 0..30 {
            mouse(MOUSEEVENTF_WHEEL, -120);
            sleep(15);
        }
        sleep(500);
        Ok(())
    }
}

fn mouse(flag: MOUSE_EVENT_FLAGS, turn: i32) {
    let mouse = INPUT_0 { mi: MOUSEINPUT { dwFlags: flag, mouseData: turn as u32, ..Default::default() } };
    unsafe { SendInput(&[INPUT { r#type: INPUT_MOUSE, Anonymous: mouse }], size_of::<INPUT>() as i32) };
}
fn click_at(at: POINT) -> Result<()> {
    unsafe { SetCursorPos(at.x, at.y)? };
    sleep(300);
    mouse(MOUSEEVENTF_LEFTDOWN, 0);
    sleep(100);
    mouse(MOUSEEVENTF_LEFTUP, 0);
    Ok(())
}
fn press(key: VIRTUAL_KEY) {
    for flags in [KEYBD_EVENT_FLAGS(0), KEYEVENTF_KEYUP] {
        let ki = INPUT_0 { ki: KEYBDINPUT { wVk: key, dwFlags: flags, ..Default::default() } };
        unsafe { SendInput(&[INPUT { r#type: INPUT_KEYBOARD, Anonymous: ki }], size_of::<INPUT>() as i32) };
        sleep(50);
    }
}

/// Saves what the screen shows.
fn picture(name: &str) {
    unsafe {
        let (w, h) = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
        let screen = GetDC(None);
        let memory = CreateCompatibleDC(Some(screen));
        let bitmap = CreateCompatibleBitmap(screen, w, h);
        let before = SelectObject(memory, bitmap.into());
        let _ = BitBlt(memory, 0, 0, w, h, Some(screen), 0, 0, SRCCOPY);
        SelectObject(memory, before);
        let header = BITMAPINFOHEADER { biSize: 40, biWidth: w, biHeight: h, biPlanes: 1, biBitCount: 24, ..Default::default() };
        let mut info = BITMAPINFO { bmiHeader: header, ..Default::default() };
        let mut pixels = vec![0u8; ((w * 3 + 3) / 4 * 4 * h) as usize];
        GetDIBits(memory, bitmap, 0, h as u32, Some(pixels.as_mut_ptr().cast()), &mut info, DIB_RGB_COLORS);
        let mut file = b"BM".to_vec();
        for v in [54 + pixels.len() as u32, 0, 54, 40, w as u32, h as u32, 1 | 24 << 16, 0, pixels.len() as u32, 0, 0, 0, 0] {
            file.extend(v.to_le_bytes());
        }
        file.extend(pixels);
        std::fs::create_dir_all("pictures").unwrap();
        std::fs::write(format!("pictures/{name}.bmp"), file).unwrap();
        let _ = (DeleteObject(bitmap.into()), DeleteDC(memory), ReleaseDC(None, screen));
    }
}

/// Where Windows shows RustyMix's icon.
fn icon() -> Result<RECT> {
    unsafe {
        let owner = FindWindowW(w!("tray_icon_app"), None)?;
        let which = |id| NOTIFYICONIDENTIFIER { cbSize: size_of::<NOTIFYICONIDENTIFIER>() as u32, hWnd: owner, uID: id, ..Default::default() };
        // (the number depends on how many menu items were made before it)
        (0..30).find_map(|id| Shell_NotifyIconGetRect(&which(id)).ok()).ok_or(Error::empty())
    }
}

/// Takes the icon out of the panel under `^`, as dragging it onto the taskbar does. (Windows 11 puts every new one in there.)
fn pin(mixer: &Path) {
    let icons = r"HKCU\Control Panel\NotifyIconSettings";
    let name = mixer.file_name().unwrap().to_str().unwrap();
    let out = Command::new("reg").args(["query", icons, "/s", "/d", "/f", name]).output().unwrap();
    for key in String::from_utf8_lossy(&out.stdout).lines().filter(|l| l.starts_with("HKEY")) {
        println!("     on the taskbar: {key}");
        let _ = Command::new("reg").args(["add", key, "/v", "IsPromoted", "/t", "REG_DWORD", "/d", "1", "/f"]).status();
    }
    sleep(2000);
}

/// Makes the taskbar light or dark, as Windows' own settings do.
fn taskbar(light: bool) {
    let key = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";
    let value = if light { "1" } else { "0" };
    let _ = Command::new("reg").args(["add", key, "/v", "SystemUsesLightTheme", "/t", "REG_DWORD", "/d", value, "/f"]).status();
    let what = w!("ImmersiveColorSet");
    unsafe { SendMessageTimeoutW(HWND_BROADCAST, WM_SETTINGCHANGE, WPARAM(0), LPARAM(what.as_ptr() as isize), SMTO_ABORTIFHUNG, 2000, None) };
    // (RustyMix looks once a second)
    sleep(4000);
}
/// How many pixels of the screen in `area` have this colour.
fn count(area: RECT, [r, g, b]: [i32; 3]) -> usize {
    let screen = unsafe { GetDC(None) };
    let all = (area.top..area.bottom).flat_map(|y| (area.left..area.right).map(move |x| (x, y)));
    let found = all.map(|(x, y)| unsafe { GetPixel(screen, x, y) }.0 as i32).filter(|c| {
        [(c & 255, r), (c >> 8 & 255, g), (c >> 16 & 255, b)].iter().all(|(got, want)| (got - want).abs() <= 8)
    });
    let found = found.count();
    unsafe { ReleaseDC(None, screen) };
    found
}

/// Plays a "game" that has a profile. The settings on the disk tell which EQ is on.
fn game(pane: &Pane, settings: &Path, check: &mut impl FnMut(&str, bool)) -> Result<()> {
    let text = || std::fs::read_to_string(settings).unwrap_or_default().split_whitespace().collect::<String>();
    let soon = |seconds: u32, ok: &dyn Fn(&str) -> bool| {
        (0..seconds * 4).any(|_| {
            sleep(250);
            ok(&text())
        })
    };
    let playing = |t: &str| t.contains(r#""playing":{"game":"charmap.exe""#) && t.contains(r#""preamp":-3.5"#);
    let own = |t: &str| t.contains(r#""playing":null"#);
    let game = Kid(Command::new("charmap.exe").spawn().unwrap());
    let found = (0..40).find_map(|_| {
        sleep(250);
        unsafe { FindWindowW(w!("MyUniqueWindowClass"), None).or_else(|_| FindWindowW(None, w!("Character Map"))) }.ok()
    });
    let Some(window) = found else {
        game.kill();
        check("the game's window opens", false);
        return Ok(());
    };
    let in_front = (0..20).any(|_| {
        sleep(500);
        let mut at = RECT::default();
        if unsafe { !IsWindowVisible(window).as_bool() || GetWindowRect(window, &mut at).is_err() } {
            return false;
        }
        if unsafe { GetForegroundWindow() } != window {
            // (only who was clicked last may put a window in front)
            let _ = click_at(POINT { x: (at.left + at.right) / 2, y: at.top + 12 });
            let _ = unsafe { SetForegroundWindow(window) };
            sleep(500);
        }
        unsafe { GetForegroundWindow() == window }
    });
    if !in_front {
        let (mut title, mut at, other) = ([0u16; 100], RECT::default(), unsafe { GetForegroundWindow() });
        let len = unsafe { GetWindowTextW(other, &mut title) } as usize;
        let _ = unsafe { GetWindowRect(window, &mut at) };
        println!("     {other:?} {:?} is in front of {window:?} at {at:?}", String::from_utf16_lossy(&title[..len]));
    }
    check("the game is in front", in_front);
    picture("7 The game");
    check("a game in front plays its profile", soon(10, &playing));
    check("the program's own name is known", soon(5, &|t| t.contains("CharacterMap")));
    // RustyMix over the game changes nothing
    pane.click(EQUALIZER)?;
    picture("8 Equalizer, a game in front");
    sleep(12_000);
    check("the profile goes on under RustyMix's own window", playing(&text()));
    pane.click((203, 22))?;
    pane.click((360, 105))?;
    sleep(1500);
    picture("8 Profiles, Games");
    game.kill();
    check("the own EQ comes back when the game closes", soon(10, &own));
    pane.click(SETTINGS)
}

/// `audio-e2e window path\to\rustymix.exe`: the window opens above the clock and goes away again, every page shows, and Quit ends it.
/// Saves pictures.
pub fn run(mixer: &str) -> Result<()> {
    let mixer = Path::new(mixer).canonicalize().unwrap();
    let dir = std::env::temp_dir().join("rustymix-window");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let settings = dir.join("config.json");
    std::fs::write(&settings, r#"{"games":{"charmap.exe":{"name":"For the game","preamp":-3.5}}}"#).unwrap();
    let mut failed = 0;
    let mut check = |what: &str, ok: bool| {
        println!("{} {what}", if ok { "ok  " } else { "FAIL" });
        failed += !ok as usize;
    };
    let mut app = Kid(Command::new(&mixer).arg("--tray").env("RUSTYMIX_CONFIG_DIR", &dir).spawn().unwrap());
    sleep(5000);
    let pane = Pane { mixer };
    check("started by the clock, without a window", !pane.visible());

    pin(&pane.mixer);
    let icon = icon()?;
    println!("     the icon is at {icon:?}");
    let middle = POINT { x: (icon.left + icon.right) / 2, y: (icon.top + icon.bottom) / 2 };
    let mut screen = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    let _ = unsafe { GetMonitorInfoW(MonitorFromPoint(middle, MONITOR_DEFAULTTONEAREST), &mut screen) };
    picture("0 before");
    click_at(middle)?;
    check("a click on the icon opens it", pane.becomes(true));
    sleep(3000);
    let (window, work) = (pane.window()?, screen.rcWork);
    let mut at = RECT::default();
    unsafe { GetWindowRect(window, &mut at)? };
    println!("     it is at {at:?}, and Windows leaves {work:?} free");
    check("just above the taskbar", at.bottom <= work.bottom && at.bottom >= work.bottom - 30 && at.right <= work.right && at.top >= work.top);
    check("it has the keyboard", unsafe { GetForegroundWindow() } == window);
    check("it is not in the taskbar", unsafe { GetWindowLongW(window, GWL_EXSTYLE) } as u32 & WS_EX_TOOLWINDOW.0 != 0);
    picture("1 Mixer");
    click_at(middle)?;
    check("another click on the icon closes it", pane.becomes(false));
    sleep(1000);
    check("and it stays closed", !pane.visible());

    click_at(middle)?;
    check("the icon opens it again", pane.becomes(true));
    sleep(1000);
    press(VK_ESCAPE);
    check("Escape closes it", pane.becomes(false));

    click_at(middle)?;
    check("the icon opens it again", pane.becomes(true));
    sleep(1000);
    click_at(POINT { x: work.left + 250, y: work.top + 20 })?;
    check("a click elsewhere closes it", pane.becomes(false));

    for (name, x) in [("2 Equalizer", EQUALIZER.0), ("3 Profiles", 203), ("4 Microphone", 293), ("5 Apps", 373), ("6 Settings", SETTINGS.0)] {
        pane.click((x, 22))?;
        check(name, pane.visible());
        picture(name);
    }
    pane.scroll_down()?;
    picture("7 Settings, the end");
    game(&pane, &settings, &mut check)?;
    // (what ending a task politely does, and Alt+F4)
    unsafe { PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0))? };
    check("closing it leaves RustyMix by the clock", pane.becomes(false) && app.0.try_wait().unwrap().is_none());
    let _ = unsafe { SetCursorPos(work.left + 250, work.top + 20) };
    // the handle with the colour is in one of two oranges, see `docs/icon.py`
    for (light, name, colour, other) in [
        (false, "9 A dark taskbar", [255, 144, 104], [196, 67, 26]),
        (true, "10 A light taskbar", [196, 67, 26], [255, 144, 104]),
    ] {
        taskbar(light);
        picture(name);
        let found = (count(icon, colour), count(icon, other));
        println!("     {found:?} pixels in the two colours");
        check(name, found.0 >= 6 && found.1 == 0);
    }
    pane.quit()?;
    let gone = (0..60).any(|_| {
        sleep(100);
        app.0.try_wait().unwrap().is_some()
    });
    check("Quit ends it", gone);
    if !gone {
        picture("11 not ended");
        app.kill();
    }
    assert_eq!(failed, 0, "see FAIL above");
    Ok(())
}
