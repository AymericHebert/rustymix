//! Takes RustyMix off this PC, with everything it has put there. First what can fail or be refused: the volumes go back and Windows
//! gets rid of the engine ([`begin`]). Then the user's settings and the program itself ([`erase`]), which nothing needs any more.
use crate::model::display_name;
use crate::shared::{Shared, State, config_path};
use std::path::Path;
use std::time::{Duration, Instant};

/// Gives the apps their sound back and removes the engine. If that does not work out, RustyMix goes on as before.
pub fn begin(shared: &Shared) -> Result<(), String> {
    // The volumes first: once Windows' audio has restarted, the apps may no longer be there to give them back to.
    shared.lock().restore_and_stop = true;
    let since = Instant::now();
    while !shared.lock().stopped {
        if since.elapsed() > Duration::from_secs(10) {
            shared.lock().restore_and_stop = false;
            return Err("The mixer does not answer. Quit RustyMix, start it and try again".into());
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let result = crate::setup::remove_all();
    let mut s = shared.lock();
    if result.is_err() {
        (s.restore_and_stop, s.stopped) = (false, false);
        drop(s);
        crate::start_audio(shared);
    } else {
        s.uninstalled = true;
    }
    result
}

/// [`begin`] from the window. The app ends by itself when it is done.
pub fn request(shared: Shared) {
    if std::mem::replace(&mut shared.lock().setting_up, true) {
        return;
    }
    shared.lock().setup_error = None;
    std::thread::spawn(move || {
        let result = begin(&shared);
        let mut s = shared.lock();
        s.setting_up = false;
        s.audio_restarted = true;
        s.setup_error = result.err();
    });
}

/// The settings, the entry that starts RustyMix with Windows, and the program. The last thing this process does.
pub fn erase() {
    if let Err(e) = crate::platform::set_start_with_windows(false) {
        log::warn!("start with Windows: {e}");
    }
    if let Some(path) = config_path() {
        remove_settings(&path);
    }
    #[cfg(windows)]
    if let Ok(exe) = std::env::current_exe() {
        remove_texts(exe.parent().unwrap_or(&exe));
        if let Err(e) = remove_program(&exe) {
            log::warn!("removing the program: {e}");
        }
    }
}

fn remove_settings(path: &Path) {
    for file in [path, &path.with_extension("json.tmp")] {
        let _ = std::fs::remove_file(file);
    }
    // (stays if there is anything else in it)
    let _ = path.parent().map(std::fs::remove_dir);
}

/// The texts that came in the ZIP with the program, if it is really them.
#[cfg_attr(not(windows), allow(dead_code))]
fn remove_texts(folder: &Path) {
    let words = |t: &str| t.split_whitespace().map(str::to_string).collect::<Vec<_>>();
    let license = |t: &str| words(t) == words(include_str!("../LICENSE"));
    let readme = |t: &str| t.contains(r#"<h1 align="center">RustyMix</h1>"#);
    let ours = |name: &str, is: &dyn Fn(&str) -> bool| {
        let file = folder.join(name);
        if std::fs::read_to_string(&file).is_ok_and(|t| is(&t)) {
            let _ = std::fs::remove_file(file);
        }
    };
    ours("LICENSE", &license);
    ours("README.md", &readme);
}

/// Whether the program's folder is one made for it, and not say the desktop.
#[cfg_attr(not(windows), allow(dead_code))]
fn own_folder(folder: &Path) -> bool {
    folder.file_name().is_some_and(|n| n.to_string_lossy().to_lowercase().starts_with("rustymix"))
}

/// A running program cannot be deleted, so this leaves a command behind that does it as soon as we have ended.
#[cfg(windows)]
fn remove_program(exe: &Path) -> std::io::Result<()> {
    use std::os::windows::process::CommandExt;
    const NO_WINDOW: u32 = 0x0800_0000;
    let system = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
    let mut cmd = std::process::Command::new(Path::new(&system).join(r"System32\cmd.exe"));
    // (the paths go in as variables: whatever characters are in them, they are not read as commands)
    let mut line = r#"/d /v:off /c (for /l %i in (1,1,30) do @if exist "%RUSTYMIX_EXE%" (del /f /q "%RUSTYMIX_EXE%" & ping -n 2 127.0.0.1))"#.to_string();
    cmd.env("RUSTYMIX_EXE", exe);
    if let Some(folder) = exe.parent().filter(|f| own_folder(f)) {
        cmd.env("RUSTYMIX_FOLDER", folder);
        // (only an empty one goes)
        line += r#" & rmdir "%RUSTYMIX_FOLDER%""#;
    }
    use std::process::Stdio;
    cmd.raw_arg(line).current_dir(&system).creation_flags(NO_WINDOW);
    cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn()?;
    Ok(())
}

/// The apps that are not there to get their own volume or output back, for which Windows would remember what RustyMix set last.
pub fn missed(s: &State) -> Vec<String> {
    let (config, balance) = (&s.config, s.balance());
    let outputs = &config.studio.previous_outputs;
    let changed = |k: &String| (config.session_level(k, balance) - config.app_volume(k)).abs() > 0.01;
    let keys: std::collections::BTreeSet<_> =
        config.app_volume.keys().filter(|k| changed(k)).chain(outputs.keys()).filter(|k| !s.apps.iter().any(|a| a.key == **k)).collect();
    keys.into_iter().map(|k| display_name(k)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_our_own_files_go() {
        let dir = std::env::temp_dir().join(format!("rustymix-uninstall-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let put = |name: &str, text: &str| std::fs::write(dir.join(name), text).unwrap();
        let left = || {
            let mut v: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|f| f.unwrap().file_name().into_string().unwrap()).collect();
            v.sort();
            v
        };
        put("LICENSE", "somebody else's");
        put("README.md", "# Another program");
        put("config.json", "{}");
        remove_texts(&dir);
        remove_settings(&dir.join("config.json"));
        assert_eq!(left(), ["LICENSE", "README.md"]);

        put("LICENSE", &include_str!("../LICENSE").replace('\r', "").replace('\n', "\r\n"));
        put("README.md", include_str!("../README.md"));
        remove_texts(&dir);
        put("config.json", "{}");
        remove_settings(&dir.join("config.json"));
        assert!(!dir.exists());

        assert!(own_folder(Path::new("a/RustyMix-0.3.0-x64")) && !own_folder(Path::new("a/Downloads")));
    }

    #[test]
    fn apps_that_are_closed_and_were_changed_are_named() {
        let mut s = State::default();
        for app in ["game.exe", "open.exe", "discord.exe"] {
            s.config.app_volume.insert(app.into(), 1.);
        }
        s.apps.push(crate::shared::LiveApp { key: "open.exe".into(), active: false, peak: 0. });
        assert!(missed(&s).is_empty());
        s.config.channel_mut(crate::model::Category::Game).volume = 0.5;
        s.config.studio.previous_outputs.insert("moved.exe".into(), Default::default());
        assert_eq!(missed(&s), [display_name("game.exe"), display_name("moved.exe")]);
    }
}
