//! Stateful stereo processing at 48 kHz. One processor per bridge, never shared between routes.
use crate::studio::{Band, Filter, Strip, Voice};
use std::f64::consts::TAU;

pub const FRAMES: usize = nnnoiseless::DenoiseState::FRAME_SIZE;
pub const SAMPLES: usize = 2 * FRAMES;
const RATE: f64 = 48000.;
fn gain(db: f32) -> f32 {
    10f32.powf(db / 20.)
}

// Normalized RBJ biquad coefficients. Use double precision for low frequency poles.
#[derive(Clone, Copy, Default)]
pub struct Coeff([f64; 5]);
impl Coeff {
    pub fn new(b: Band) -> Self {
        let a = 10f64.powf(b.db.clamp(-24., 24.) as f64 / 40.);
        let (sn, c) = (TAU * b.hz.clamp(20., 20000.) as f64 / RATE).sin_cos();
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

#[derive(Default)]
pub struct Processor {
    history: [[[f64; 2]; 10]; 2],
    bands: Option<[Band; 10]>,
    filters: [Coeff; 10],
    active: usize,
    noise: Option<Box<nnnoiseless::DenoiseState<'static>>>,
    dry: Vec<f32>,
    envelope: f32,
    gate: f32,
}

impl Processor {
    fn denoise(&mut self, pcm: &mut [f32; SAMPLES], strength: f32) {
        let input = std::array::from_fn::<_, FRAMES, _>(|i| (pcm[2 * i] + pcm[2 * i + 1]) * 16384.);
        let mut wet = [0.; FRAMES];
        let noise = self.noise.get_or_insert_with(nnnoiseless::DenoiseState::new);
        noise.process_frame(&mut wet, &input);
        // The overlap-add synthesis delays the wet signal by one frame.
        self.dry.resize(FRAMES, 0.);
        for (i, pair) in pcm.as_chunks_mut::<2>().0.iter_mut().enumerate() {
            let dry = self.dry[i];
            pair.fill((dry + strength.clamp(0., 1.) * (wet[i] - dry)) / 32768.);
        }
        self.dry.copy_from_slice(&input);
    }
    pub fn process(&mut self, pcm: &mut [f32; SAMPLES], strip: &Strip, mic: Option<&Voice>) {
        if let Some(v) = mic {
            if v.muted {
                pcm.fill(0.);
                return;
            }
            if v.suppression {
                self.denoise(pcm, v.strength)
            } else {
                self.noise = None;
                self.dry.clear()
            }
        }
        // Each active process has its own DSP state. Compile filters only
        // on edits and keep flat bands out of the per-sample loop.
        let bands = (!strip.bypass).then_some(strip.eq.bands);
        if self.bands != bands {
            self.bands = bands;
            self.active = 0;
            self.history = Default::default();
            if let Some(bands) = bands {
                for b in bands.into_iter().filter(|b| b.db != 0.) {
                    self.filters[self.active] = Coeff::new(b);
                    self.active += 1;
                }
            }
        }
        let eq = &self.filters[..self.active];
        let scale = gain(strip.boost.clamp(0., 12.) + if strip.bypass { 0. } else { strip.eq.preamp.clamp(-30., 12.) })
            * mic.map_or(1., |m| m.volume.clamp(0., 1.));
        let gate = mic.filter(|v| v.gate).map(|v| gain(v.threshold.clamp(-80., 0.)));
        let ratio = mic.filter(|v| v.compress).map(|v| v.ratio.clamp(1., 12.)).unwrap_or(if strip.smart { 3. } else { 1. });
        for pair in pcm.as_chunks_mut::<2>().0 {
            for (ch, x) in pair.iter_mut().enumerate() {
                let mut y = if x.is_finite() { *x as f64 } else { 0. };
                for (c, z) in eq.iter().zip(&mut self.history[ch]) {
                    y = c.run(y, z)
                }
                *x = y as f32 * scale;
            }
            let side = (pair[0] - pair[1]) * 0.5 * strip.width.clamp(-1., 1.);
            pair[0] += side;
            pair[1] -= side;
            let peak = pair[0].abs().max(pair[1].abs());
            self.envelope = peak.max(self.envelope * 0.9998);
            let open = gate.is_none_or(|t| self.envelope >= t);
            self.gate = if gate.is_none() {
                1.
            } else if open {
                (self.gate + 0.005).min(1.)
            } else {
                (self.gate - 0.001).max(0.)
            };
            let compression =
                if ratio > 1. && self.envelope > 0.2 { (self.envelope / 0.2).powf(1. / ratio - 1.) } else { 1. };
            for x in pair {
                *x = (*x * compression * self.gate).clamp(-1., 1.)
            }
        }
    }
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
        assert_eq!(p.active, 1);
        strip.eq.bands[2].db = 0.;
        block.fill(0.);
        p.process(&mut block, &strip, None);
        assert_eq!(p.active, 0);
        assert_eq!(block, [0.; SAMPLES]);
        strip.eq.bands[8].db = -8.;
        p.process(&mut block, &strip, None);
        assert_eq!(p.active, 1);
        assert_eq!(block, [0.; SAMPLES]);
        strip.bypass = true;
        p.process(&mut block, &strip, None);
        assert_eq!(p.active, 0);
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
