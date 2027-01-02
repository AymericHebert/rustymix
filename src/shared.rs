//! What the audio engine, the headset reader and the window share, behind one lock. Each side holds it only to copy in or out.

use std::collections::HashMap;
use std::fs::File;
use std::io::{ErrorKind, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use crate::games::Program;
use crate::model::{AppKey, Balance, Category, Config, is_sonar};
use crate::studio::MIC;

/// An app that has sound open right now, as the window shows it.
#[derive(Clone, Debug, Default)]
pub struct LiveApp {
    pub key: AppKey,
    /// Whether it is playing (an open but quiet session is listed too, greyed).
    pub active: bool,
    /// Its loudest session's level just now, 0..=1, for the meter.
    pub peak: f32,
    /// It keeps setting its own volume, so the mixer leaves that alone.
    pub own_volume: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum AppFilter {
    All,
    Playing,
    Visible,
    Hidden,
    Category(Category),
}

impl AppFilter {
    pub const OPTIONS: [(Self, &'static str); 8] = [
        (Self::All, "All"),
        (Self::Playing, "Playing"),
        (Self::Visible, "Visible"),
        (Self::Hidden, "Hidden"),
        (Self::Category(Category::Game), "Game"),
        (Self::Category(Category::Chat), "Chat"),
        (Self::Category(Category::Media), "Media"),
        (Self::Category(Category::Aux), "Aux"),
    ];

    pub fn rows(self, cfg: &Config, apps: &[LiveApp], search: &str) -> Vec<(AppKey, bool)> {
        // Keep hidden apps reachable even after their last session closes.
        let mut known = std::collections::BTreeMap::new();
        for key in cfg.assign.keys().chain(&cfg.hidden_apps) {
            known.insert(key, false);
        }
        for app in apps {
            known.insert(&app.key, app.active);
        }
        known.retain(|key, _| !is_sonar(key));
        let query = search.trim().to_lowercase();
        let mut rows = Vec::new();
        for (key, active) in known {
            let hidden = cfg.hidden_apps.contains(key);
            let matches = match self {
                Self::All => true,
                Self::Playing => active,
                Self::Visible => !hidden,
                Self::Hidden => hidden,
                Self::Category(c) => cfg.category_of(key) == c,
            };
            if matches && (query.is_empty() || key.to_lowercase().contains(&query)
                || cfg.name_of(key).to_lowercase().contains(&query))
            {
                rows.push((key.clone(), active));
            }
        }
        rows.sort_by_cached_key(|(key, active)| (!active, cfg.name_of(key).to_lowercase()));
        rows
    }
}

/// The headset as last read.
#[derive(Clone, Debug)]
pub struct Headset {
    pub name: String,
    /// Game and Chat as the wheel sets them, 0..=100.
    pub game: u8,
    pub chat: u8,
    /// 0..=100, if the headset (not just the dongle) is on.
    pub battery: Option<u8>,
    pub charging: bool,
}

/// How the engine inside Windows (see `setup`) is doing on a device.
#[cfg_attr(not(windows), allow(dead_code))]
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Health {
    #[default]
    Absent,
    /// In place, but nothing has used the device since.
    Waiting,
    Working(rustymix_sound::place::Status),
    /// It does its work, but this version of the app brings a newer one.
    Outdated,
    /// Something else, such as a Windows or driver update, has undone the setup.
    Broken(&'static str),
}

pub enum MicChange {
    Level(f32),
    Mute(bool),
}

/// What the microphone does just now, whoever sets its level: Windows, or RustyMix where it carries the sound itself.
pub struct Mic {
    /// The device, if Windows' own level counts.
    pub device: Option<String>,
    pub volume: f32,
    pub muted: bool,
    pub peak: f32,
}

impl Mic {
    pub fn of_device((id, volume, muted, peak): &(String, f32, bool, f32)) -> Self {
        Mic { device: Some(id.clone()), volume: *volume, muted: *muted, peak: *peak }
    }

    pub fn now(config: &Config, engine: &Health, hardware: Option<&(String, f32, bool, f32)>, peak: f32, monitor: bool) -> Self {
        let (voice, mic) = (&config.studio.voice, &config.studio.strips[MIC]);
        // Where RustyMix sends the microphone on by itself, that is the level that counts.
        let direct = *engine != Health::Absent || mic.output.is_empty() && !monitor;
        match hardware.filter(|h| direct && h.0 == mic.source) {
            Some(h) => Self::of_device(h),
            None => Mic { device: None, volume: voice.volume, muted: voice.muted, peak },
        }
    }

    /// For the meter.
    pub fn sound(&self) -> f32 {
        self.volume * self.peak.sqrt().min(1.)
    }
}

/// How loud a group is, for its meter: its loudest app, after that one's own volume.
pub fn group_sound(config: &Config, apps: &[LiveApp], c: Category, balance: Balance) -> f32 {
    let here = apps.iter().filter(|a| config.category_of(&a.key) == c && !config.hidden_apps.contains(&a.key));
    // (it moves within what the fader lets through)
    config.category_level(c, balance) * here.map(|a| a.peak * config.app_volume(&a.key)).fold(0., f32::max).sqrt()
}

#[derive(Default)]
pub struct State {
    /// What Windows' own level of a microphone is to become, see `ask_mic`.
    pub mic_request: Vec<(String, MicChange)>,
    pub hardware: Option<(String, f32, bool, f32)>,
    pub devices: Vec<crate::studio::Device>,
    /// The engine on the chosen headset and on the chosen microphone.
    pub engine: [Health; 2],
    /// The GUIDs of all devices that have the engine.
    pub engine_on: Vec<String>,
    /// Windows is being asked to put the engine in place or take it out, and why that failed the last time.
    pub setting_up: bool,
    pub setup_error: Option<String>,
    /// Everything opened before then is dead.
    pub audio_restarted: bool,
    pub status: [String; 5],
    pub mic_peak: f32,
    /// The microphone is played back to the user, until they stop it or the window closes.
    pub monitor: bool,
    pub catalog: crate::profiles::Catalog,
    pub config: Config,
    /// The config changed and is not on disk yet.
    pub dirty: bool,
    pub apps: Vec<LiveApp>,
    pub headset: Option<Headset>,
    /// Where the wheel stood when the ChatMix was put back to the middle. It counts again as soon as it is turned.
    pub wheel_ignored_at: Option<(u8, u8)>,
    /// The game being played that has a profile, and the one the user wants their own EQ for until it is closed.
    pub game: Option<AppKey>,
    pub own_eq: Option<AppKey>,
    /// The pictures of programs, large and small.
    pub icons: Arc<HashMap<AppKey, Icons>>,
    /// The Games list is shown and wants to know the programs that have a window, and those.
    pub list_programs: bool,
    pub open_programs: Vec<(AppKey, Program)>,
    /// SteelSeries Sonar runs as well.
    pub sonar: bool,
    /// Why the engine is not working, if it is not.
    pub engine_error: Option<String>,
    /// Asks the engine to give every app back the volume it had before and stop.
    pub restore_and_stop: bool,
    /// The engine has done that.
    pub stopped: bool,
    /// Nothing is left but the settings and the program, which go when the app ends.
    pub uninstalled: bool,
}

/// A program's picture, twice as large as it is shown in a list and in a button.
pub type Icons = [Arc<gpui_kit::RenderImage>; 2];
pub const ICONS: [u32; 2] = [56, 34];

impl State {
    /// Asks the engine to give everything back and stop. The output's own EQ has to be there again before that is heard and saved.
    pub fn stop(&mut self) {
        self.dirty |= self.config.playing.is_some();
        self.config.play(None);
        self.restore_and_stop = true;
    }

    /// The game whose profile is to play.
    pub fn plays(&self) -> Option<AppKey> {
        self.game.clone().filter(|g| self.own_eq.as_ref() != Some(g))
    }

    /// Puts that profile in place, or the output's own EQ back. Gives whether anything changed.
    pub fn follow_game(&mut self) -> bool {
        let plays = self.plays().filter(|g| self.config.games.contains_key(g));
        if self.restore_and_stop || self.config.playing.as_ref().map(|p| &p.game) == plays.as_ref() {
            return false;
        }
        self.config.play(plays.as_deref());
        self.dirty = true;
        true
    }

    /// Changes the config and marks it for saving.
    pub fn change(&mut self, f: impl FnOnce(&mut Config)) {
        let before = self.config.clone();
        f(&mut self.config);
        self.dirty |= self.config != before;
    }

    /// Asks the audio thread for a level or a mute of the microphone. Only the last of each counts.
    pub fn ask_mic(&mut self, id: String, change: MicChange) {
        self.mic_request.retain(|(_, c)| std::mem::discriminant(c) != std::mem::discriminant(&change));
        self.mic_request.push((id, change));
    }

    pub fn mic(&self) -> Mic {
        Mic::now(&self.config, &self.engine[1], self.hardware.as_ref(), self.mic_peak, self.monitor)
    }

    /// For the meters: Game, Chat, Media, Aux, the microphone, and everything that plays.
    pub fn levels(&self) -> [f32; 6] {
        let balance = self.balance();
        let [game, chat, media, aux] = Category::ALL.map(|c| group_sound(&self.config, &self.apps, c, balance));
        [game, chat, media, aux, self.mic().sound(), game.max(chat).max(media).max(aux)]
    }

    /// Takes in what the headset says, or that it is gone.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn hear_headset(&mut self, headset: Option<Headset>) {
        if headset.as_ref().map(|h| (h.game, h.chat)) != self.wheel_ignored_at {
            self.wheel_ignored_at = None;
        }
        self.headset = headset;
    }

    /// Game and Chat both full again. A wheel that is somewhere else is ignored until it is turned.
    pub fn center_chatmix(&mut self) {
        if self.wheel_decides() {
            self.wheel_ignored_at = self.headset.as_ref().map(|h| (h.game, h.chat));
        } else {
            self.change(|c| c.turn_chatmix(0.));
        }
    }

    /// The wheel sets the balance, not the slider on the screen.
    pub fn wheel_decides(&self) -> bool {
        self.config.use_wheel && self.headset.is_some()
    }

    /// How the wheel (or, without one, the on-screen slider) sets Game and Chat right now.
    pub fn balance(&self) -> Balance {
        if self.config.use_wheel
            && let Some(h) = &self.headset
            && let Some(b) = Balance::from_headset(h.game, h.chat)
        {
            return if self.wheel_ignored_at == Some((h.game, h.chat)) { Balance::NEUTRAL } else { b };
        }
        Balance::from_position(self.config.manual_chatmix)
    }
}

#[derive(Clone, Default)]
pub struct Shared(Arc<Mutex<State>>);

impl Shared {
    pub fn new(config: Config) -> Shared {
        Shared(Arc::new(Mutex::new(State { config, ..State::default() })))
    }

    pub fn lock(&self) -> MutexGuard<'_, State> {
        // a panic elsewhere does not make the mixer's numbers wrong: go on with them
        self.0.lock().unwrap_or_else(|p| p.into_inner())
    }
}

pub fn config_path() -> Option<PathBuf> {
    if let Some(d) = std::env::var_os("RUSTYMIX_CONFIG_DIR").filter(|d| !d.is_empty()) {
        return Some(PathBuf::from(d).join("config.json"));
    }
    Some(dirs::config_dir()?.join("rustymix").join("config.json"))
}

/// The settings file could not be read. It is then kept under another name before a new one takes its place.
static UNREAD: AtomicBool = AtomicBool::new(false);

pub fn load_config() -> Config {
    let Some(path) = config_path() else { return Config::default() };
    read_config(&path).unwrap_or_else(|e| {
        log::warn!("{}: {e}; starting from the defaults", path.display());
        UNREAD.store(true, Relaxed);
        Config::default()
    })
}

/// The settings in this file, or the defaults if there is none.
fn read_config(path: &Path) -> Result<Config, String> {
    let mut tries = 0;
    let bytes = loop {
        match std::fs::read(path) {
            Ok(bytes) => break bytes,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Config::default()),
            // (another program has it open for a moment, a virus scanner usually)
            Err(_) if tries < 10 => std::thread::sleep(Duration::from_millis(100)),
            Err(e) => return Err(e.to_string()),
        }
        tries += 1;
    };
    serde_json::from_slice(&bytes).map(Config::updated).map_err(|e| e.to_string())
}

/// Where a settings file goes that could not be read.
pub fn unread_path(path: &Path) -> PathBuf {
    path.with_file_name("config.unread.json")
}

pub fn save_config(config: &Config) -> Result<(), String> {
    let path = config_path().ok_or("no settings folder")?;
    if UNREAD.load(Relaxed) {
        match std::fs::rename(&path, unread_path(&path)) {
            Err(e) if e.kind() != ErrorKind::NotFound => return Err(format!("the old ones cannot be kept: {e}")),
            _ => UNREAD.store(false, Relaxed),
        }
    }
    write_config(&path, config)
}

/// Writes beside and renames over, so a crash half way leaves the old file whole.
fn write_config(path: &Path, config: &Config) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let tmp = path.with_extension("json.tmp");
    let text = serde_json::to_vec_pretty(config).map_err(|e| e.to_string())?;
    // (on the disk before it gets its name, or a power cut could leave an empty file)
    let write = || File::create(&tmp).and_then(|mut f| f.write_all(&text).and_then(|()| f.sync_all()));
    write().and_then(|()| std::fs::rename(&tmp, path)).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_combine_with_search_and_include_hidden_offline_apps() {
        let mut cfg = Config::default();
        cfg.hidden_apps.insert("offline.exe".into());
        let apps = [LiveApp { key: "discord.exe".into(), active: true, ..Default::default() }];
        assert_eq!(AppFilter::Hidden.rows(&cfg, &apps, " OFF "), [("offline.exe".into(), false)]);
        assert!(AppFilter::Visible.rows(&cfg, &apps, "offline").is_empty());
        assert_eq!(AppFilter::Playing.rows(&cfg, &apps, ".EXE"), [("discord.exe".into(), true)]);
        assert_eq!(AppFilter::Category(Category::Chat).rows(&cfg, &apps, "discord.exe").len(), 1);
        assert!(AppFilter::Category(Category::Game).rows(&cfg, &apps, "discord.exe").is_empty());
        assert_eq!(AppFilter::All.rows(&cfg, &apps, "System sounds").len(), 1);
        cfg.assign.insert("steelseriessonar.exe".into(), Category::Aux);
        assert!(AppFilter::All.rows(&cfg, &apps, "steelseries").is_empty());
    }

    #[test]
    fn the_config_survives_a_round_trip() {
        let dir = std::env::temp_dir().join(format!("rustymix-test-{}", std::process::id()));
        // SAFETY: the only test that touches the environment
        unsafe { std::env::set_var("RUSTYMIX_CONFIG_DIR", &dir) };
        let mut c = Config::default();
        c.assign.insert("cs2.exe".into(), Category::Aux);
        c.channel_mut(Category::Media).volume = 0.3;
        save_config(&c).unwrap();
        assert_eq!(load_config(), c);

        // One that is damaged is kept, and the next settings are saved all the same.
        let (path, damaged) = (config_path().unwrap(), r#"{"channels": [{"volu"#);
        std::fs::write(&path, damaged).unwrap();
        assert_eq!(load_config(), Config::default());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), damaged);
        save_config(&c).unwrap();
        assert_eq!(std::fs::read_to_string(unread_path(&path)).unwrap(), damaged);
        save_config(&Config::default()).unwrap();
        assert_eq!(std::fs::read_to_string(unread_path(&path)).unwrap(), damaged);
        // So is one that cannot be read at all. (A folder in its place is as good as a file that is locked.)
        std::fs::remove_file(&path).unwrap();
        std::fs::create_dir(&path).unwrap();
        std::fs::remove_file(unread_path(&path)).unwrap();
        assert_eq!(load_config(), Config::default());
        save_config(&c).unwrap();
        assert!(unread_path(&path).is_dir());
        assert_eq!(load_config(), c);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn without_a_headset_the_on_screen_slider_decides() {
        let s = Shared::new(Config { manual_chatmix: 1.0, ..Config::default() });
        assert_eq!(s.lock().balance().game, 0.0);
        s.lock().headset = Some(Headset { name: "x".into(), game: 100, chat: 40, battery: None, charging: false });
        assert_eq!(s.lock().balance().game, 0.0);
        s.lock().config.use_wheel = true;
        assert_eq!(s.lock().balance(), Balance { game: 1.0, chat: 0.4 });
        s.lock().config.use_wheel = false;
        assert_eq!(s.lock().balance().game, 0.0);
    }

    #[test]
    fn back_to_the_middle_counts_until_the_wheel_is_turned() {
        let s = Shared::new(Config { manual_chatmix: 1.0, ..Config::default() });
        let mut s = s.lock();
        s.center_chatmix();
        assert_eq!((s.balance(), s.dirty), (Balance::NEUTRAL, true));

        let at = |game, battery| Some(Headset { name: "x".into(), game, chat: 100, battery: Some(battery), charging: false });
        s.config.manual_chatmix = 0.5;
        s.config.use_wheel = true;
        s.hear_headset(at(40, 75));
        s.center_chatmix();
        assert_eq!((s.balance(), s.config.manual_chatmix), (Balance::NEUTRAL, 0.5));
        s.hear_headset(at(40, 50));
        assert_eq!(s.balance(), Balance::NEUTRAL, "only the battery changed");
        s.hear_headset(at(50, 50));
        assert_eq!(s.balance().game, 0.5);
        s.hear_headset(at(40, 50));
        assert_eq!(s.balance().game, 0.4, "the wheel counts again, also where it was");
        s.center_chatmix();
        s.hear_headset(None);
        s.hear_headset(at(40, 50));
        assert_eq!(s.balance().game, 0.4);
    }
}
