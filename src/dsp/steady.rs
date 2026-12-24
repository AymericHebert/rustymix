//! Takes steady noise (a fan, hiss, hum) out of the microphone ahead of RNNoise, which removes keyboards and voices nearby but
//! can take a hissy fan for a voice and let it through.
//!
//! Speech comes and goes in every frequency; steady noise is what remains in the pauses. So the least power each frequency had
//! over the last two seconds or so is the noise, and each frequency is turned down by how little it rises above that.
use super::FRAMES;
use realfft::num_complex::Complex32;
use realfft::{ComplexToReal, RealFftPlanner, RealToComplex};
use std::sync::Arc;

const SIZE: usize = 2 * FRAMES;
const BINS: usize = FRAMES + 1;
/// The past is kept as the least power of each of these stretches, so that the oldest can be forgotten.
const STRETCHES: usize = 8;
const STRETCH: usize = 30;
/// The least of a noise's fluctuating power lies below its mean by about this.
const BIAS: f32 = 4.0;
/// Turning noise down by at most 24 dB leaves no gurgling remains.
const FLOOR: f32 = 0.063;

pub struct Steady {
    forward: Arc<dyn RealToComplex<f32>>,
    backward: Arc<dyn ComplexToReal<f32>>,
    window: Vec<f32>,
    time: Vec<f32>,
    spectrum: Vec<Complex32>,
    scratch: Vec<Complex32>,
    last: [f32; FRAMES],
    tail: [f32; FRAMES],
    power: Vec<f32>,
    least: Vec<[f32; STRETCHES]>,
    /// The speech estimated in the last frame, relative to the noise.
    speech: Vec<f32>,
    frame: usize,
}

impl Steady {
    pub fn new() -> Self {
        let mut plan = RealFftPlanner::new();
        let (forward, backward) = (plan.plan_fft_forward(SIZE), plan.plan_fft_inverse(SIZE));
        let scratch = forward.get_scratch_len().max(backward.get_scratch_len());
        Self {
            forward,
            backward,
            window: (0..SIZE).map(|i| (std::f32::consts::PI * (i as f32 + 0.5) / SIZE as f32).sin()).collect(),
            time: vec![0.; SIZE],
            spectrum: vec![Complex32::default(); BINS],
            scratch: vec![Complex32::default(); scratch],
            last: [0.; FRAMES],
            tail: [0.; FRAMES],
            power: vec![0.; BINS],
            least: vec![[f32::MAX; STRETCHES]; BINS],
            speech: vec![0.; BINS],
            frame: 0,
        }
    }

    /// One frame in place. The result is one frame late.
    pub fn process(&mut self, pcm: &mut [f32; FRAMES]) {
        for i in 0..FRAMES {
            self.time[i] = self.last[i] * self.window[i];
            self.time[i + FRAMES] = pcm[i] * self.window[i + FRAMES];
        }
        self.last = *pcm;
        // (lengths are fixed above, so neither transform can fail)
        let _ = self.forward.process_with_scratch(&mut self.time, &mut self.spectrum, &mut self.scratch);
        let stretch = self.frame / STRETCH % STRETCHES;
        let fresh = self.frame.is_multiple_of(STRETCH);
        for (i, x) in self.spectrum.iter_mut().enumerate() {
            let now = x.norm_sqr();
            self.power[i] = if self.frame == 0 { now } else { 0.7 * self.power[i] + 0.3 * now };
            let least = &mut self.least[i];
            least[stretch] = if fresh { self.power[i] } else { least[stretch].min(self.power[i]) };
            let noise = least.iter().fold(f32::MAX, |m, x| m.min(*x)) * BIAS + 1e-9;
            let over = (now / noise - 1.).clamp(0., 1e4);
            // Leaning on the last frame keeps lone bins from flickering, which is heard as gurgling.
            let ratio = 0.9 * self.speech[i] + 0.1 * over;
            let gain = (ratio / (1. + ratio)).max(FLOOR);
            self.speech[i] = gain * gain * now / noise;
            *x *= gain;
        }
        self.spectrum[0].im = 0.;
        self.spectrum[BINS - 1].im = 0.;
        self.frame += 1;
        let _ = self.backward.process_with_scratch(&mut self.spectrum, &mut self.time, &mut self.scratch);
        for i in 0..FRAMES {
            pcm[i] = self.tail[i] + self.time[i] * self.window[i] / SIZE as f32;
            self.tail[i] = self.time[i + FRAMES] * self.window[i + FRAMES] / SIZE as f32;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dsp::{Processor, SAMPLES};
    use crate::studio::{Strip, Voice};
    use std::f32::consts::TAU;

    fn db(after: &[f32], before: &[f32]) -> f32 {
        let power = |s: &[f32]| s.iter().map(|x| x * x).sum::<f32>() / s.len() as f32;
        10. * (power(after) / power(before)).log10()
    }
    /// Noise of a small fan at about -40 dB, with more or less of its hiss.
    fn fan(seconds: usize, hiss: f32) -> Vec<f32> {
        let (mut seed, mut last) = (88172645463325252u64, 0.);
        let fan = (0..48000 * seconds).map(|_| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            last += ((seed >> 40) as f32 / (1 << 23) as f32 - 1. - last) * hiss;
            last * 0.017 * ((2. - hiss) / hiss).sqrt()
        });
        fan.collect()
    }

    #[test]
    fn a_fan_goes_whenever_the_microphone_opens() {
        let voice = Voice { muted: false, suppression: true, strength: 1., gate: false, compress: false, ..Voice::default() };
        for hiss in [1., 0.2] {
            let fan = fan(12, hiss);
            // RNNoise alone lets some of these through almost whole.
            for start in 0..16 {
                let mut p = Processor::default();
                let sound = &fan[start * 24077..][..FRAMES * 400];
                let mut out = Vec::new();
                for frame in sound.as_chunks::<FRAMES>().0 {
                    let mut pcm: [f32; SAMPLES] = std::array::from_fn(|i| frame[i / 2]);
                    p.process(&mut pcm, &Strip::default(), Some(&voice));
                    out.extend(pcm.iter().step_by(2));
                }
                let left = db(&out[FRAMES * 300..], &sound[FRAMES * 300..]);
                assert!(left < -12., "hiss {hiss}, start {start}: {left} dB");
            }
        }
    }

    #[test]
    fn syllables_keep_their_level_in_noise() {
        // Four syllables a second without a pause for breath, some 25 dB above the fan. As in speech, the pitch moves
        // (140 Hz, give or take 15) and each consonant closes the mouth for a moment (70 ms).
        let mut turn = 0.;
        let voice = (0..48000 * 6).map(|i| {
            let t = i as f32 / 48000.;
            turn += TAU * (140. + 15. * (TAU * 0.7 * t).sin()) / 48000.;
            let open = (t % 0.25 / 0.18).min(1.) * std::f32::consts::PI;
            (1..20).map(|h| (turn * h as f32).sin() / h as f32).sum::<f32>() * open.sin() * 0.25
        });
        let voice: Vec<f32> = voice.collect();
        let mut steady = Steady::new();
        let mut out = Vec::new();
        for (voice, fan) in voice.as_chunks::<FRAMES>().0.iter().zip(fan(6, 1.).as_chunks::<FRAMES>().0) {
            let mut pcm = std::array::from_fn(|i| (voice[i] + fan[i]) * 32768.);
            steady.process(&mut pcm);
            out.extend(pcm.map(|x| x / 32768.));
        }
        let (out, voice) = (&out[FRAMES * 201..], &voice[FRAMES * 200..voice.len() - FRAMES]);
        let error: Vec<f32> = out.iter().zip(voice).map(|(a, b)| a - b).collect();
        assert!(db(out, voice).abs() < 1., "level {} dB", db(out, voice));
        assert!(db(&error, voice) < -12., "error {} dB", db(&error, voice));
    }
}
