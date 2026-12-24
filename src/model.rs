//! What the mixer is: four categories, which app goes in which, their volumes and how the ChatMix wheel bends Game and Chat.
//! Pure: no Windows here, so all of it is tested on any machine.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Category {
    Game,
    Chat,
    Media,
    Aux,
}

impl Category {
    pub const ALL: [Category; 4] = [Category::Game, Category::Chat, Category::Media, Category::Aux];

    pub fn name(self) -> &'static str {
        match self {
            Category::Game => "Game",
            Category::Chat => "Chat",
            Category::Media => "Media",
            Category::Aux => "Aux",
        }
    }

    pub fn index(self) -> usize {
        self as usize
    }
}

/// rustymix's light or dark look. `System` follows Windows' app mode (Settings › Personalization › Colors).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ThemeChoice {
    #[default]
    System,
    Light,
    Dark,
}

impl ThemeChoice {
    pub const ALL: [ThemeChoice; 3] = [ThemeChoice::System, ThemeChoice::Light, ThemeChoice::Dark];

    pub fn name(self) -> &'static str {
        match self {
            ThemeChoice::System => "System",
            ThemeChoice::Light => "Light",
            ThemeChoice::Dark => "Dark",
        }
    }

    /// Whether the window is dark, given whether Windows is.
    pub fn is_dark(self, system_dark: bool) -> bool {
        match self {
            ThemeChoice::System => system_dark,
            ThemeChoice::Light => false,
            ThemeChoice::Dark => true,
        }
    }
}

/// The key an app is known by: its program's file name, lower case (`discord.exe`). Windows' own system sounds have no program of
/// their own and use [`SYSTEM_SOUNDS`].
pub type AppKey = String;

pub const SYSTEM_SOUNDS: &str = "@system-sounds";

/// One category's own settings.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Channel {
    /// 0..=1.
    pub volume: f32,
    pub muted: bool,
}

impl Default for Channel {
    fn default() -> Self {
        Channel { volume: 1.0, muted: false }
    }
}

/// Everything that is kept between runs (`%APPDATA%\rustymix\config.json`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub studio: crate::studio::Studio,
    /// Game, Chat, Media, Aux in that order.
    pub channels: [Channel; 4],
    /// Where each app goes. An app not named here goes to `unassigned`.
    pub assign: BTreeMap<AppKey, Category>,
    /// Hidden apps stay assigned but silent while the mixer is running.
    pub hidden_apps: BTreeSet<AppKey>,
    /// Each app's own volume inside its category, 0..=1 (missing: 1).
    pub app_volume: BTreeMap<AppKey, f32>,
    /// Where an app that has no place of its own goes (Sonar: Game, its default device).
    pub unassigned: Category,
    /// Whether the wheel's Game side also turns Media and Aux down (Sonar: only Game).
    pub wheel_moves_media: bool,
    pub wheel_moves_aux: bool,
    /// The on-screen ChatMix, -1 (all Game) ..= 1 (all Chat), used when no headset with a wheel is connected.
    pub manual_chatmix: f32,
    /// Whether the wheel is listened to at all.
    pub use_wheel: bool,
    pub start_with_windows: bool,
    /// Started with Windows: stay in the notification area instead of opening the window.
    pub start_hidden: bool,
    pub theme: ThemeChoice,
    /// Whether the HyperGlass backdrop is enabled for the main window.
    pub hyperglass_enabled: bool,
    /// Whether closing the window leaves rustymix running in the notification area.
    pub close_to_tray: bool,
}

impl Default for Config {
    fn default() -> Self {
        let mut assign = BTreeMap::new();
        for exe in DEFAULT_CHAT {
            assign.insert(exe.to_string(), Category::Chat);
        }
        for exe in DEFAULT_MEDIA {
            assign.insert(exe.to_string(), Category::Media);
        }
        assign.insert(SYSTEM_SOUNDS.to_string(), Category::Aux);
        Config {
            studio: Default::default(),
            channels: Default::default(),
            assign,
            hidden_apps: BTreeSet::new(),
            app_volume: BTreeMap::new(),
            unassigned: Category::Game,
            wheel_moves_media: false,
            wheel_moves_aux: false,
            manual_chatmix: 0.0,
            use_wheel: false,
            start_with_windows: false,
            start_hidden: true,
            theme: ThemeChoice::System,
            hyperglass_enabled: true,
            close_to_tray: true,
        }
    }
}

/// Voice apps: Chat from the first start.
const DEFAULT_CHAT: &[&str] = &[
    "discord.exe",
    "discordptb.exe",
    "discordcanary.exe",
    "teamspeak.exe",
    "ts3client_win64.exe",
    "ts3client_win32.exe",
    "mumble.exe",
    "slack.exe",
    "ms-teams.exe",
    "teams.exe",
    "zoom.exe",
    "skype.exe",
    "guilded.exe",
    "element.exe",
    "signal.exe",
    "whatsapp.exe",
    "telegram.exe",
    "vesktop.exe",
];

/// Music, video and the web: Media from the first start.
const DEFAULT_MEDIA: &[&str] = &[
    "spotify.exe",
    "applemusic.exe",
    "itunes.exe",
    "tidal.exe",
    "deezer.exe",
    "amazon music.exe",
    "foobar2000.exe",
    "musicbee.exe",
    "aimp.exe",
    "vlc.exe",
    "mpv.exe",
    "mpc-hc64.exe",
    "mpc-be64.exe",
    "potplayermini64.exe",
    "plexamp.exe",
    "chrome.exe",
    "msedge.exe",
    "firefox.exe",
    "brave.exe",
    "opera.exe",
    "vivaldi.exe",
    "zen.exe",
];

impl Config {
    pub fn updated(mut self) -> Self {
        self.studio = self.studio.updated();
        self
    }

    pub fn category_of(&self, app: &str) -> Category {
        self.assign.get(app).copied().unwrap_or(self.unassigned)
    }

    pub fn app_volume(&self, app: &str) -> f32 {
        self.app_volume.get(app).copied().unwrap_or(1.0).clamp(0.0, 1.0)
    }

    pub fn channel(&self, c: Category) -> &Channel {
        &self.channels[c.index()]
    }

    pub fn channel_mut(&mut self, c: Category) -> &mut Channel {
        &mut self.channels[c.index()]
    }

    /// Whether the wheel's Game side applies to `c`.
    fn on_game_side(&self, c: Category) -> bool {
        match c {
            Category::Game => true,
            Category::Media => self.wheel_moves_media,
            Category::Aux => self.wheel_moves_aux,
            Category::Chat => false,
        }
    }

    /// A category's level after its slider, its mute and the wheel.
    pub fn category_level(&self, c: Category, wheel: Balance) -> f32 {
        let ch = self.channel(c);
        if ch.muted || self.studio.muted {
            return 0.0;
        }
        let bend = if c == Category::Chat {
            wheel.chat
        } else if self.on_game_side(c) {
            wheel.game
        } else {
            1.0
        };
        (self.studio.master.clamp(0., 1.) * ch.volume.clamp(0.0, 1.0) * bend).clamp(0.0, 1.0)
    }

    /// The volume to give an app's audio session.
    pub fn session_level(&self, app: &str, wheel: Balance) -> f32 {
        if self.hidden_apps.contains(app) {
            return 0.0;
        }
        self.category_level(self.category_of(app), wheel) * self.app_volume(app)
    }

    /// Someone set an app's volume outside the mixer (Windows' own volume mixer, or the app itself) to `observed`: the app's own
    /// slider takes the part of it that is not the category's, so the two stay in step instead of fighting. Nothing is learnt while
    /// the category is silent (muted, or the wheel all the way over): there is nothing to divide by. Gives whether it changed.
    pub fn adopt_outside_change(&mut self, app: &str, observed: f32, wheel: Balance) -> bool {
        let level = self.category_level(self.category_of(app), wheel);
        if self.hidden_apps.contains(app) || level < 0.02 {
            return false;
        }
        let v = (observed / level).clamp(0.0, 1.0);
        if (v - self.app_volume(app)).abs() < 0.005 {
            return false;
        }
        self.app_volume.insert(app.to_string(), v);
        true
    }
}

/// How loud the wheel lets Game and Chat be, each 0..=1. Both 1 in the middle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Balance {
    pub game: f32,
    pub chat: f32,
}

impl Balance {
    #[cfg(test)]
    pub const NEUTRAL: Balance = Balance { game: 1.0, chat: 1.0 };

    /// What the Arctis 7+ reports: Game and Chat each 0..=100 (both 100 in the middle, the side the wheel is turned away from going
    /// down to 0). Anything else is not a reading.
    pub fn from_headset(game: u8, chat: u8) -> Option<Balance> {
        if game > 100 || chat > 100 || (game == 0 && chat == 0) {
            return None;
        }
        Some(Balance { game: game as f32 / 100.0, chat: chat as f32 / 100.0 })
    }

    /// The on-screen slider: -1 is all Game, 1 all Chat.
    pub fn from_position(p: f32) -> Balance {
        let p = p.clamp(-1.0, 1.0);
        Balance { game: if p > 0.0 { 1.0 - p } else { 1.0 }, chat: if p < 0.0 { 1.0 + p } else { 1.0 } }
    }

    /// Back to -1..=1, for drawing.
    pub fn position(self) -> f32 {
        self.chat.min(1.0) - self.game.min(1.0)
    }
}

/// The name an app is shown by: its program's name without `.exe`, first letter up (`discord.exe` → `Discord`).
pub fn display_name(app: &str) -> String {
    if app == SYSTEM_SOUNDS {
        return "System sounds".into();
    }
    let stem = app.strip_suffix(".exe").unwrap_or(app);
    let mut c = stem.chars();
    match c.next() {
        Some(f) => f.to_uppercase().chain(c).collect(),
        None => app.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hiding_survives_reload_and_preserves_the_original_mix() {
        let mut c: Config = serde_json::from_str(r#"{"use_wheel":true}"#).unwrap();
        assert!(c.use_wheel && c.hidden_apps.is_empty());
        let key = "discord.exe";
        c.app_volume.insert(key.into(), 0.6);
        c.hidden_apps.insert(key.into());
        let mut c: Config = serde_json::from_str(&serde_json::to_string(&c).unwrap()).unwrap();
        assert_eq!(c.session_level(key, Balance::NEUTRAL), 0.0);
        assert!(!c.adopt_outside_change(key, 0.9, Balance::NEUTRAL));
        c.hidden_apps.remove(key);
        assert_eq!(c.category_of(key), Category::Chat);
        assert_eq!(c.session_level(key, Balance::NEUTRAL), 0.6);
    }

    #[test]
    fn voice_apps_start_in_chat_and_unknown_ones_in_game() {
        let c = Config::default();
        assert_eq!(c.category_of("discord.exe"), Category::Chat);
        assert_eq!(c.category_of("spotify.exe"), Category::Media);
        assert_eq!(c.category_of("cs2.exe"), Category::Game);
        assert_eq!(c.category_of(SYSTEM_SOUNDS), Category::Aux);
    }

    #[test]
    fn the_wheel_bends_game_and_chat_only() {
        let c = Config::default();
        let toward_chat = Balance::from_headset(30, 100).unwrap();
        assert!((c.category_level(Category::Game, toward_chat) - 0.3).abs() < 1e-6);
        assert_eq!(c.category_level(Category::Chat, toward_chat), 1.0);
        assert_eq!(c.category_level(Category::Media, toward_chat), 1.0);
        assert_eq!(c.category_level(Category::Aux, toward_chat), 1.0);
    }

    #[test]
    fn media_can_follow_the_game_side() {
        let c = Config { wheel_moves_media: true, ..Config::default() };
        let b = Balance::from_headset(50, 100).unwrap();
        assert!((c.category_level(Category::Media, b) - 0.5).abs() < 1e-6);
        assert_eq!(c.category_level(Category::Aux, b), 1.0);
    }

    #[test]
    fn a_session_is_category_times_wheel_times_app() {
        let mut c = Config::default();
        c.channel_mut(Category::Chat).volume = 0.8;
        c.app_volume.insert("discord.exe".into(), 0.5);
        let b = Balance::from_headset(100, 50).unwrap();
        assert!((c.session_level("discord.exe", b) - 0.8 * 0.5 * 0.5).abs() < 1e-6);
        c.channel_mut(Category::Chat).muted = true;
        assert_eq!(c.session_level("discord.exe", b), 0.0);
    }

    #[test]
    fn readings_that_cannot_be_are_refused() {
        assert_eq!(Balance::from_headset(101, 100), None);
        assert_eq!(Balance::from_headset(0, 0), None);
        assert_eq!(Balance::from_headset(100, 100), Some(Balance::NEUTRAL));
    }

    #[test]
    fn the_on_screen_slider_matches_the_wheel() {
        assert_eq!(Balance::from_position(0.0), Balance::NEUTRAL);
        assert_eq!(Balance::from_position(-1.0), Balance { game: 1.0, chat: 0.0 });
        assert_eq!(Balance::from_position(0.5), Balance { game: 0.5, chat: 1.0 });
        for p in [-1.0, -0.25, 0.0, 0.6, 1.0] {
            assert!((Balance::from_position(p).position() - p).abs() < 1e-6);
        }
    }

    #[test]
    fn a_change_made_in_windows_mixer_becomes_the_apps_own_volume() {
        let mut c = Config::default();
        c.channel_mut(Category::Game).volume = 0.5;
        assert!(c.adopt_outside_change("cs2.exe", 0.25, Balance::NEUTRAL));
        assert!((c.app_volume("cs2.exe") - 0.5).abs() < 1e-6);
        // the same value again changes nothing
        assert!(!c.adopt_outside_change("cs2.exe", 0.25, Balance::NEUTRAL));
        // a silent category learns nothing
        c.channel_mut(Category::Game).muted = true;
        assert!(!c.adopt_outside_change("cs2.exe", 0.9, Balance::NEUTRAL));
    }

    #[test]
    fn the_theme_follows_windows_only_when_asked() {
        assert!(ThemeChoice::System.is_dark(true));
        assert!(!ThemeChoice::System.is_dark(false));
        assert!(ThemeChoice::Dark.is_dark(false));
        assert!(!ThemeChoice::Light.is_dark(true));
        let c: Config = serde_json::from_str(r#"{"theme":"Dark"}"#).unwrap();
        assert_eq!(c.theme, ThemeChoice::Dark);
    }

    #[test]
    fn names_read_well() {
        assert_eq!(display_name("discord.exe"), "Discord");
        assert_eq!(display_name(SYSTEM_SOUNDS), "System sounds");
    }

    #[test]
    fn an_old_config_with_missing_fields_still_loads() {
        let c: Config = serde_json::from_str(r#"{"unassigned":"Media"}"#).unwrap();
        assert_eq!(c.unassigned, Category::Media);
        assert_eq!(c.category_of("discord.exe"), Category::Chat);
        assert!(c.hyperglass_enabled);
        assert!(c.close_to_tray);
    }
}

#[cfg(test)]
mod studio_tests {
    use super::*;

    #[test]
    fn legacy_mix_defaults_to_unprocessed_audio() {
        let mut cfg: Config = serde_json::from_str(r#"{"manual_chatmix":0.25,"channels":[{"volume":0.8},{},{},{}]}"#).unwrap();
        let wheel = Balance::from_position(cfg.manual_chatmix);
        assert!(cfg.studio.strips.iter().all(|s| s.output.is_empty() && s.source.is_empty()));
        assert!((cfg.session_level("game.exe", wheel) - 0.6).abs() < 1e-5);
        cfg.studio.master = 0.5;
        assert!((cfg.session_level("game.exe", wheel) - 0.3).abs() < 1e-5);
        assert!(cfg.adopt_outside_change("game.exe", 0.15, wheel));
        assert!((cfg.app_volume("game.exe") - 0.5).abs() < 1e-5);
        cfg.studio.muted = true;
        assert_eq!(cfg.session_level("game.exe", wheel), 0.);
        assert!(!cfg.adopt_outside_change("game.exe", 0.9, wheel));
    }
}
