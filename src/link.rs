//! Lets rustydeck, which turns an iPad into a deck for this PC, show the Mixer and use it.
//!
//! The two talk through a named pipe (`pipe.rs`) that only programs of the same Windows user on the same PC can open. Each message is
//! one line of JSON. What rustydeck changes goes the same way as in the window: through `Config`, which the audio thread follows.
//! Without "Let rustydeck control RustyMix" in Settings it learns the version and nothing else, and changes nothing.
//!
//! | rustydeck asks | |
//! |---|---|
//! | `{"type":"watch","levels":true,"apps":true}` | what it shows just now, so that the rest is not sent |
//! | `{"type":"set","n":1,"channel":"game","volume":0.5}` | `muted` in the place of `volume`, or both |
//! | `{"type":"balance","n":2,"position":-0.2}` | the ChatMix, -1 (all Game) to 1 (all Chat). While the wheel sets it, only 0 works, until the wheel is turned |
//! | `{"type":"move","n":3,"app":"discord.exe","to":"chat"}` | puts an app in another group |
//! | `{"type":"icon","app":"discord.exe"}` | an app's picture |
//!
//! | RustyMix says | |
//! |---|---|
//! | `hello` | its version, and that of this link; once |
//! | `mixer` | everything but the meters and the apps, when it changes; `null` if the setting is off |
//! | `levels` | how loud Game, Chat, Media, Aux, the microphone and everything are, 20 times a second |
//! | `apps` | the open apps that are not hidden, when something about them changes |
//! | `icon` | 56 × 56 pixels, each blue, green, red and alpha, in Base64; `null` if there is none |
//! | `done` | how the question with that `n` went: `ok`, or a `reason` |

#[cfg(windows)]
mod pipe;

use std::io;
use std::time::Duration;

use base64::Engine as _;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::model::{AppKey, Category};
use crate::shared::{ICONS, MicChange, Shared, State};

/// Goes up when rustydeck would no longer understand.
const VERSION: u32 = 1;
/// How often to look for news: while rustydeck shows a mixer, and while it does not.
const SHOWN: Duration = Duration::from_millis(50);
const QUIET: Duration = Duration::from_millis(250);
/// No question is nearly that long.
const LONGEST: usize = 4096;

#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Channel {
    Game,
    Chat,
    Media,
    Aux,
    Mic,
    Master,
}

impl Channel {
    fn category(self) -> Option<Category> {
        Category::ALL.get(self as usize).copied()
    }
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
enum Question {
    Watch { levels: bool, apps: bool },
    Set { n: u32, channel: Channel, volume: Option<f32>, muted: Option<bool> },
    Balance { n: u32, position: f32 },
    Move { n: u32, app: AppKey, to: Channel },
    Icon { app: AppKey },
}

/// Why something was not done.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
enum No {
    /// The setting is off.
    Off,
    Closing,
    /// The wheel on the headset sets the ChatMix.
    Wheel,
    /// That app is no longer open.
    Gone,
    Nonsense,
}

#[derive(Serialize)]
struct Fader {
    volume: f32,
    muted: bool,
}

#[derive(Serialize)]
struct Battery {
    /// 0..=100; missing while the headset is off.
    level: Option<u8>,
    charging: bool,
}

#[derive(Serialize)]
struct Mixer {
    /// Game, Chat, Media and Aux.
    groups: [Fader; 4],
    mic: Fader,
    master: Fader,
    balance: f32,
    /// The wheel sets the balance.
    wheel: bool,
    headset: Option<Battery>,
}

#[derive(Serialize)]
struct App {
    key: AppKey,
    name: String,
    group: &'static str,
    playing: bool,
    icon: bool,
}

/// One connection with rustydeck.
struct Talk {
    shared: Shared,
    levels: bool,
    apps: bool,
    /// What was sent last, to send only what is new: the mixer, the levels, the apps.
    told: [String; 3],
}

impl Talk {
    fn new(shared: Shared) -> Self {
        Talk { shared, levels: false, apps: false, told: Default::default() }
    }

    fn hello() -> String {
        json!({ "type": "hello", "version": env!("CARGO_PKG_VERSION"), "link": VERSION }).to_string()
    }

    /// What changed since the last time.
    fn news(&mut self) -> Vec<String> {
        let now = {
            let s = self.shared.lock();
            let on = s.config.rustydeck;
            [
                line("mixer", on.then(|| mixer(&s))),
                if on && self.levels { line("levels", s.levels().map(|v| (v * 1000.).round() / 1000.)) } else { String::new() },
                if on && self.apps { line("apps", apps(&s)) } else { String::new() },
            ]
        };
        let new = now.iter().zip(&self.told).filter(|(now, told)| now != told && !now.is_empty()).map(|(now, _)| now.clone()).collect();
        self.told = now;
        new
    }

    /// Does what one line asks for, and gives the answer, if it gets one.
    fn hear(&mut self, text: &str) -> Option<String> {
        let question = match serde_json::from_str(text) {
            Ok(q) => q,
            Err(e) => {
                // (not what it says: that could name an app)
                log::warn!("rustydeck asked something unexpected: {:?}", e.classify());
                return None;
            }
        };
        let (n, done) = match question {
            Question::Watch { levels, apps } => {
                (self.levels, self.apps) = (levels, apps);
                // (so that what is on the screen again comes at once)
                self.told[1..].fill(String::new());
                return None;
            }
            Question::Icon { app } => return Some(self.icon(app)),
            Question::Set { n, channel, volume, muted } => (n, self.set(channel, volume, muted)),
            Question::Balance { n, position } => (n, self.balance(position)),
            Question::Move { n, app, to } => (n, self.put(app, to)),
        };
        Some(json!({ "type": "done", "n": n, "ok": done.is_ok(), "reason": done.err() }).to_string())
    }

    fn allowed(s: &State) -> Result<(), No> {
        if s.restore_and_stop {
            return Err(No::Closing);
        }
        if s.config.rustydeck { Ok(()) } else { Err(No::Off) }
    }

    fn set(&self, channel: Channel, volume: Option<f32>, muted: Option<bool>) -> Result<(), No> {
        if volume.is_some_and(|v| !v.is_finite()) {
            return Err(No::Nonsense);
        }
        let volume = volume.map(|v| v.clamp(0., 1.));
        let mut s = self.shared.lock();
        Self::allowed(&s)?;
        // Windows' own level of the microphone, where that is what counts.
        if let Some(id) = (channel == Channel::Mic).then(|| s.mic().device).flatten() {
            let changes = [volume.map(MicChange::Level), muted.map(MicChange::Mute)];
            changes.into_iter().flatten().for_each(|c| s.ask_mic(id.clone(), c));
            return Ok(());
        }
        s.change(|c| {
            let (v, m) = match (channel.category(), channel) {
                (Some(group), _) => {
                    let c = c.channel_mut(group);
                    (&mut c.volume, &mut c.muted)
                }
                (None, Channel::Mic) => (&mut c.studio.voice.volume, &mut c.studio.voice.muted),
                (None, _) => (&mut c.studio.master, &mut c.studio.muted),
            };
            *v = volume.unwrap_or(*v);
            *m = muted.unwrap_or(*m);
        });
        Ok(())
    }

    fn balance(&self, position: f32) -> Result<(), No> {
        let mut s = self.shared.lock();
        Self::allowed(&s)?;
        if !position.is_finite() {
            return Err(No::Nonsense);
        }
        if position == 0. {
            s.center_chatmix();
            return Ok(());
        }
        if s.wheel_decides() {
            return Err(No::Wheel);
        }
        s.change(|c| c.turn_chatmix(position));
        Ok(())
    }

    fn put(&self, app: AppKey, to: Channel) -> Result<(), No> {
        let to = to.category().ok_or(No::Nonsense)?;
        let mut s = self.shared.lock();
        Self::allowed(&s)?;
        // (only what it has been shown)
        if s.config.hidden_apps.contains(&app) || !s.apps.iter().any(|a| a.key == app) {
            return Err(No::Gone);
        }
        s.change(|c| c.put_in(app, to));
        Ok(())
    }

    fn icon(&self, app: AppKey) -> String {
        let picture = {
            let s = self.shared.lock();
            let shown = s.config.rustydeck && !s.config.hidden_apps.contains(&app);
            s.icons.get(&app).filter(|_| shown).map(|i| i[0].clone())
        };
        let pixels = picture.as_ref().and_then(|p| p.as_bytes(0)).map(|p| base64::prelude::BASE64_STANDARD.encode(p));
        json!({ "type": "icon", "app": app, "side": ICONS[0], "bgra": pixels }).to_string()
    }
}

fn line(kind: &'static str, what: impl Serialize) -> String {
    /// (not `json!`, which makes 0.8500000238418579 out of 0.85)
    #[derive(Serialize)]
    struct Line<T> {
        r#type: &'static str,
        #[serde(rename = "is")]
        what: T,
    }
    serde_json::to_string(&Line { r#type: kind, what }).unwrap_or_default()
}

fn mixer(s: &State) -> Mixer {
    let mic = s.mic();
    Mixer {
        groups: Category::ALL.map(|c| s.config.channel(c)).map(|c| Fader { volume: c.volume, muted: c.muted }),
        mic: Fader { volume: mic.volume, muted: mic.muted },
        master: Fader { volume: s.config.studio.master, muted: s.config.studio.muted },
        balance: s.balance().position(),
        wheel: s.wheel_decides(),
        headset: s.headset.as_ref().filter(|_| s.config.use_wheel).map(|h| Battery { level: h.battery, charging: h.charging }),
    }
}

fn apps(s: &State) -> Vec<App> {
    let shown = s.apps.iter().filter(|a| !s.config.hidden_apps.contains(&a.key));
    shown
        .map(|a| App {
            key: a.key.clone(),
            name: s.config.name_of(&a.key),
            group: s.config.category_of(&a.key).name(),
            playing: a.active,
            icon: s.icons.contains_key(&a.key),
        })
        .collect()
}

/// Where the lines go through.
trait Line: Send + 'static {
    /// Waits at most so long for something to come, and adds it to `to`. An error if the other side is gone.
    fn read(&mut self, wait: Duration, to: &mut Vec<u8>) -> io::Result<()>;
    fn write(&mut self, bytes: &[u8]) -> io::Result<()>;
}

/// Until rustydeck or RustyMix closes.
fn serve(shared: Shared, mut line: impl Line) -> io::Result<()> {
    let mut talk = Talk::new(shared.clone());
    let mut heard = Vec::new();
    let mut answers = vec![Talk::hello()];
    while !shared.lock().stopped {
        answers.extend(talk.news());
        if !answers.is_empty() {
            let text: String = answers.drain(..).flat_map(|a| [a, "\n".into()]).collect();
            line.write(text.as_bytes())?;
        }
        line.read(if talk.levels || talk.apps { SHOWN } else { QUIET }, &mut heard)?;
        while let Some(end) = heard.iter().position(|b| *b == b'\n') {
            let text: Vec<u8> = heard.drain(..=end).collect();
            answers.extend(talk.hear(&String::from_utf8_lossy(&text)));
        }
        if heard.len() > LONGEST {
            return Err(io::ErrorKind::InvalidData.into());
        }
    }
    Ok(())
}

/// Talks with whoever connected, in a thread of its own.
fn welcome(shared: &Shared, line: impl Line) {
    let shared = shared.clone();
    let talk = move || {
        log::info!("rustydeck is connected");
        let _ = serve(shared, line);
        log::info!("rustydeck is gone");
    };
    if let Err(e) = std::thread::Builder::new().name("rustymix-link".into()).spawn(talk) {
        log::warn!("talking with rustydeck: {e}");
    }
}

#[cfg(windows)]
pub fn spawn(shared: Shared) {
    let listen = move || {
        loop {
            match pipe::Pipe::wait() {
                Ok(line) => welcome(&shared, line),
                Err(e) => {
                    log::debug!("waiting for rustydeck: {e}");
                    std::thread::sleep(Duration::from_secs(3));
                }
            }
        }
    };
    if let Err(e) = std::thread::Builder::new().name("rustymix-listen".into()).spawn(listen) {
        log::warn!("waiting for rustydeck: {e}");
    }
}

/// Away from Windows, a socket beside the settings, so that the two programs can be tried together there.
#[cfg(not(windows))]
pub fn spawn(shared: Shared) {
    use std::os::unix::net::UnixListener;
    let Some(path) = crate::shared::config_path().map(|p| p.with_file_name("link")) else { return };
    let _ = std::fs::create_dir_all(path.parent().unwrap_or(&path));
    let _ = std::fs::remove_file(&path);
    match UnixListener::bind(&path) {
        Ok(listener) => _ = std::thread::spawn(move || listener.incoming().flatten().for_each(|line| welcome(&shared, line))),
        Err(e) => log::warn!("waiting for rustydeck: {e}"),
    }
}

#[cfg(not(windows))]
impl Line for std::os::unix::net::UnixStream {
    fn read(&mut self, wait: Duration, to: &mut Vec<u8>) -> io::Result<()> {
        self.set_read_timeout(Some(wait))?;
        let mut some = [0; 1024];
        match io::Read::read(self, &mut some) {
            Ok(0) => Err(io::ErrorKind::BrokenPipe.into()),
            Ok(n) => {
                to.extend(&some[..n]);
                Ok(())
            }
            Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => Ok(()),
            Err(e) => Err(e),
        }
    }

    fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        io::Write::write_all(self, bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Config;
    use crate::shared::{Headset, LiveApp};
    use serde_json::Value;

    fn talk() -> (Shared, Talk) {
        let shared = Shared::new(Config::default());
        let app = |key: &str| LiveApp { key: key.into(), active: true, peak: 0.25, ..Default::default() };
        shared.lock().apps = ["cs2.exe", "discord.exe", "secret.exe"].map(app).to_vec();
        shared.lock().config.hidden_apps.insert("secret.exe".into());
        (shared.clone(), Talk::new(shared))
    }

    fn news(t: &mut Talk) -> Vec<Value> {
        t.news().iter().map(|l| serde_json::from_str(l).unwrap()).collect()
    }

    /// Asks with the number 7 and gives the reason if it was not done.
    fn ask(t: &mut Talk, mut question: Value) -> Option<String> {
        question["n"] = json!(7);
        let answer: Value = serde_json::from_str(&t.hear(&question.to_string()).unwrap()).unwrap();
        assert_eq!((&answer["type"], &answer["n"]), (&json!("done"), &json!(7)));
        assert_eq!(answer["ok"], json!(answer["reason"].is_null()));
        answer["reason"].as_str().map(String::from)
    }

    #[test]
    fn a_change_from_either_side_reaches_the_other() {
        let (shared, mut t) = talk();
        let first = news(&mut t);
        assert_eq!(first.len(), 1, "no meters and no names unless asked");
        assert_eq!(first[0]["is"]["groups"][0], json!({ "volume": 1.0, "muted": false }));
        assert!(news(&mut t).is_empty());

        shared.lock().config.channels[1].volume = 0.85;
        assert!(t.news()[0].contains("0.85,"));

        assert_eq!(ask(&mut t, json!({ "type": "set", "channel": "media", "volume": 0.3 })), None);
        assert_eq!(ask(&mut t, json!({ "type": "set", "channel": "media", "muted": true })), None);
        assert_eq!(ask(&mut t, json!({ "type": "set", "channel": "master", "volume": 7 })), None);
        assert_eq!(ask(&mut t, json!({ "type": "set", "channel": "mic", "volume": 0.5 })), None);
        let s = shared.lock();
        assert_eq!((s.config.channels[2].volume, s.config.channels[2].muted), (0.3, true));
        assert_eq!((s.config.studio.master, s.config.studio.voice.volume), (1., 0.5));
        assert!(s.dirty);
    }

    #[test]
    fn the_microphone_is_windows_own_where_that_counts() {
        let (shared, mut t) = talk();
        {
            let mut s = shared.lock();
            s.config.studio.strips[crate::studio::MIC].source = "mic".into();
            s.hardware = Some(("mic".into(), 0.6, true, 0.25));
        }
        assert_eq!(news(&mut t)[0]["is"]["mic"], json!({ "volume": 0.6, "muted": true }));
        for v in [0.1, 0.2] {
            assert_eq!(ask(&mut t, json!({ "type": "set", "channel": "mic", "volume": v })), None);
        }
        assert_eq!(ask(&mut t, json!({ "type": "set", "channel": "mic", "muted": false })), None);
        let s = shared.lock();
        // the last level and the mute, and neither pushes the other out
        assert!(matches!(&s.mic_request[..], [(a, MicChange::Level(0.2)), (b, MicChange::Mute(false))] if a == "mic" && b == "mic"));
        assert_eq!(s.config.studio.voice.volume, Config::default().studio.voice.volume);
    }

    #[test]
    fn the_wheel_sets_the_chatmix_while_it_is_used() {
        let (shared, mut t) = talk();
        assert_eq!(ask(&mut t, json!({ "type": "balance", "position": 0.5 })), None);
        assert_eq!(shared.lock().config.manual_chatmix, 0.5);
        // (it snaps to the middle as in the window)
        assert_eq!(ask(&mut t, json!({ "type": "balance", "position": -0.03 })), None);
        assert_eq!(shared.lock().config.manual_chatmix, 0.);
        assert!(news(&mut t)[0]["is"]["headset"].is_null());
        {
            let mut s = shared.lock();
            s.config.use_wheel = true;
            s.headset = Some(Headset { name: "x".into(), game: 100, chat: 40, battery: Some(75), charging: true });
        }
        assert_eq!(ask(&mut t, json!({ "type": "balance", "position": 0.5 })).as_deref(), Some("wheel"));
        let now = news(&mut t).remove(0);
        assert_eq!((&now["is"]["wheel"], &now["is"]["headset"]), (&json!(true), &json!({ "level": 75, "charging": true })));
        assert!(now["is"]["balance"].as_f64().unwrap() < -0.5);
        // back to the middle works even then
        assert_eq!(ask(&mut t, json!({ "type": "balance", "position": 0 })), None);
        let now = news(&mut t).remove(0);
        assert_eq!((&now["is"]["wheel"], &now["is"]["balance"]), (&json!(true), &json!(0.0)));
    }

    #[test]
    fn apps_move_but_hidden_ones_stay_unseen() {
        let (shared, mut t) = talk();
        assert!(t.hear(r#"{"type":"watch","levels":true,"apps":true}"#).is_none());
        let all = news(&mut t);
        assert_eq!(all.iter().map(|l| l["type"].as_str().unwrap()).collect::<Vec<_>>(), ["mixer", "levels", "apps"]);
        assert_eq!(all[1]["is"], json!([0.5, 0.5, 0.0, 0.0, 0.0, 0.5]));
        let apps = all[2]["is"].as_array().unwrap();
        assert_eq!(apps.iter().map(|a| (a["key"].as_str().unwrap(), a["group"].as_str().unwrap())).collect::<Vec<_>>(), [
            ("cs2.exe", "Game"),
            ("discord.exe", "Chat")
        ]);
        assert!(!all.iter().any(|l| l.to_string().contains("secret")));

        assert_eq!(ask(&mut t, json!({ "type": "move", "app": "cs2.exe", "to": "aux" })), None);
        assert_eq!(shared.lock().config.category_of("cs2.exe"), Category::Aux);
        for app in ["secret.exe", "never.exe"] {
            assert_eq!(ask(&mut t, json!({ "type": "move", "app": app, "to": "aux" })).as_deref(), Some("gone"));
            assert!(!shared.lock().config.assign.contains_key(app));
            assert!(t.hear(&json!({ "type": "icon", "app": app }).to_string()).unwrap().contains(r#""bgra":null"#));
        }
        assert_eq!(ask(&mut t, json!({ "type": "move", "app": "cs2.exe", "to": "mic" })).as_deref(), Some("nonsense"));
        // nobody looks any more
        t.hear(r#"{"type":"watch","levels":false,"apps":false}"#);
        assert!(news(&mut t).iter().all(|l| l["type"] == "mixer"));
    }

    #[test]
    fn with_the_setting_off_it_learns_and_changes_nothing() {
        let (shared, mut t) = talk();
        t.hear(r#"{"type":"watch","levels":true,"apps":true}"#);
        assert_eq!(news(&mut t).len(), 3);
        shared.lock().config.rustydeck = false;
        assert_eq!(news(&mut t), [json!({ "type": "mixer", "is": null })]);
        let before = shared.lock().config.clone();
        for question in [
            json!({ "type": "set", "channel": "game", "volume": 0 }),
            json!({ "type": "set", "channel": "mic", "muted": true }),
            json!({ "type": "balance", "position": 1 }),
            json!({ "type": "move", "app": "cs2.exe", "to": "aux" }),
        ] {
            assert_eq!(ask(&mut t, question).as_deref(), Some("off"));
        }
        assert!(shared.lock().config == before);
        assert!(shared.lock().mic_request.is_empty());
        // and with it on again, everything is there at once
        shared.lock().config.rustydeck = true;
        assert_eq!(news(&mut t).len(), 3);
        // While it gives the apps their volume back, nothing may change that.
        shared.lock().stop();
        assert_eq!(ask(&mut t, json!({ "type": "set", "channel": "game", "volume": 0 })).as_deref(), Some("closing"));
    }

    #[test]
    fn nonsense_changes_nothing() {
        let (shared, mut t) = talk();
        for text in ["", "{}", "volume 3", r#"{"type":"set","n":1,"channel":"bass","volume":1}"#, r#"{"type":"quit","n":1}"#] {
            assert!(t.hear(text).is_none());
        }
        assert!(!shared.lock().dirty);
    }

    /// A line that gives what was put in it and keeps what it gets.
    struct Paper(Vec<Vec<u8>>, std::sync::mpsc::Sender<String>);
    impl Line for Paper {
        fn read(&mut self, _: Duration, to: &mut Vec<u8>) -> io::Result<()> {
            if self.0.is_empty() {
                return Err(io::ErrorKind::BrokenPipe.into());
            }
            to.extend(self.0.remove(0));
            Ok(())
        }
        fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
            self.1.send(String::from_utf8(bytes.to_vec()).unwrap()).map_err(|_| io::ErrorKind::BrokenPipe.into())
        }
    }

    #[test]
    fn lines_may_come_in_pieces_but_not_without_end() {
        let (shared, _) = talk();
        let (tx, rx) = std::sync::mpsc::channel();
        let pieces = ["{\"type\":\"set\",\"n\":1,\"chan", "nel\":\"aux\",\"volume\":0.5}\n{\"type\":\"balance\",", "\"n\":2,\"position\":1}\n"];
        assert!(serve(shared.clone(), Paper(pieces.map(|p| p.into()).to_vec(), tx)).is_err());
        let config = shared.lock().config.clone();
        assert_eq!((config.channels[3].volume, config.manual_chatmix), (0.5, 1.));
        let all: String = rx.iter().collect();
        assert!(all.starts_with(&format!("{}\n{{\"type\":\"mixer\"", Talk::hello())) && all.ends_with('\n'), "{all}");

        let (tx, _rx) = std::sync::mpsc::channel();
        let long = serve(shared, Paper(vec![vec![b'x'; 3000]; 9], tx)).unwrap_err();
        assert_eq!(long.kind(), io::ErrorKind::InvalidData);
    }
}
