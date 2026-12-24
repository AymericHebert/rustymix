//! Persistent mixer controls and route validation. An empty route leaves Windows alone.
pub use rustymix_sound::{Band, Equalizer, Filter, Strip, Voice};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub const NAMES: [&str; 6] = ["Game", "Chat", "Media", "Aux", "Mic", "Headset"];
pub const VIRTUAL_MIC: &str = "@rustymix-mic";
pub const MIC: usize = 4;
/// [`Studio::headset`], where a strip is asked for by number.
pub const HEADSET: usize = 5;
pub const DEFAULT: &str = "@default";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Studio {
    pub previous_outputs: BTreeMap<String, [String; 3]>,
    pub master: f32,
    pub muted: bool,
    pub strips: [Strip; 5],
    pub voice: Voice,
    /// Everything that plays on `output`, processed inside Windows.
    pub headset: Strip,
    /// Whether the headset's and the microphone's processing goes on when RustyMix is closed.
    pub keep_engine: bool,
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
            headset: Strip::default(),
            keep_engine: true,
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
    pub fn strip(&self, i: usize) -> &Strip {
        self.strips.get(i).unwrap_or(&self.headset)
    }
    pub fn strip_mut(&mut self, i: usize) -> &mut Strip {
        self.strips.get_mut(i).unwrap_or(&mut self.headset)
    }

    /// Settings of a version whose groups had an EQ of their own without a bus. Now the headset has one for all.
    pub fn updated(mut self) -> Self {
        if !self.headset.shapes()
            && let Some(group) = self.strips[..MIC].iter_mut().find(|s| s.source.is_empty() && s.shapes())
        {
            let output = std::mem::take(&mut self.headset.output);
            let group_output = std::mem::take(&mut group.output);
            self.headset = Strip { output, ..std::mem::take(group) };
            group.output = group_output;
        }
        self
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
    fn the_microphone_sleeps_until_something_records_from_its_cable() {
        let dev = |id: &str, adapter: &str, input| Device {
            id: id.into(),
            adapter: adapter.into(),
            input,
            default: id == "headset",
            ..Default::default()
        };
        let cable = "VB-Audio Virtual Cable";
        let mut d = [dev("headset", "Arctis 7+", false), dev("feed", cable, false), dev("mic", "Arctis 7+", true), dev("out", cable, true)];
        let mut s = Studio::default();
        (s.strips[MIC].source, s.strips[MIC].output) = ("mic".into(), "feed".into());
        // Unknown listeners never block the microphone.
        assert!(s.patch(MIC, &d, false).unwrap().is_some());
        d[3].listening = Some(false);
        assert_eq!(s.patch(MIC, &d, false), Err("Waiting for a recording app"));
        assert_eq!(s.patch(MIC, &d, true).unwrap().unwrap().to, "headset");
        d[3].listening = Some(true);
        assert_eq!(s.patch(MIC, &d, false).unwrap().unwrap().to, "feed");
        assert_eq!(cable_end(&d, "headset"), None);
    }

    #[test]
    fn the_headset_takes_over_the_eq_of_a_group() {
        let old = r#"{"strips":[{},{},{"eq":{"name":"Warm","bands":[],"preamp":-3.0}},{},{}],"voice":{}}"#;
        let old = old.replace("[]", &serde_json::to_string(&Equalizer::default().bands).unwrap());
        let s = serde_json::from_str::<Studio>(&old).unwrap().updated();
        assert_eq!((s.headset.eq.name.as_str(), s.headset.eq.preamp), ("Warm", -3.));
        assert!(!s.strips[2].shapes() && s.keep_engine);
        // One with a bus is heard already.
        let bus = old.replace(r#"{"eq""#, r#"{"source":"bus","eq""#);
        let s = serde_json::from_str::<Studio>(&bus).unwrap().updated();
        assert!(!s.headset.shapes() && s.strips[2].shapes());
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
