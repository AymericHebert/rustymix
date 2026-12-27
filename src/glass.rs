//! HyperGlass behind the window: rustyfiles' glass engine (`rf-glass`), which is part of this program. The window is plain while the
//! engine starts, turns see-through once it draws, and stays plain where it cannot.
//!
//! After HyperTask (gelenmedya/hypertask, MIT, `src/glass.rs`). Away from Windows it only ever fails.

/// What one look at the engine found.
#[derive(Debug, PartialEq, Eq)]
pub enum Poll {
    /// Taken off, or put on anew since: stop looking.
    Stop,
    Starting,
    /// `news` the first time it is seen running, when the window can turn see-through, and when what is behind it has become
    /// brighter or darker.
    Running { news: bool },
    /// The engine gave up and the glass is off. The reason is in `failure`.
    Failed,
}

#[derive(Default)]
pub struct Glass {
    hwnd: isize,
    generation: u32,
    shown: bool,
    dark: Option<bool>,
    /// How bright the picture behind the window is, 0 to 1.
    behind: Option<f32>,
    failure: Option<String>,
}

impl Glass {
    /// Drawn: the window is see-through.
    pub fn shown(&self) -> bool {
        self.shown
    }

    /// How bright the picture behind the window is, 0 to 1, while the glass is drawn.
    pub fn behind(&self) -> Option<f32> {
        self.shown.then(|| self.behind.unwrap_or(0.5))
    }

    /// Why this PC has no glass, until it is tried again.
    pub fn failure(&self) -> Option<&str> {
        self.failure.as_deref()
    }

    pub fn generation(&self) -> u32 {
        self.generation
    }

    /// The look set in rustyfiles: frost, tint, refraction, saturation (and the wash, which is `look`'s part), 0 to 100 each.
    pub fn set_look([frost, tint, refraction, saturation, _]: [u8; 5]) {
        #[cfg(windows)]
        rf_glass::set_look(rf_glass::LookParams {
            frost: frost.into(),
            tint: tint.into(),
            refraction: refraction.into(),
            saturation: saturation.into(),
        });
        #[cfg(not(windows))]
        let _ = (frost, tint, refraction, saturation);
    }

    /// Puts glass behind the window. `false` if it cannot even start.
    pub fn start(&mut self, hwnd: isize, dark: bool) -> bool {
        self.stop();
        self.failure = None;
        #[cfg(windows)]
        {
            if !rf_glass::attach(hwnd, dark) {
                self.failure = Some(match rf_glass::state(hwnd) {
                    rf_glass::GlassState::Failed(why) => why,
                    _ => "the engine did not start".into(),
                });
                rf_glass::detach(hwnd);
                return false;
            }
            self.hwnd = hwnd;
            self.dark = Some(dark);
            true
        }
        #[cfg(not(windows))]
        {
            let _ = (hwnd, dark);
            self.failure = Some("only on Windows".into());
            false
        }
    }

    /// One look at the engine.
    pub fn poll(&mut self, generation: u32) -> Poll {
        if generation != self.generation || self.hwnd == 0 {
            return Poll::Stop;
        }
        #[cfg(windows)]
        match rf_glass::state(self.hwnd) {
            rf_glass::GlassState::Failed(why) => {
                self.stop();
                self.failure = Some(why);
                Poll::Failed
            }
            rf_glass::GlassState::Off => Poll::Stop,
            rf_glass::GlassState::Starting => Poll::Starting,
            rf_glass::GlassState::Running => {
                let first = !std::mem::replace(&mut self.shown, true);
                let now = rf_glass::backdrop_luma(self.hwnd);
                // (small changes, as in a film, are not worth other colours)
                let other = now.is_some_and(|now| self.behind.is_none_or(|before| (now - before).abs() > 0.04));
                if other {
                    self.behind = now;
                }
                Poll::Running { news: first || other }
            }
        }
        #[cfg(not(windows))]
        Poll::Stop
    }

    pub fn set_dark(&mut self, dark: bool) {
        if self.hwnd == 0 || self.dark == Some(dark) {
            return;
        }
        self.dark = Some(dark);
        #[cfg(windows)]
        rf_glass::set_dark(self.hwnd, dark);
    }

    /// The window came up again: what is behind it may have changed since.
    pub fn refresh(&self) {
        #[cfg(windows)]
        if self.hwnd != 0 {
            rf_glass::shown(self.hwnd);
        }
    }

    pub fn stop(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        #[cfg(windows)]
        if self.hwnd != 0 {
            rf_glass::detach(self.hwnd);
        }
        self.hwnd = 0;
        self.dark = None;
        self.behind = None;
        self.shown = false;
    }
}

impl Drop for Glass {
    fn drop(&mut self) {
        self.stop();
    }
}
