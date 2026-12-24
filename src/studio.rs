//! Persistent mixer controls and route validation. An empty route leaves Windows alone.
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub const NAMES: [&str; 5] = ["Game", "Chat", "Media", "Aux", "Mic"];
pub const VIRTUAL_MIC: &str = "@rustymix-mic";
pub const MIC: usize = 4;
pub const DEFAULT: &str = "@default";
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
    /// Whether this strip changes the sound at all. If not its apps are left alone, with nothing captured and no delay. Bypass
    /// does not count, so comparing with and without the EQ does not switch the audio path.
    pub fn shapes(&self) -> bool {
        self.eq.preamp != 0. || self.eq.bands.iter().any(|b| b.db != 0.) || self.width != 0. || self.boost > 0. || self.smart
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
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Studio {
    pub previous_outputs: BTreeMap<String, [String; 3]>,
    pub master: f32,
    pub muted: bool,
    pub strips: [Strip; 5],
    pub voice: Voice,
    pub library: BTreeMap<String, Equalizer>,
    pub favorites: BTreeSet<String>,
}
impl Default for Studio {
    fn default() -> Self {
        Self {
            previous_outputs: Default::default(),
            master: 1.,
            muted: false,
            strips: Default::default(),
            voice: Voice::default(),
            library: Default::default(),
            favorites: Default::default(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub input: bool,
    pub default: bool,
    pub native: bool,
    pub listening: Option<bool>,
    /// The hardware (or driver) this endpoint belongs to: both ends of a virtual cable share it.
    pub adapter: String,
}
impl Device {
    pub fn is_cable(&self) -> bool {
        self.adapter.starts_with("VB-Audio") && !self.adapter.to_lowercase().contains("voicemeeter")
    }
}

/// The recording end of the virtual cable whose playback end is `feed`, which is what Discord and the others listen to.
pub fn cable_end<'a>(devices: &'a [Device], feed: &str) -> Option<&'a Device> {
    let feed = devices.iter().find(|d| !d.input && d.id == feed && d.is_cable())?;
    devices.iter().find(|d| d.input && d.adapter == feed.adapter)
}

/// An installed virtual cable: the end to play into. VB-CABLE has a second one, "CABLE In 16ch" or "16 Ch", which cannot be
/// opened while the first is in use.
pub fn cable(devices: &[Device]) -> Option<&Device> {
    devices.iter().find(|d| {
        let wide = d.name.to_lowercase().replace(' ', "").contains("16ch");
        !d.input && d.is_cable() && !wide && cable_end(devices, &d.id).is_some()
    })
}

// Require a unique pair. Do not guess when an adapter is partially installed or duplicated.
pub fn mic_pair(devices: &[Device]) -> Result<(&Device, &Device), &'static str> {
    let mut capture = devices.iter().filter(|d| d.native && d.input);
    let mut feed = devices.iter().filter(|d| d.native && !d.input);
    let (Some(input), Some(output)) = (capture.next(), feed.next()) else {
        return Err("RustyMix mic driver missing or disabled");
    };
    if capture.next().is_some() || feed.next().is_some() {
        return Err("Multiple RustyMix mic adapters");
    }
    if output.default {
        return Err("Change the Windows default output from Mic Feed");
    }
    Ok((input, output))
}

#[derive(Clone, Debug, PartialEq)]
pub struct Patch {
    pub from: String,
    pub to: String,
}

impl Studio {
    /// Everything Discord needs from here, in one step: the microphone in use now, cleaned up, into the virtual cable.
    pub fn send_mic_to_cable(&mut self, devices: &[Device]) {
        let Some(feed) = cable(devices) else { return };
        let mic = &mut self.strips[MIC];
        let physical = |d: &&Device| d.input && !d.native && !d.is_cable();
        if !devices.iter().filter(physical).any(|d| d.id == mic.source) {
            let found = devices.iter().filter(physical).max_by_key(|d| d.default);
            mic.source = found.map(|d| d.id.clone()).unwrap_or_default();
        }
        mic.output = feed.id.clone();
        self.voice.suppression = true;
        self.voice.muted = false;
    }

    pub fn patch(&self, i: usize, devices: &[Device], monitor: bool) -> Result<Option<Patch>, &'static str> {
        let strip = &self.strips[i];
        let mic = i == MIC;
        if strip.source.is_empty() {
            return Ok(None);
        }
        if mic && self.voice.muted {
            return Ok(None);
        }
        let target = if mic && monitor { DEFAULT } else { &strip.output };
        if target.is_empty() {
            return Err(if mic { "Choose a mic send or test with headphones" } else { "Choose a final output for EQ" });
        }
        let Some(from) = devices.iter().find(|d| !d.native && d.input == mic && d.id == strip.source) else {
            return Err("Source disconnected");
        };
        let to = if mic && target == VIRTUAL_MIC {
            let (capture, feed) = mic_pair(devices)?;
            if !self.voice.always_stream {
                match capture.listening {
                    Some(true) => {}
                    Some(false) => return Err("Waiting for a recording app"),
                    None => return Err("Cannot detect recording apps. Try Always stream."),
                }
            }
            feed
        } else if let Some(device) =
            devices.iter().find(|d| !d.native && !d.input && (d.id == target || (target == DEFAULT && d.default)))
        {
            device
        } else {
            return Err("Output disconnected");
        };
        // The physical microphone stays closed until something records from the cable.
        if mic
            && target != VIRTUAL_MIC
            && !self.voice.always_stream
            && cable_end(devices, &to.id).is_some_and(|d| d.listening == Some(false))
        {
            return Err("Waiting for a recording app");
        }
        let buses = &self.strips[..MIC];
        if buses.iter().any(|b| b.source == to.id) {
            return Err("Output is already an effects bus");
        }
        if !mic && buses.iter().enumerate().any(|(j, b)| j != i && b.source == from.id && (!strip.per_app || !b.per_app)) {
            return Err("Enable Per-app EQ on every strip sharing this bus");
        }
        if !mic && (from.default || self.strips.iter().any(|s| s.output == from.id)) {
            return Err("Use a dedicated non-default effects bus");
        }
        if mic && !monitor && buses.iter().any(|b| b.output == to.id) {
            return Err("Choose a separate cable for the mic");
        }
        if mic && !monitor && to.default {
            return Err("The cable is your Windows default output. Set that back to your headset");
        }
        Ok(Some(Patch { from: from.id.clone(), to: to.id.clone() }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn loop_prevention_and_capture_opt_in() {
        let mut s = Studio::default();
        let d = ["speakers", "cable", "mic"].map(|n| Device {
            id: n.into(),
            name: n.into(),
            input: n == "mic",
            default: n == "speakers",
            ..Default::default()
        });
        assert_eq!(s.patch(MIC, &d, true), Ok(None));
        s.strips[0].source = "cable".into();
        s.strips[0].output = DEFAULT.into();
        assert_eq!(s.patch(0, &d, false).unwrap().unwrap().to, "speakers");
        s.strips[1].source = "cable".into();
        assert!(s.patch(0, &d, false).is_err());
        s.strips[1].source.clear();
        s.strips[0].output = "cable".into();
        assert!(s.patch(0, &d, false).is_err());
        s.strips[MIC].source = "mic".into();
        assert!(s.patch(MIC, &d, false).is_err());
        assert!(s.patch(MIC, &d, true).unwrap().is_some());
        s.voice.muted = true;
        assert_eq!(s.patch(MIC, &d, true), Ok(None));
    }

    #[test]
    fn one_step_mic_setup_pairs_the_cable_and_sleeps_until_heard() {
        let cable_name = "VB-Audio Virtual Cable";
        let dev = |id: &str, name: &str, adapter: &str, input, default| Device {
            id: id.into(),
            name: name.into(),
            adapter: adapter.into(),
            input,
            default,
            ..Default::default()
        };
        let mut d = vec![
            dev("headset", "Headphones", "Arctis 7+", false, true),
            dev("wide", "CABLE In 16ch (VB-Audio Virtual Cable)", cable_name, false, false),
            dev("wide2", "CABLE In 16 Ch (VB-Audio Virtual Cable)", cable_name, false, false),
            dev("feed", "CABLE Input (VB-Audio Virtual Cable)", cable_name, false, false),
            dev("meeter", "Input", "VB-Audio VoiceMeeter VAIO", false, false),
            // Installing the cable can leave its recording end as the Windows default.
            dev("cable", "CABLE Output", cable_name, true, true),
            dev("mic", "Microphone", "Arctis 7+", true, false),
        ];
        let mut s = Studio::default();
        s.send_mic_to_cable(&d[..1]);
        assert_eq!(s, Studio::default());
        s.send_mic_to_cable(&d);
        assert_eq!((s.strips[MIC].source.as_str(), s.strips[MIC].output.as_str()), ("mic", "feed"));
        assert!(s.voice.suppression);
        // Unknown listeners never block the microphone.
        assert!(s.patch(MIC, &d, false).unwrap().is_some());
        let cable = d.iter().position(|d| d.id == "cable").unwrap();
        d[cable].listening = Some(false);
        assert_eq!(s.patch(MIC, &d, false), Err("Waiting for a recording app"));
        assert_eq!(s.patch(MIC, &d, true).unwrap().unwrap().to, "headset");
        d[cable].listening = Some(true);
        assert_eq!(s.patch(MIC, &d, false).unwrap().unwrap().to, "feed");
        assert_eq!(cable_end(&d, "headset"), None);
    }

    #[test]
    fn only_strips_that_change_the_sound_capture_it() {
        let mut s = Strip { bypass: true, ..Default::default() };
        assert!(!s.shapes());
        s.eq.bands[3].hz = 700.;
        assert!(!s.shapes());
        s.eq.bands[3].db = -2.;
        assert!(s.shapes());
        assert!(Strip { smart: true, ..Default::default() }.shapes());
    }

    #[test]
    fn only_process_loopback_can_share_a_bus() {
        let mut s = Studio::default();
        let d = ["headset", "bus", "mic"].map(|name| Device {
            id: name.into(),
            input: name == "mic",
            default: name == "headset",
            ..Default::default()
        });
        for strip in &mut s.strips[..MIC] {
            strip.source = "bus".into();
            strip.output = DEFAULT.into();
            strip.per_app = true;
        }
        for i in 0..MIC {
            let p = s.patch(i, &d, false).unwrap().unwrap();
            assert_eq!((p.from.as_str(), p.to.as_str()), ("bus", "headset"));
        }
        s.strips[0].per_app = false;
        assert!(s.patch(0, &d, false).is_err());
        assert!(s.patch(1, &d, false).is_err());
        s.strips[0].per_app = true;
        s.strips[MIC].source = "mic".into();
        s.strips[MIC].output = "bus".into();
        assert!(s.patch(MIC, &d, false).is_err());
        assert!(s.patch(1, &d, false).is_err());
        assert!(!serde_json::from_str::<Strip>(r#"{"source":"old"}"#).unwrap().per_app);
    }

    #[test]
    fn virtual_mic_requires_a_listener_and_never_falls_back_to_speakers() {
        let mut studio = Studio::default();
        let mut d = ["mic", "headphones", "capture", "feed"].map(|id| Device {
            id: id.into(),
            input: matches!(id, "mic" | "capture"),
            native: matches!(id, "capture" | "feed"),
            default: id == "headphones",
            ..Default::default()
        });
        studio.strips[MIC].source = "mic".into();
        studio.strips[MIC].output = VIRTUAL_MIC.into();
        assert!(studio.patch(MIC, &d[..3], false).is_err());
        assert!(studio.patch(MIC, &d, false).is_err());
        d[2].listening = Some(false);
        assert_eq!(studio.patch(MIC, &d, false), Err("Waiting for a recording app"));
        assert_eq!(studio.patch(MIC, &d, true).unwrap().unwrap().to, "headphones");
        studio.voice.always_stream = true;
        assert_eq!(studio.patch(MIC, &d, false).unwrap().unwrap().to, "feed");
        studio.voice.always_stream = false;
        d[2].listening = Some(true);
        assert_eq!(studio.patch(MIC, &d, false).unwrap().unwrap().to, "feed");
        studio.voice.muted = true;
        assert_eq!(studio.patch(MIC, &d, false), Ok(None));
        studio.voice.muted = false;
        d[3].default = true;
        assert!(studio.patch(MIC, &d, false).is_err());
        d[3].default = false;
        studio.strips[MIC].source = "capture".into();
        assert!(studio.patch(MIC, &d, false).is_err());
        studio.strips[0].source = "feed".into();
        studio.strips[0].output = DEFAULT.into();
        assert!(studio.patch(0, &d, false).is_err());
        let mut duplicate = d.to_vec();
        duplicate.push(d[2].clone());
        assert!(mic_pair(&duplicate).is_err());
    }
}
