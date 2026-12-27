//! Persistent mixer controls and route validation. An empty route leaves Windows alone.
use rustymix_sound::place;
pub use rustymix_sound::{Band, Equalizer, Filter, Strip, Voice};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub const NAMES: [&str; 6] = ["Game", "Chat", "Media", "Aux", "Input", "Output"];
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
    /// Everything that plays on `output`, processed inside Windows. This is the output that is chosen in the window.
    pub headset: Strip,
    /// The same for the other outputs that were chosen before, by endpoint. Theirs goes on where the engine is in place.
    pub other_outputs: BTreeMap<String, Strip>,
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
            other_outputs: Default::default(),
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

    /// Shows another output, with its own EQ. One that never had any starts with a copy of the one shown before.
    pub fn choose_output(&mut self, id: &str) {
        if self.headset.output == id {
            return;
        }
        let new = self.other_outputs.remove(id).unwrap_or_else(|| self.headset.clone());
        let old = std::mem::replace(&mut self.headset, Strip { output: id.into(), ..new });
        if !old.output.is_empty() {
            self.other_outputs.insert(old.output.clone(), old);
        }
    }
    /// What the output with this GUID (see [`place::guid`]) is to sound like, if that was ever set.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn output(&self, guid: &str) -> Option<&Strip> {
        let mut all = std::iter::once(&self.headset).chain(self.other_outputs.values());
        all.find(|s| place::guid(&s.output).as_deref() == Some(guid))
    }

    /// Settings of a version whose groups had an EQ of their own. Now the output has one for all, and takes over the first that
    /// was meant for the output itself. The others are kept in the library, so that nothing goes on unseen and nothing is lost.
    pub fn updated(mut self) -> Self {
        for (group, name) in self.strips[..MIC].iter_mut().zip(NAMES) {
            let output = std::mem::take(&mut group.output);
            let old = std::mem::replace(group, Strip { output, ..Default::default() });
            if !old.shapes() {
                continue;
            }
            if old.source.is_empty() && !self.headset.shapes() {
                self.headset = Strip { output: std::mem::take(&mut self.headset.output), ..old };
            } else if old.eq.preamp != 0. || old.eq.bands.iter().any(|b| b.db != 0.) {
                let name = format!("{name} EQ");
                self.library.entry(name.clone()).or_insert(Equalizer { name, ..old.eq });
            }
        }
        self
    }

    /// Where the app itself carries the microphone: to a virtual cable or, for a test (`monitor`), to the headphones.
    pub fn mic_patch(&self, devices: &[Device], monitor: bool) -> Result<Option<Patch>, &'static str> {
        let strip = &self.strips[MIC];
        if strip.source.is_empty() || self.voice.muted {
            return Ok(None);
        }
        let target = if monitor { DEFAULT } else { &strip.output };
        if target.is_empty() {
            return Err("Choose a mic send or test with headphones");
        }
        let Some(from) = devices.iter().find(|d| !d.native && d.input && d.id == strip.source) else {
            return Err("Source disconnected");
        };
        let to = if target == VIRTUAL_MIC {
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
        if target != VIRTUAL_MIC
            && !self.voice.always_stream
            && cable_end(devices, &to.id).is_some_and(|d| d.listening == Some(false))
        {
            return Err("Waiting for a recording app");
        }
        if !monitor && self.strips[..MIC].iter().any(|s| s.output == to.id) {
            return Err("Choose a separate cable for the mic");
        }
        if !monitor && to.default {
            return Err("The cable is your Windows default output. Set that back to your headset");
        }
        Ok(Some(Patch { from: from.id.clone(), to: to.id.clone() }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_microphone_opens_only_when_asked_and_never_into_speakers() {
        let mut s = Studio::default();
        let d = ["speakers", "cable", "mic"].map(|n| Device {
            id: n.into(),
            name: n.into(),
            input: n == "mic",
            default: n == "speakers",
            ..Default::default()
        });
        assert_eq!(s.mic_patch(&d, true), Ok(None));
        s.strips[MIC].source = "mic".into();
        assert!(s.mic_patch(&d, false).is_err());
        assert_eq!(s.mic_patch(&d, true).unwrap().unwrap().to, "speakers");
        s.strips[MIC].output = "speakers".into();
        assert!(s.mic_patch(&d, false).is_err());
        s.strips[MIC].output = "cable".into();
        assert_eq!(s.mic_patch(&d, false).unwrap().unwrap().to, "cable");
        // Not where a group plays.
        s.strips[0].output = "cable".into();
        assert!(s.mic_patch(&d, false).is_err());
        s.voice.muted = true;
        assert_eq!(s.mic_patch(&d, true), Ok(None));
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
        assert!(s.mic_patch(&d, false).unwrap().is_some());
        d[3].listening = Some(false);
        assert_eq!(s.mic_patch(&d, false), Err("Waiting for a recording app"));
        assert_eq!(s.mic_patch(&d, true).unwrap().unwrap().to, "headset");
        d[3].listening = Some(true);
        assert_eq!(s.mic_patch(&d, false).unwrap().unwrap().to, "feed");
        assert_eq!(cable_end(&d, "headset"), None);
    }

    #[test]
    fn the_headset_takes_over_the_eq_of_a_group() {
        let old = r#"{"strips":[{},{},{"eq":{"name":"Warm","bands":[],"preamp":-3.0}},{},{}],"voice":{}}"#;
        let old = old.replace("[]", &serde_json::to_string(&Equalizer::default().bands).unwrap());
        let s = serde_json::from_str::<Studio>(&old).unwrap().updated();
        assert_eq!((s.headset.eq.name.as_str(), s.headset.eq.preamp), ("Warm", -3.));
        assert!(!s.strips[2].shapes() && s.keep_engine);
        // One that was for a group alone is not put on everything.
        let bus = old.replace(r#"{"eq""#, r#"{"source":"bus","per_app":true,"output":"speakers","eq""#);
        let s = serde_json::from_str::<Studio>(&bus).unwrap().updated();
        assert!(!s.headset.shapes());
        assert_eq!(s.strips[2], Strip { output: "speakers".into(), ..Default::default() });
        assert_eq!(s.library["Media EQ"].preamp, -3.);
        assert_eq!(s.clone().updated(), s);
        // A flat one is not worth keeping.
        let boost = r#"{"strips":[{"source":"bus","boost":3.0},{},{},{},{}]}"#;
        assert_eq!(serde_json::from_str::<Studio>(boost).unwrap().updated(), Studio::default());
    }

    #[test]
    fn every_output_keeps_its_own_eq() {
        let [a, b] = ["a", "b"].map(|c| format!("{{0.0.0.00000000}}.{{5A59A6B4-56F0-480E-B0B0-5E122F973FA{c}}}"));
        let mut s = Studio::default();
        s.headset.eq.preamp = -1.;
        s.choose_output(&a);
        assert!(s.other_outputs.is_empty() && s.headset.eq.preamp == -1.);
        s.headset.eq.preamp = -2.;
        s.choose_output(&b);
        assert_eq!((s.headset.output.as_str(), s.headset.eq.preamp), (b.as_str(), -2.));
        s.headset.eq.preamp = -3.;
        let of = |s: &Studio, id: &str| s.output(&place::guid(id).unwrap()).map(|s| s.eq.preamp);
        for shown in [&a, &a, &b] {
            s.choose_output(shown);
            assert_eq!((&s.headset.output, s.other_outputs.len()), (shown, 1));
            assert_eq!((of(&s, &a), of(&s, &b)), (Some(-2.), Some(-3.)));
        }
        s = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!((of(&s, &a), of(&s, &b)), (Some(-2.), Some(-3.)));
        assert_eq!(of(&s, &a.replace("FAa", "FAc")), None);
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
        assert!(studio.mic_patch(&d[..3], false).is_err());
        assert!(studio.mic_patch(&d, false).is_err());
        d[2].listening = Some(false);
        assert_eq!(studio.mic_patch(&d, false), Err("Waiting for a recording app"));
        assert_eq!(studio.mic_patch(&d, true).unwrap().unwrap().to, "headphones");
        studio.voice.always_stream = true;
        assert_eq!(studio.mic_patch(&d, false).unwrap().unwrap().to, "feed");
        studio.voice.always_stream = false;
        d[2].listening = Some(true);
        assert_eq!(studio.mic_patch(&d, false).unwrap().unwrap().to, "feed");
        studio.voice.muted = true;
        assert_eq!(studio.mic_patch(&d, false), Ok(None));
        studio.voice.muted = false;
        d[3].default = true;
        assert!(studio.mic_patch(&d, false).is_err());
        d[3].default = false;
        studio.strips[MIC].source = "capture".into();
        assert!(studio.mic_patch(&d, false).is_err());
        let mut duplicate = d.to_vec();
        duplicate.push(d[2].clone());
        assert!(mic_pair(&duplicate).is_err());
    }
}
