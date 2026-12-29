//! The processing itself. State belongs to one stream of sound and is never shared.
mod clicks;
pub mod deep;
mod echo;
mod leveler;
mod spectrum;
mod steady;

use crate::{Band, Filter, Strip, Voice};
use std::collections::VecDeque;
use std::f64::consts::TAU;

pub const FRAMES: usize = nnnoiseless::DenoiseState::FRAME_SIZE;
pub const SAMPLES: usize = 2 * FRAMES;
pub const RATE: f64 = 48000.;
pub const MAX_CHANNELS: usize = 8;
/// How long the noise gate stays open after the last sound above its threshold, in seconds, so that it does not cut off the quiet
/// end of a word.
const HOLD: f64 = 0.2;
fn gain(db: f32) -> f32 {
    10f32.powf(db / 20.)
}

// Normalized RBJ biquad coefficients. Use double precision for low frequency poles.
#[derive(Clone, Copy, Default)]
pub struct Coeff([f64; 5]);
impl Coeff {
    pub fn new(b: Band) -> Self {
        Self::at(b, RATE)
    }
    pub fn at(b: Band, rate: f64) -> Self {
        let top = 0.49 * rate;
        // A slow microphone has no sound where this band is.
        if b.hz as f64 > top && b.kind != Filter::LowShelf {
            return Self([1., 0., 0., 0., 0.]);
        }
        let a = 10f64.powf(b.db.clamp(-24., 24.) as f64 / 40.);
        let (sn, c) = (TAU * (b.hz.clamp(20., 20000.) as f64).min(top) / rate).sin_cos();
        let alpha = sn / (2. * b.q.clamp(0.1, 20.) as f64);
        let s = 2. * a.sqrt() * alpha;
        let (u, v) = (a + 1., a - 1.);
        let [b0, b1, b2, a0, a1, a2] = match b.kind {
            Filter::Peak => [1. + alpha * a, -2. * c, 1. - alpha * a, 1. + alpha / a, -2. * c, 1. - alpha / a],
            Filter::LowShelf => [
                a * (u - v * c + s),
                2. * a * (v - u * c),
                a * (u - v * c - s),
                u + v * c + s,
                -2. * (v + u * c),
                u + v * c - s,
            ],
            Filter::HighShelf => [
                a * (u + v * c + s),
                -2. * a * (v + u * c),
                a * (u + v * c - s),
                u - v * c + s,
                2. * (v - u * c),
                u - v * c - s,
            ],
        };
        Self([b0 / a0, b1 / a0, b2 / a0, a1 / a0, a2 / a0])
    }
    pub fn response(self, hz: f32) -> f32 {
        let w = TAU * hz as f64 / RATE;
        let [b, c, d, e, f] = self.0;
        let power = |x: f64, y: f64, z: f64| {
            (x + y * w.cos() + z * (2. * w).cos()).powi(2) + (y * w.sin() + z * (2. * w).sin()).powi(2)
        };
        (10. * (power(b, c, d) / power(1., e, f)).log10()) as f32
    }
    fn run(self, x: f64, z: &mut [f64; 2]) -> f64 {
        let [b0, b1, b2, a1, a2] = self.0;
        let y = b0 * x + z[0];
        z[0] = b1 * x - a1 * y + z[1];
        z[1] = b2 * x - a2 * y;
        y
    }
}

/// EQ, stereo width, gate, smart gain control, compressor and limiter, at any rate and for up to [`MAX_CHANNELS`] channels.
#[derive(Clone)]
pub struct Shaper {
    rate: f64,
    channels: usize,
    history: [[[f64; 2]; 10]; MAX_CHANNELS],
    bands: Option<[Band; 10]>,
    filters: [Coeff; 10],
    active: usize,
    envelope: f32,
    gate: f32,
    /// Samples until the gate closes.
    held: usize,
    leveler: leveler::Leveler,
    limit: f32,
}

impl Shaper {
    pub fn new(rate: f64, channels: usize) -> Self {
        Self {
            rate,
            channels: channels.clamp(1, MAX_CHANNELS),
            history: Default::default(),
            bands: None,
            filters: Default::default(),
            active: 0,
            envelope: 0.,
            gate: 0.,
            held: 0,
            leveler: leveler::Leveler::new(rate),
            limit: 1.,
        }
    }

    pub fn process(&mut self, pcm: &mut [f32], strip: &Strip, mic: Option<&Voice>) {
        if mic.is_some_and(|v| v.muted) {
            pcm.fill(0.);
            return;
        }
        // Compile filters only on edits and keep flat bands out of the per-sample loop.
        let bands = (!strip.bypass).then_some(strip.eq.bands);
        if self.bands != bands {
            // While a slider is dragged the same filters stay in use: keep their history, or every step clicks.
            let used = |b: Option<[Band; 10]>| b.map_or([false; 10], |b| b.map(|b| b.db != 0.));
            if used(self.bands) != used(bands) {
                self.history = Default::default();
            }
            self.bands = bands;
            self.active = 0;
            if let Some(bands) = bands {
                for b in bands.into_iter().filter(|b| b.db != 0.) {
                    self.filters[self.active] = Coeff::at(b, self.rate);
                    self.active += 1;
                }
            }
        }
        // The speeds below are per sample at 48 kHz.
        let pace = (RATE / self.rate) as f32;
        let fall = 0.9998f32.powf(pace);
        let hold = (HOLD * self.rate) as usize;
        let eq = &self.filters[..self.active];
        let scale = gain(strip.boost.clamp(0., 12.) + if strip.bypass { 0. } else { strip.eq.preamp.clamp(-30., 12.) });
        // (last of all, so that a quiet test does not close the gate, and smart gain control does not make up for it)
        let volume = mic.map_or(1., |m| m.volume.clamp(0., 1.));
        let target = mic.filter(|v| v.auto_gain).map(|v| v.target);
        let gate = mic.filter(|v| v.gate).map(|v| gain(v.threshold.clamp(-80., 0.)));
        let ratio = mic.filter(|v| v.compress).map(|v| v.ratio.clamp(1., 12.)).unwrap_or(if strip.smart { 3. } else { 1. });
        for frame in pcm.chunks_exact_mut(self.channels) {
            for (x, history) in frame.iter_mut().zip(&mut self.history) {
                let mut y = if x.is_finite() { *x as f64 } else { 0. };
                for (c, z) in eq.iter().zip(history) {
                    y = c.run(y, z)
                }
                *x = y as f32 * scale;
            }
            if let [left, right] = frame {
                let side = (*left - *right) * 0.5 * strip.width.clamp(-1., 1.);
                *left += side;
                *right -= side;
            }
            let peak = frame.iter().fold(0f32, |m, x| m.max(x.abs()));
            self.envelope = peak.max(self.envelope * fall);
            let open = gate.is_none_or(|t| self.envelope >= t);
            self.held = if open { hold } else { self.held.saturating_sub(1) };
            self.gate = match gate {
                None => 1.,
                Some(_) if self.held > 0 => (self.gate + 0.005 * pace).min(1.),
                Some(_) => (self.gate - 0.001 * pace).max(0.),
            };
            let lift = self.leveler.next(peak * peak, target, open);
            let envelope = self.envelope * lift;
            let compression = lift * if ratio > 1. && envelope > 0.2 { (envelope / 0.2).powf(1. / ratio - 1.) } else { 1. };
            // Turn peaks past full scale down instead of clipping them. Sound that stays below is untouched.
            let peak = peak * compression * self.gate;
            let limit = (self.limit + (1. - self.limit) * 0.0002 * pace).min(1. / peak.max(1.));
            self.limit = if limit > 0.99999 { 1. } else { limit };
            for x in frame {
                *x = (*x * compression * self.gate * limit).clamp(-1., 1.) * volume
            }
        }
        // What is left ringing after the sound ends would shrink to numbers a processor is very slow with.
        for z in self.history.as_flattened_mut().as_flattened_mut() {
            if z.abs() < 1e-30 {
                *z = 0.
            }
        }
    }
}

/// Takes echo and noise out of a voice, [`FRAMES`] samples at a time at 48 kHz. The result is [`Denoiser::LATE`] such blocks late,
/// whichever of the two is on, so that they can be switched without a gap.
pub struct Denoiser {
    forward: spectrum::Forward,
    clicks: clicks::Clicks,
    echo: echo::Echo,
    /// With the noise still in it, for a strength below 1.
    plain: spectrum::Backward,
    steady: steady::Steady,
    quiet: spectrum::Backward,
    voice: Box<nnnoiseless::DenoiseState<'static>>,
    dry: [f32; FRAMES],
    /// How strong the last block ended.
    strength: Option<f32>,
    /// Blocks until what the noise cancellation remembers from before its rest is through.
    stale: usize,
    deep: Option<deep::Deep>,
    /// How much of what is heard comes from `deep`. The rest comes from everything else here.
    share: Option<f32>,
    /// For how many blocks the one of the two that is to be heard has been running.
    awake: usize,
}
impl Default for Denoiser {
    fn default() -> Self {
        Self {
            forward: spectrum::Forward::new(),
            clicks: clicks::Clicks::new(),
            echo: echo::Echo::new(),
            plain: spectrum::Backward::new(),
            steady: steady::Steady::new(),
            quiet: spectrum::Backward::new(),
            voice: nnnoiseless::DenoiseState::new(),
            dry: [0.; FRAMES],
            strength: None,
            stale: 0,
            deep: deep::Deep::new(),
            share: None,
            awake: 0,
        }
    }
}
impl Denoiser {
    pub const LATE: usize = 2 + clicks::WAIT;
    /// How many blocks one way of cancelling noise runs unheard before it takes over from the other: what it remembers from before
    /// its rest has to be through, and it has to know the noise.
    const READY: usize = 20;

    pub fn process(&mut self, pcm: &mut [f32; FRAMES], voice: &Voice) {
        let input = pcm.map(|x| if x.is_finite() { x * 32768. } else { 0. });
        let to = if voice.suppression && voice.deep && self.deep.is_some() { 1. } else { 0. };
        let before = *self.share.get_or_insert(to);
        if before == to {
            self.awake = 0;
        } else {
            // (at the end of a rest)
            if self.awake == 0 {
                match &mut self.deep {
                    Some(deep) if to == 1. => deep.forget(),
                    _ => (self.strength, self.stale) = (None, 3),
                }
            }
            self.awake += 1;
        }
        let share = if self.awake > Self::READY { to } else { before };
        self.share = Some(share);
        // Only one of them works, but for the moment in which the other takes over.
        let usual = if before < 1. || to < 1. { self.usual(&input, voice) } else { [0.; FRAMES] };
        let deep = match &mut self.deep {
            Some(deep) if before > 0. || to > 0. => deep.process(&input, voice),
            _ => [0.; FRAMES],
        };
        for (i, x) in pcm.iter_mut().enumerate() {
            let share = before + (share - before) * (i + 1) as f32 / FRAMES as f32;
            *x = (usual[i] + share * (deep[i] - usual[i])) / 32768.;
        }
    }

    /// Everything but [`deep`].
    fn usual(&mut self, input: &[f32; FRAMES], voice: &Voice) -> [f32; FRAMES] {
        let spectrum = self.forward.process(input);
        let mut strength = if voice.suppression { voice.strength.clamp(0., 1.) } else { 0. };
        // (first, so that a click is not taken for a voice that echoes)
        self.clicks.process(spectrum, strength);
        self.echo.process(spectrum, if voice.echo { voice.echo_amount.clamp(0., 1.) } else { 0. });
        // Going back to sound and RNNoise delay it by one block each.
        let dry = std::mem::replace(&mut self.dry, self.plain.process(spectrum));
        let mut wet = dry;
        let before = self.strength.unwrap_or(strength);
        if strength == 0. && before == 0. {
            // RNNoise is most of the work: let it rest.
            self.stale = 3;
        } else {
            self.steady.process(spectrum);
            self.voice.process_frame(&mut wet, &self.quiet.process(spectrum));
            if self.stale > 0 {
                self.stale -= 1;
                strength = 0.;
            }
        }
        self.strength = Some(strength);
        std::array::from_fn(|i| {
            let strength = before + (strength - before) * (i + 1) as f32 / FRAMES as f32;
            dry[i] + strength * (wet[i] - dry[i])
        })
    }
}

/// All of it for a stereo stream at 48 kHz in blocks of [`FRAMES`], as the bridges carry.
pub struct Processor {
    noise: Option<Denoiser>,
    shaper: Shaper,
}
impl Default for Processor {
    fn default() -> Self {
        Self { noise: None, shaper: Shaper::new(RATE, 2) }
    }
}
impl Processor {
    pub fn process(&mut self, pcm: &mut [f32; SAMPLES], strip: &Strip, mic: Option<&Voice>) {
        match mic.filter(|v| v.cleans() && !v.muted) {
            Some(v) => {
                let mut mono = std::array::from_fn(|i| (pcm[2 * i] + pcm[2 * i + 1]) * 0.5);
                self.noise.get_or_insert_default().process(&mut mono, v);
                for (pair, x) in pcm.as_chunks_mut::<2>().0.iter_mut().zip(mono) {
                    pair.fill(x)
                }
            }
            None => self.noise = None,
        }
        self.shaper.process(pcm, strip, mic);
    }
}

/// Shortens queued stereo sound by `cut` frames, fading across the join so that it is not heard. Two devices never run at quite
/// the same rate; this takes up the difference. Gives whether there was enough sound to do it.
pub fn splice(queue: &mut VecDeque<f32>, cut: usize) -> bool {
    if cut == 0 || queue.len() < 4 * cut {
        return false;
    }
    for i in 0..2 * cut {
        let t = (i / 2) as f32 / cut as f32;
        queue[i] += (queue[i + 2 * cut] - queue[i]) * t;
    }
    queue.drain(2 * cut..4 * cut);
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn eq_gain_and_shelves() {
        let mut b = Band { kind: Filter::Peak, hz: 1000., db: 6., q: 1. };
        assert!((Coeff::new(b).response(1000.) - 6.).abs() < 0.001);
        b.kind = Filter::LowShelf;
        assert!((Coeff::new(b).response(20.) - 6.).abs() < 0.1);
        b.kind = Filter::HighShelf;
        assert!(Coeff::new(b).response(20.).abs() < 0.1);
        assert!((Coeff::new(b).response(19000.) - 6.).abs() < 0.1);
    }
    #[test]
    fn flat_is_transparent_and_bypass_skips_preamp() {
        let mut p = Processor::default();
        let mut s = Strip::default();
        let mut audio = [0.4; SAMPLES];
        p.process(&mut audio, &s, None);
        assert_eq!(audio, [0.4; SAMPLES]);
        s.eq.preamp = -6.;
        p.process(&mut audio, &s, None);
        assert!((audio[100] - 0.2).abs() < 0.001);
        s.bypass = true;
        let old = audio;
        p.process(&mut audio, &s, None);
        assert_eq!(audio, old);
    }
    #[test]
    fn disabling_bands_discards_their_history() {
        let mut p = Processor::default();
        let mut strip = Strip::default();
        strip.eq.bands[2].db = 4.;
        let mut block = [0.2; SAMPLES];
        p.process(&mut block, &strip, None);
        assert_eq!(p.shaper.active, 1);
        strip.eq.bands[2].db = 0.;
        block.fill(0.);
        p.process(&mut block, &strip, None);
        assert_eq!(p.shaper.active, 0);
        assert_eq!(block, [0.; SAMPLES]);
        strip.eq.bands[8].db = -8.;
        p.process(&mut block, &strip, None);
        assert_eq!(p.shaper.active, 1);
        assert_eq!(block, [0.; SAMPLES]);
        strip.bypass = true;
        p.process(&mut block, &strip, None);
        assert_eq!(p.shaper.active, 0);
    }

    #[test]
    fn boosts_are_limited_instead_of_clipped() {
        let mut p = Processor::default();
        let strip = Strip { boost: 12., ..Default::default() };
        let tone = |f: usize| std::array::from_fn(|i| ((i / 2 + f * FRAMES) as f32 * 0.13).sin() * 0.5);
        let mut last = [0.; SAMPLES];
        for f in 0..20 {
            last = tone(f);
            p.process(&mut last, &strip, None);
        }
        assert!(last.iter().all(|x| x.abs() <= 1.));
        // Clipped, this sine would spend two thirds of its time flat against full scale.
        assert!(last.iter().filter(|x| x.abs() > 0.999).count() < SAMPLES / 5);
        assert!(last.iter().any(|x| x.abs() > 0.9));
    }

    #[test]
    fn splicing_shortens_without_a_step() {
        let wave = |i: usize| (i as f32 * 0.02).sin();
        let mut q: VecDeque<f32> = (0..960).flat_map(|i| [wave(i), -wave(i)]).collect();
        assert!(splice(&mut q, 240));
        assert_eq!(q.len(), 2 * 720);
        assert_eq!((q[0], q[1]), (wave(0), -wave(0)));
        assert_eq!(q[2 * 240], wave(480));
        for i in 1..720 {
            assert!((q[2 * i] - q[2 * i - 2]).abs() < 0.04, "step at {i}");
            assert_eq!(q[2 * i], -q[2 * i + 1]);
        }
        assert!(!splice(&mut VecDeque::from(vec![0.; 100]), 240));
    }

    #[test]
    fn the_gate_waits_for_the_end_of_a_word() {
        let voice = Voice { gate: true, threshold: -30., ..Voice::default() };
        for rate in [16000, 48000] {
            // Half a second of a voice, a quiet end below the threshold, and then only the room.
            let sound = |i: usize| match i as f32 / rate as f32 {
                t if t < 0.5 => 0.2,
                t if t < 0.8 => 0.01,
                _ => 0.002,
            };
            let mut pcm: Vec<f32> = (0..rate).map(sound).collect();
            Shaper::new(rate as f64, 1).process(&mut pcm, &Strip::default(), Some(&voice));
            let at = |seconds: f32| pcm[(seconds * rate as f32) as usize];
            assert_eq!((at(0.4), at(0.75)), (0.2, 0.01), "{rate} Hz cuts the word off");
            assert_eq!(at(0.95), 0., "{rate} Hz stays open");
        }
        // Without a word before it nothing gets through.
        let mut quiet = vec![0.01; 48000];
        Shaper::new(RATE, 1).process(&mut quiet, &Strip::default(), Some(&voice));
        assert!(quiet.iter().all(|x| *x == 0.));
    }

    #[test]
    fn voice_controls_and_silence() {
        let mut p = Processor::default();
        let mut v = Voice { gate: true, ..Default::default() };
        let mut audio = [0.00001; SAMPLES];
        p.process(&mut audio, &Strip::default(), Some(&v));
        assert_eq!(audio, [0.; SAMPLES]);
        v.compress = true;
        audio.fill(0.9);
        p.process(&mut audio, &Strip::default(), Some(&v));
        assert!((0.2..0.5).contains(&audio[900]));
        v.suppression = true;
        p.process(&mut audio, &Strip::default(), Some(&v));
        assert!(audio.iter().all(|x| x.is_finite()));
        v.muted = true;
        p.process(&mut audio, &Strip::default(), Some(&v));
        assert_eq!(audio, [0.; SAMPLES]);
    }
}

#[cfg(test)]
mod signals;
