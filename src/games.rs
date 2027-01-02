//! A game's own profile: it takes the place of the output's EQ while the game is in front, and the EQ there was comes back after.
//! Pure: what Windows has in front comes from `programs`.

use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::model::{AppKey, Config, display_name};
use crate::studio::{Equalizer, Strip};

/// What is known of a program, so that it has its name and picture also while it is not open.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Program {
    /// As the program calls itself. Empty where it does not.
    pub name: String,
    pub path: String,
}

/// A game's profile is in the place of the output's own EQ.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Playing {
    pub game: AppKey,
    /// The output it is on, and the EQ that belongs there.
    pub output: String,
    pub own: Equalizer,
    pub bypass: bool,
}

impl Config {
    /// An app's name as people know it.
    pub fn name_of(&self, app: &str) -> String {
        self.programs.get(app).map(|p| &p.name).filter(|n| !n.is_empty()).cloned().unwrap_or_else(|| display_name(app))
    }

    /// Puts the profile of `game` in place of the output's EQ, or with `None` the output's own EQ back.
    pub fn play(&mut self, game: Option<&str>) {
        if let Some(was) = self.playing.take() {
            let place = if self.studio.headset.output == was.output {
                Some(&mut self.studio.headset)
            } else {
                self.studio.other_outputs.get_mut(&was.output)
            };
            if let Some(strip) = place {
                (strip.eq, strip.bypass) = (was.own, was.bypass);
            }
        }
        let Some((game, eq)) = game.and_then(|g| Some((g, self.games.get(g)?.clone()))) else { return };
        let Strip { output, eq: now, bypass, .. } = &mut self.studio.headset;
        let own = std::mem::replace(now, eq);
        self.playing = Some(Playing { game: game.into(), output: output.clone(), own, bypass: std::mem::take(bypass) });
    }

    /// Gives a game its profile, or with `None` takes the game off the list. What plays now follows.
    pub fn set_game(&mut self, game: &str, eq: Option<Equalizer>) {
        let plays = self.playing.as_ref().is_some_and(|p| p.game == game);
        match eq {
            Some(eq) => _ = self.games.insert(game.into(), eq),
            None => _ = self.games.remove(game),
        }
        if plays {
            self.play(Some(game));
        }
    }

    /// Shows another output (see [`crate::studio::Studio::choose_output`]). A game's profile moves along and leaves nothing behind.
    pub fn choose_output(&mut self, id: &str) {
        let game = self.playing.as_ref().map(|p| p.game.clone());
        self.play(None);
        self.studio.choose_output(id);
        self.play(game.as_deref());
    }

    /// The EQ was changed by hand since the game's profile took its place.
    pub fn game_changed(&self) -> bool {
        self.playing.as_ref().is_some_and(|p| self.games.get(&p.game).is_some_and(|eq| *eq != self.studio.headset.eq))
    }
}

/// How long a game has to be in front before its profile plays: one that only flashes by changes nothing.
const SOON: Duration = Duration::from_millis(900);
/// How long something else may be in front before the own EQ comes back: a quick look at a chat changes nothing.
const LATER: Duration = Duration::from_secs(10);

/// Decides which game is being played.
#[derive(Default)]
pub struct Switch {
    near: Option<(AppKey, Instant)>,
    on: Option<AppKey>,
    away: Option<Instant>,
}

impl Switch {
    /// `front` is the program in front: `None` for RustyMix's own window, which is opened over a game to change its sound.
    pub fn look(&mut self, now: Instant, front: Option<&str>, game: impl Fn(&str) -> bool, open: impl Fn(&str) -> bool) -> Option<&AppKey> {
        if self.on.as_deref().is_some_and(|on| !game(on) || (front != Some(on) && !open(on))) {
            (self.on, self.away) = (None, None);
        }
        match front {
            Some(f) if self.on.as_deref() == Some(f) => (self.near, self.away) = (None, None),
            Some(f) if game(f) => match &self.near {
                Some((near, since)) if near == f => {
                    if now.duration_since(*since) >= SOON {
                        (self.on, self.near, self.away) = (Some(f.into()), None, None);
                    }
                }
                _ => self.near = Some((f.into(), now)),
            },
            Some(_) => {
                self.near = None;
                if self.on.is_some() && now.duration_since(*self.away.get_or_insert(now)) >= LATER {
                    (self.on, self.away) = (None, None);
                }
            }
            None => self.near = None,
        }
        self.on.as_ref()
    }
}

/// What a program calls itself: its description, else its product, where that says something.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn says(description: &str, product: &str, exe: &str) -> Option<String> {
    const EMPTY: [&str; 17] = [
        "bootstrappackagedgame", "unrealengine", "unreal engine", "ue4game", "unrealgame", "unity", "unity player", "unityplayer",
        "application", "game", "electron", "launcher", "client", "win64", "java platform se binary", "openjdk platform binary",
        "microsoft edge webview2",
    ];
    let stem = exe.strip_suffix(".exe").unwrap_or(exe);
    [description, product].into_iter().find_map(|text| {
        let text = ["™", "®", "(TM)", "(R)"].iter().fold(text.to_string(), |t, mark| t.replace(mark, ""));
        let text = crate::paste::name(&text);
        let low = text.to_lowercase();
        // ("cs2" says no more than the file does)
        let dull = EMPTY.contains(&low.as_str()) || low.starts_with("todo:") || low.ends_with(".exe") || text == stem;
        (!dull && text.chars().any(char::is_alphabetic)).then_some(text)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::studio::Band;

    fn eq(name: &str, db: f32) -> Equalizer {
        let mut eq = Equalizer { name: name.into(), ..Default::default() };
        eq.bands[0] = Band { db, ..eq.bands[0] };
        eq
    }
    fn config() -> Config {
        let mut c = Config::default();
        (c.studio.headset.output, c.studio.headset.eq) = ("a".into(), eq("Mine", 1.));
        c.games.insert("cs2.exe".into(), eq("FPS", 5.));
        c
    }

    #[test]
    fn the_own_eq_comes_back_after_a_game() {
        let mut c = config();
        let before = c.clone();
        c.play(Some("notepad.exe"));
        c.play(None);
        assert_eq!(c, before);
        c.studio.headset.bypass = true;
        c.play(Some("cs2.exe"));
        assert_eq!((c.studio.headset.eq.name.as_str(), c.studio.headset.bypass), ("FPS", false));
        // twice is no more than once, and what was changed by hand does not stay
        c.studio.headset.eq.preamp = -9.;
        assert!(c.game_changed());
        c.play(Some("cs2.exe"));
        assert!(!c.game_changed());
        c.play(None);
        assert_eq!((c.studio.headset.eq.clone(), c.studio.headset.bypass, c.playing.clone()), (eq("Mine", 1.), true, None));
    }

    #[test]
    fn it_comes_back_after_a_crash_too() {
        let mut c = config();
        c.play(Some("cs2.exe"));
        let c: Config = serde_json::from_str(&serde_json::to_string(&c).unwrap()).unwrap();
        let c = c.updated();
        assert_eq!((c.studio.headset.eq, c.playing), (eq("Mine", 1.), None));
    }

    #[test]
    fn another_output_keeps_its_own_eq_during_a_game() {
        let mut c = config();
        c.choose_output("b");
        c.studio.headset.eq = eq("Speakers", -3.);
        c.play(Some("cs2.exe"));
        c.choose_output("a");
        assert_eq!(c.studio.headset.eq.name, "FPS");
        assert_eq!(c.studio.other_outputs["b"].eq.name, "Speakers");
        c.choose_output("c");
        assert_eq!(c.studio.other_outputs["a"].eq.name, "Mine");
        c.play(None);
        assert_eq!(c.studio.headset.eq.name, "Mine");
        assert_eq!(c.studio.headset.output, "c");
    }

    #[test]
    fn a_change_to_the_list_is_heard_at_once() {
        let mut c = config();
        c.play(Some("cs2.exe"));
        c.set_game("cs2.exe", Some(eq("Loud", 9.)));
        assert_eq!((c.studio.headset.eq.name.as_str(), c.playing.as_ref().unwrap().own.name.as_str()), ("Loud", "Mine"));
        c.set_game("other.exe", Some(eq("Other", 2.)));
        assert_eq!(c.studio.headset.eq.name, "Loud");
        c.set_game("cs2.exe", None);
        assert_eq!((c.studio.headset.eq.name.as_str(), c.playing), ("Mine", None));
    }

    #[test]
    fn a_game_counts_from_a_second_in_front_until_something_else_is() {
        let (mut s, start) = (Switch::default(), Instant::now());
        let game = |k: &str| k.starts_with("game");
        let mut at = |secs: u64, front: Option<&str>, open: bool| s.look(start + Duration::from_secs(secs), front, game, |_| open).cloned();
        assert_eq!(at(0, Some("game1"), true), None);
        assert_eq!(at(1, Some("game1"), true).as_deref(), Some("game1"));
        // RustyMix over it, for as long as one likes
        assert_eq!(at(60, None, true).as_deref(), Some("game1"));
        // a look at a chat
        assert_eq!(at(61, Some("discord"), true).as_deref(), Some("game1"));
        assert_eq!(at(65, Some("discord"), true).as_deref(), Some("game1"));
        assert_eq!(at(66, Some("game1"), true).as_deref(), Some("game1"));
        assert_eq!(at(70, Some("discord"), true).as_deref(), Some("game1"));
        assert_eq!(at(80, Some("discord"), true), None);
        // another game
        assert_eq!(at(81, Some("game2"), true), None);
        assert_eq!(at(82, Some("game2"), true).as_deref(), Some("game2"));
        assert_eq!(at(83, Some("game1"), true).as_deref(), Some("game2"));
        assert_eq!(at(84, Some("game1"), true).as_deref(), Some("game1"));
        // closed
        assert_eq!(at(85, Some("explorer"), false), None);
        // one that flashes by
        assert_eq!(at(86, Some("game1"), true), None);
        assert_eq!(at(87, Some("discord"), true), None);
        assert_eq!(at(88, Some("game1"), true), None);
    }

    #[test]
    fn programs_are_called_what_they_call_themselves() {
        assert_eq!(says("Counter-Strike® 2", "", "cs2.exe").as_deref(), Some("Counter-Strike 2"));
        assert_eq!(says("", "Baldur's Gate 3", "bg3.exe").as_deref(), Some("Baldur's Gate 3"));
        assert_eq!(says("BootstrapPackagedGame", "Satisfactory", "factorygame.exe").as_deref(), Some("Satisfactory"));
        for dull in ["cs2", "", "Setup.exe", "UnrealEngine", "TODO: <File description>", "1.0"] {
            assert_eq!(says(dull, "", "cs2.exe"), None, "{dull}");
        }
        let mut c = Config::default();
        assert_eq!(c.name_of("cs2.exe"), "Cs2");
        c.programs.insert("cs2.exe".into(), Program { name: "Counter-Strike 2".into(), ..Default::default() });
        assert_eq!(c.name_of("cs2.exe"), "Counter-Strike 2");
    }
}
