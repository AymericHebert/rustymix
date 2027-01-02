//! Looks at the programs that run: which has its window in front (for the games' profiles), what they are called, and their icons.

use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::sync::Arc;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::Graphics::Gdi::{BI_RGB, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DeleteObject, GetDC, GetDIBits, HBITMAP, ReleaseDC};
use windows::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW};
use windows::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS};
use windows::Win32::UI::Shell::{SHFILEINFOW, SHGFI_ICON, SHGFI_LARGEICON, SHGetFileInfoW};
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyIcon, EnumChildWindows, EnumWindows, GW_OWNER, GWL_EXSTYLE, GetForegroundWindow, GetIconInfo, GetWindow, GetWindowLongW, GetWindowTextW,
    GetWindowThreadProcessId, HICON, ICONINFO, IsWindowVisible, PrivateExtractIconsW, WS_EX_TOOLWINDOW,
};
use windows::core::{BOOL, HSTRING, Owned, PCWSTR};

use crate::audio::{file_name, program};
use crate::games::{Program, Switch, says};
use crate::model::{AppKey, SYSTEM_SOUNDS, app_of};
use crate::shared::{Icons, Shared};

/// How often to look what is in front.
const LOOK: Duration = Duration::from_secs(1);
/// What holds the window of a Store app.
const FRAME: &str = "applicationframehost.exe";
const SONAR: &str = "steelseriessonar.exe";

pub fn spawn(shared: Shared) {
    std::thread::Builder::new().name("rustymix-programs".into()).spawn(move || run(&shared)).expect("programs thread");
}

fn run(shared: &Shared) {
    let mut switch = Switch::default();
    let mut running = HashMap::new();
    // the process each app was last looked up by
    let mut known: HashMap<AppKey, u32> = HashMap::new();
    let mut tried: HashSet<AppKey> = HashSet::new();
    let mut every_other = false;
    loop {
        // (enough for what starts and ends)
        every_other = !every_other;
        if every_other {
            running = processes();
        }
        let games: HashSet<AppKey> = shared.lock().config.games.keys().cloned().collect();
        let front = if games.is_empty() { None } else { in_front() };
        let game = switch.look(Instant::now(), front.as_deref(), |k| games.contains(k), |k| running.contains_key(k)).cloned();
        let listing = {
            let mut s = shared.lock();
            s.sonar = running.contains_key(SONAR);
            s.game = game;
            if s.own_eq.as_ref().is_some_and(|g| s.game.as_ref() != Some(g) && !running.contains_key(g)) {
                s.own_eq = None;
            }
            if s.follow_game() {
                log::info!("profile of: {}", s.config.playing.as_ref().map_or("no game", |p| &p.game));
            }
            std::mem::take(&mut s.list_programs)
        };
        if listing {
            let open = open_programs(&games);
            shared.lock().open_programs = open;
        }
        look_up(shared, &running, &mut known, &mut tried);
        std::thread::sleep(LOOK);
    }
}

/// Finds the name and the icon of every app the window shows, once for each time it was started.
fn look_up(shared: &Shared, running: &HashMap<AppKey, u32>, known: &mut HashMap<AppKey, u32>, tried: &mut HashSet<AppKey>) {
    let (wanted, have) = {
        let s = shared.lock();
        let c = &s.config;
        // (an app that is only assigned may never have been on this PC)
        let keys = s.apps.iter().map(|a| &a.key).chain(c.games.keys()).chain(c.programs.keys()).filter(|k| *k != SYSTEM_SOUNDS);
        (keys.cloned().collect::<HashSet<_>>(), c.programs.clone())
    };
    for key in wanted {
        let old = have.get(&key);
        let path = match running.get(&key) {
            Some(pid) if known.get(&key) == Some(pid) => continue,
            Some(pid) => {
                known.insert(key.clone(), *pid);
                let Some(path) = program(*pid, false) else { continue };
                path
            }
            // not open: as it was the last time
            None => match old.filter(|_| !tried.contains(&key)) {
                Some(p) => p.path.clone(),
                None => continue,
            },
        };
        let first = tried.insert(key.clone());
        let moved = old.is_none_or(|p| p.path != path);
        if !first && !moved {
            continue;
        }
        if moved {
            // (a name that was known stays, if the new file has none)
            let name = file_says(&path, &key).or(old.map(|p| p.name.clone())).unwrap_or_default();
            let mut s = shared.lock();
            s.config.programs.insert(key.clone(), Program { name, path: path.clone() });
            s.dirty = true;
        }
        if let Some(icons) = icon(&path) {
            Arc::make_mut(&mut shared.lock().icons).insert(key, icons);
        }
    }
}

/// Every app that runs, with one of its processes: the first, which is the one that started the others.
fn processes() -> HashMap<AppKey, u32> {
    let mut all = HashMap::new();
    unsafe {
        let Ok(list) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return all };
        let list = Owned::new(list);
        let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(*list, &mut entry);
        while more.is_ok() {
            let end = entry.szExeFile.iter().position(|c| *c == 0).unwrap_or(entry.szExeFile.len());
            let key = app_of(String::from_utf16_lossy(&entry.szExeFile[..end]).to_lowercase());
            all.entry(key).or_insert(entry.th32ProcessID);
            more = Process32NextW(*list, &mut entry);
        }
    }
    all
}

/// The process a window belongs to. A Store app's is inside a frame that Windows draws.
fn owner(window: HWND) -> Option<(u32, String)> {
    unsafe extern "system" fn inside(child: HWND, found: LPARAM) -> BOOL {
        // SAFETY: `found` is the pair below, which lives until the call is over
        let (frame, pid) = unsafe { &mut *(found.0 as *mut (u32, u32)) };
        let mut of = 0;
        unsafe { GetWindowThreadProcessId(child, Some(&mut of)) };
        if of != 0 && of != *frame {
            *pid = of;
        }
        (*pid == 0).into()
    }
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(window, Some(&mut pid)) };
    let path = program(pid, false)?;
    if file_name(&path) != FRAME {
        return Some((pid, path));
    }
    let mut found = (pid, 0u32);
    let _ = unsafe { EnumChildWindows(Some(window), Some(inside), LPARAM(&raw mut found as isize)) };
    Some((found.1, program(found.1, false)?))
}

/// The app whose window is in front. `None` for RustyMix's own.
fn in_front() -> Option<AppKey> {
    let window = unsafe { GetForegroundWindow() };
    if window.is_invalid() {
        return None;
    }
    let (pid, path) = owner(window)?;
    (pid != std::process::id()).then(|| app_of(file_name(&path)))
}

/// The programs that have a window, by name, without those that are games already.
fn open_programs(games: &HashSet<AppKey>) -> Vec<(AppKey, Program)> {
    unsafe extern "system" fn each(window: HWND, list: LPARAM) -> BOOL {
        // SAFETY: `list` is the one below, which lives until the call is over
        let list = unsafe { &mut *(list.0 as *mut Vec<HWND>) };
        let mut hidden = 0u32;
        unsafe {
            let _ = DwmGetWindowAttribute(window, DWMWA_CLOAKED, (&raw mut hidden).cast(), 4);
            let tool = GetWindowLongW(window, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0 != 0;
            let owned = GetWindow(window, GW_OWNER).is_ok_and(|o| !o.is_invalid());
            if IsWindowVisible(window).as_bool() && hidden == 0 && !tool && !owned {
                list.push(window);
            }
        }
        true.into()
    }
    let mut windows: Vec<HWND> = Vec::new();
    let _ = unsafe { EnumWindows(Some(each), LPARAM(&raw mut windows as isize)) };
    let mut all: Vec<(AppKey, Program)> = Vec::new();
    for window in windows {
        let mut text = [0u16; 128];
        let len = unsafe { GetWindowTextW(window, &mut text) }.max(0) as usize;
        let title = crate::paste::name(&String::from_utf16_lossy(&text[..len]));
        let Some((pid, path)) = owner(window).filter(|_| !title.is_empty()) else { continue };
        let key = app_of(file_name(&path));
        // (the desktop is a window too)
        if pid == std::process::id() || key == "explorer.exe" || games.contains(&key) || all.iter().any(|a| a.0 == key) {
            continue;
        }
        let name = file_says(&path, &key).unwrap_or(title);
        all.push((key, Program { name, path }));
    }
    all.sort_by_cached_key(|a| a.1.name.to_lowercase());
    all
}

/// What the program's file says it is called.
fn file_says(path: &str, key: &str) -> Option<String> {
    let path = HSTRING::from(path);
    unsafe {
        let len = GetFileVersionInfoSizeW(&path, None);
        let mut data = vec![0u8; len as usize];
        if len == 0 || GetFileVersionInfoW(&path, None, len, data.as_mut_ptr().cast()).is_err() {
            return None;
        }
        // SAFETY: what Windows gives points into `data`, and is as long as it says
        let value = |name: &str| -> Option<(*const c_void, u32)> {
            let (mut at, mut len) = (std::ptr::null_mut(), 0);
            VerQueryValueW(data.as_ptr().cast(), &HSTRING::from(name), &mut at, &mut len).as_bool().then_some(())?;
            (!at.is_null() && len > 0).then_some((at.cast_const(), len))
        };
        // the language the texts are in, or the usual ones
        let own = value(r"\VarFileInfo\Translation").filter(|v| v.1 >= 4).map(|(at, _)| {
            let [a, b] = at.cast::<[u16; 2]>().read_unaligned();
            format!("{a:04x}{b:04x}")
        });
        let text = |name: &str| {
            let languages = own.iter().map(String::as_str).chain(["040904b0", "040904e4", "000004b0"]);
            let found = languages.into_iter().find_map(|l| value(&format!(r"\StringFileInfo\{l}\{name}")));
            let Some((at, len)) = found else { return String::new() };
            let text = std::slice::from_raw_parts(at.cast::<u16>(), len as usize);
            String::from_utf16_lossy(text.split(|c| *c == 0).next().unwrap_or_default())
        };
        says(&text("FileDescription"), &text("ProductName"), key)
    }
}

/// The icon of a program's file.
fn icon(path: &str) -> Option<Icons> {
    const SIDE: u32 = 64;
    unsafe {
        let mut long = [0u16; 260];
        let mut found = [HICON::default()];
        if path.encode_utf16().count() < long.len() {
            path.encode_utf16().zip(&mut long).for_each(|(c, to)| *to = c);
            if PrivateExtractIconsW(&long, 0, SIDE as i32, SIDE as i32, Some(&mut found), None, 0) == u32::MAX {
                found[0] = HICON::default();
            }
        }
        if found[0].is_invalid() {
            // (one that has none of its own: what the Explorer shows)
            let mut info = SHFILEINFOW::default();
            let path = HSTRING::from(path);
            SHGetFileInfoW(PCWSTR(path.as_ptr()), Default::default(), Some(&mut info), size_of::<SHFILEINFOW>() as u32, SHGFI_ICON | SHGFI_LARGEICON);
            found[0] = info.hIcon;
        }
        if found[0].is_invalid() {
            return None;
        }
        let mut info = ICONINFO::default();
        let read = GetIconInfo(found[0], &mut info);
        let _ = DestroyIcon(found[0]);
        read.ok()?;
        let result = pixels(info.hbmColor).and_then(|(side, mut colour)| {
            // An old icon has no alpha, but a second picture that is white where it is clear.
            if colour.iter().skip(3).step_by(4).all(|a| *a == 0)
                && let Some((_, mask)) = pixels(info.hbmMask).filter(|m| m.0 == side)
            {
                colour.chunks_mut(4).zip(mask.chunks(4)).for_each(|(c, m)| c[3] = if m[0] == 0 { 255 } else { 0 });
            }
            crate::icon::icons(side, &colour)
        });
        let _ = (DeleteObject(info.hbmColor.into()), DeleteObject(info.hbmMask.into()));
        result
    }
}

/// A square picture, from its top, each pixel blue, green, red and alpha.
fn pixels(bitmap: HBITMAP) -> Option<(u32, Vec<u8>)> {
    if bitmap.is_invalid() {
        return None;
    }
    unsafe {
        let screen = GetDC(None);
        let mut info = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, ..Default::default() }, ..Default::default() };
        // (without room for the pixels it tells the size)
        let sized = GetDIBits(screen, bitmap, 0, 0, None, &mut info, DIB_RGB_COLORS) != 0;
        let (wide, high) = (info.bmiHeader.biWidth, info.bmiHeader.biHeight.abs());
        let mut data = Vec::new();
        let mut lines = 0;
        if sized && wide == high && (1..=256).contains(&wide) {
            data = vec![0u8; (wide * high * 4) as usize];
            info.bmiHeader = BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: wide,
                biHeight: -high,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            };
            lines = GetDIBits(screen, bitmap, 0, high as u32, Some(data.as_mut_ptr().cast()), &mut info, DIB_RGB_COLORS);
        }
        ReleaseDC(None, screen);
        (lines == high && lines > 0).then_some((wide as u32, data))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_own_programs_have_a_name_and_an_icon() {
        let windows = std::env::var("SystemRoot").unwrap();
        for exe in ["notepad.exe", "regedit.exe", "explorer.exe"] {
            let path = [format!(r"{windows}\{exe}"), format!(r"{windows}\System32\{exe}")].into_iter().find(|p| std::path::Path::new(p).exists());
            let Some(path) = path else { continue };
            assert!(file_says(&path, exe).is_some(), "{path} has no name");
            assert!(icon(&path).is_some(), "{path} has no icon");
        }
        assert!(file_says(r"C:\no\such.exe", "such.exe").is_none());
    }

    #[test]
    fn this_very_program_is_running() {
        let exe = file_name(&program(std::process::id(), false).unwrap());
        assert!(processes().contains_key(&exe));
    }
}
