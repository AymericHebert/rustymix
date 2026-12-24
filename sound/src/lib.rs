//! What RustyMix can do to sound: the settings, the processing, and where the engine inside Windows lives. The app and the
//! engine share this crate, so they cannot disagree about any of it.
pub mod dsp;
pub mod place;
pub mod stream;

use serde::{Deserialize, Serialize};

pub const HZ: [f32; 10] = [32., 64., 125., 250., 500., 1000., 2000., 4000., 8000., 16000.];

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Filter {
    #[default]
    Peak,
    LowShelf,
    HighShelf,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Band {
    pub kind: Filter,
    pub hz: f32,
    pub db: f32,
    pub q: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Equalizer {
    pub name: String,
    pub bands: [Band; 10],
    pub preamp: f32,
}
impl Default for Equalizer {
    fn default() -> Self {
        Self { name: "Flat".into(), bands: HZ.map(|hz| Band { kind: Filter::Peak, hz, db: 0., q: 1. }), preamp: 0. }
    }
}

#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Strip {
    // Final playback endpoint. For Mic this is the playback side of a virtual cable.
    pub output: String,
    // Dedicated silent playback endpoint for group loopback, or physical input for Mic.
    pub source: String,
    /// With a bus: share it with other strips, each app captured on its own.
    pub per_app: bool,
    pub eq: Equalizer,
    pub bypass: bool,
    pub width: f32,
    pub boost: f32,
    pub smart: bool,
}

impl Strip {
    /// Whether this strip changes the sound at all.
    pub fn shapes(&self) -> bool {
        let eq = self.eq.preamp != 0. || self.eq.bands.iter().any(|b| b.db != 0.);
        eq && !self.bypass || self.width != 0. || self.boost > 0. || self.smart
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Voice {
    pub suppression: bool,
    pub strength: f32,
    pub gate: bool,
    pub threshold: f32,
    pub compress: bool,
    pub ratio: f32,
    pub volume: f32,
    pub muted: bool,
    pub monitor: f32,
    pub always_stream: bool,
}
impl Default for Voice {
    fn default() -> Self {
        Self {
            suppression: false,
            strength: 0.8,
            gate: false,
            threshold: -48.,
            compress: false,
            ratio: 3.,
            volume: 1.,
            muted: false,
            monitor: 0.25,
            always_stream: false,
        }
    }
}

/// Everything the engine does on one device. `voice` is there for a microphone only.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub strip: Strip,
    pub voice: Option<Voice>,
}

impl Settings {
    pub fn suppresses(&self) -> bool {
        self.voice.as_ref().is_some_and(|v| v.suppression)
    }
    /// Whether any sound comes out other than it went in.
    pub fn changes(&self) -> bool {
        let voice = |v: &Voice| v.suppression || v.gate || v.compress || v.muted || v.volume != 1.;
        self.strip.shapes() || self.voice.as_ref().is_some_and(voice)
    }
}
