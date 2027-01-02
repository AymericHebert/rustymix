//! Keeps one app at the volume the mixer gives it, and tells who else changed it: the user in Windows' volume mixer, or an app that
//! sets its own volume over and over. Pure, so it is tested on any machine.

use std::time::{Duration, Instant};

use crate::model::{Balance, Config};

/// Windows gives volumes back almost exactly. What is further off was set by someone else.
pub const SAME: f32 = 0.01;
/// An app that puts back the same volume this often, with no longer than `SOON` in between, is left alone.
const TRIES: u32 = 3;
const SOON: Duration = Duration::from_secs(10);
/// For how long at first. Each time it turns out to go on, it is twice as long.
const PAUSE: Duration = Duration::from_secs(30);
const LONGEST: Duration = Duration::from_secs(3600);

#[derive(Default)]
pub struct Hold {
    /// What the mixer last set; `None` until it has set anything.
    set: Option<f32>,
    /// What the app is to have, as of the last turn.
    target: Option<f32>,
    /// The volume the app puts back, how often it has, and when it last did.
    fight: Option<(f32, u32, Instant)>,
    /// Until when it is left alone, for how long that is, and whether it has been tried again since.
    left: Option<(Instant, Duration, bool)>,
}

impl Hold {
    /// The app's volume is `current`. Gives the volume to set now, if any, and whether `config` has learnt the app's own volume.
    pub fn turn(&mut self, app: &str, current: f32, config: &mut Config, balance: Balance, now: Instant) -> (Option<f32>, bool) {
        let foreign = self.set.is_some_and(|set| (current - set).abs() > SAME);
        let learnt = match self.set {
            // first sight of an app never seen before: the volume Windows has for it is the user's own, keep it as the app's
            None if !config.app_volume.contains_key(app) => {
                config.app_volume.insert(app.to_string(), if current > 0.02 { current.clamp(0.0, 1.0) } else { 1.0 });
                true
            }
            // someone else moved it since (Windows' volume mixer, the app): that becomes the app's own volume
            _ => foreign && config.adopt_outside_change(app, current, balance),
        };
        let target = config.session_level(app, balance);
        if self.target.is_none_or(|t| (t - target).abs() > 0.001) {
            // (a slider has moved, and whoever moved it wants to hear that)
            (self.target, self.fight, self.left) = (Some(target), None, None);
        }
        if self.set.is_some_and(|set| (set - target).abs() <= 0.001) && (current - target).abs() <= SAME && (target > 0. || current <= 0.) {
            return (None, learnt);
        }
        // What is to be silent has to be, however often the app disagrees.
        if target > 0. && self.gives_in(foreign, current, now) {
            return (None, learnt);
        }
        (Some(target), learnt)
    }

    /// Windows has taken the volume.
    pub fn done(&mut self, volume: f32) {
        self.set = Some(volume);
    }

    /// Whether the app is left at the volume it insists on. Setting it again and again would be heard as a flutter.
    pub fn left_alone(&self, now: Instant) -> bool {
        self.left.is_some_and(|(until, ..)| now < until)
    }

    fn gives_in(&mut self, foreign: bool, current: f32, now: Instant) -> bool {
        if let Some((until, _, tried)) = &mut self.left {
            if now < *until {
                return true;
            }
            if !*tried {
                // One more try, in case it has stopped. Putting its volume back soon after this counts as going on.
                *tried = true;
                if let Some((_, _, last)) = &mut self.fight {
                    *last = now;
                }
                return false;
            }
        }
        if !foreign {
            return false;
        }
        // (someone who drags a slider in Windows gives another volume each time)
        let times = match self.fight {
            Some((volume, times, last)) if (volume - current).abs() <= SAME && now.duration_since(last) <= SOON => times + 1,
            _ => 1,
        };
        self.fight = Some((current, times, now));
        if times <= TRIES {
            self.left = None;
            return false;
        }
        let pause = self.left.map_or(PAUSE, |(_, last, _)| (last * 2).min(LONGEST));
        self.left = Some((now + pause, pause, false));
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Category;

    const APP: &str = "game.exe";
    const TICK: Duration = Duration::from_millis(50);

    struct Room {
        config: Config,
        hold: Hold,
        volume: f32,
        now: Instant,
        written: usize,
    }
    impl Room {
        fn new(own: f32, group: f32) -> Self {
            let mut config = Config::default();
            config.app_volume.insert(APP.into(), own);
            config.channel_mut(Category::Game).volume = group;
            Self { config, hold: Hold::default(), volume: own, now: Instant::now(), written: 0 }
        }
        fn group(&mut self, volume: f32) {
            self.config.channel_mut(Category::Game).volume = volume;
        }
        fn tick(&mut self) {
            self.now += TICK;
            if let (Some(v), _) = self.hold.turn(APP, self.volume, &mut self.config, Balance::NEUTRAL, self.now) {
                self.volume = v;
                self.written += 1;
                self.hold.done(v);
            }
        }
        fn own(&self) -> f32 {
            self.config.app_volume(APP)
        }
    }

    #[test]
    fn an_app_that_puts_its_volume_back_once_gets_no_louder() {
        let mut r = Room::new(0.3, 1.);
        for group in [1., 0.5, 0.25, 1., 0.5] {
            r.group(group);
            r.tick();
            r.volume = 0.3;
            r.tick();
            assert!((r.own() - 0.3).abs() < 1e-3 && (r.volume - 0.3 * group).abs() < 1e-3, "{group}: {} {}", r.own(), r.volume);
        }
    }

    #[test]
    fn an_app_that_insists_is_left_alone() {
        let mut r = Room::new(1., 0.5);
        for _ in 0..200 {
            r.tick();
            r.volume = 1.;
        }
        assert!(r.written <= 5, "{} times", r.written);
        assert!(r.hold.left_alone(r.now) && r.own() == 1.);
        // For an hour it is hardly ever tried.
        for _ in 0..20 * 3600 {
            r.tick();
            r.volume = 1.;
        }
        assert!(r.written < 15, "{} times", r.written);
    }

    #[test]
    fn one_that_stops_insisting_follows_the_slider_again() {
        let mut r = Room::new(1., 0.5);
        for _ in 0..100 {
            r.tick();
            r.volume = 1.;
        }
        assert!(r.hold.left_alone(r.now));
        for _ in 0..20 * 31 {
            r.tick();
        }
        assert_eq!(r.volume, 0.5);
        for _ in 0..20 * 120 {
            r.tick();
        }
        assert!(r.volume == 0.5 && !r.hold.left_alone(r.now));
        // Moving the slider counts at once, also while it is left alone.
        for _ in 0..100 {
            r.volume = 1.;
            r.tick();
        }
        r.group(0.25);
        r.tick();
        assert_eq!(r.volume, 0.25);
    }

    #[test]
    fn what_is_muted_stays_silent() {
        let mut r = Room::new(1., 0.5);
        r.config.hidden_apps.insert(APP.into());
        for _ in 0..100 {
            r.tick();
            assert_eq!(r.volume, 0.);
            r.volume = 1.;
        }
        assert!(!r.hold.left_alone(r.now));
    }

    #[test]
    fn a_drag_in_windows_mixer_is_no_fight() {
        let mut r = Room::new(1., 0.5);
        r.tick();
        for step in 1..=20 {
            r.volume = 0.5 - step as f32 * 0.02;
            r.tick();
        }
        assert!((r.volume - 0.1).abs() < 1e-3 && (r.own() - 0.2).abs() < 1e-3);
        for step in 1..=40 {
            r.volume = 0.1 + step as f32 * 0.02;
            r.tick();
            assert!(!r.hold.left_alone(r.now));
        }
        // Above what the group leaves it cannot go.
        assert!((r.volume - 0.5 * r.own()).abs() < 1e-3 && r.own() > 0.9);
    }

    #[test]
    fn a_new_app_keeps_the_volume_it_came_with() {
        let mut r = Room::new(0.6, 0.5);
        r.config.app_volume.clear();
        r.tick();
        assert_eq!((r.own(), r.volume), (0.6, 0.3));
    }
}
