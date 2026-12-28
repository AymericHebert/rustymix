//! Turns down the clicks of a keyboard or mouse while someone speaks, where the noise gate is open and RNNoise lets most of them
//! through. It does most between words. In the middle of a sound it can only make them smaller.
//!
//! A click is over in 20 ms, while the sounds of speech last longer. So whatever rises above both the sound just before it and
//! the sound just after it is no voice, and is turned down to the louder of the two. To know what comes after, it has to wait.
use super::spectrum::BINS;
use realfft::num_complex::Complex32;

/// How many frames of 10 ms it waits.
pub const WAIT: usize = 2;
/// How many frames before the click it looks at.
const BEFORE: usize = 3;
const FRAMES: usize = BEFORE + 1 + WAIT;
/// Below 1 kHz a click is only a dull thump, and a voice has its strongest sounds.
const LOWEST: usize = 20;
/// Frequencies on each side that are looked at together, so that single ones do not flicker.
const AROUND: usize = 4;
/// What may rise above its surroundings, as power.
const ABOVE: f32 = 2.;
const FLOOR: f32 = 0.05;

pub struct Clicks {
    spectra: [Vec<Complex32>; WAIT + 1],
    power: [Vec<f32>; FRAMES],
    frame: usize,
}
impl Clicks {
    pub fn new() -> Self {
        Self {
            spectra: std::array::from_fn(|_| vec![Complex32::default(); BINS]),
            power: std::array::from_fn(|_| vec![0.; BINS]),
            frame: 0,
        }
    }
    /// Takes a frame and leaves the one from [`WAIT`] frames ago in its place. `amount` is 0..=1.
    pub fn process(&mut self, spectrum: &mut [Complex32], amount: f32) {
        self.spectra[self.frame % (WAIT + 1)].copy_from_slice(spectrum);
        let power = &mut self.power[self.frame % FRAMES];
        for (i, power) in power.iter_mut().enumerate() {
            let near = &spectrum[i.saturating_sub(AROUND)..(i + AROUND + 1).min(BINS)];
            *power = near.iter().map(|x| x.norm_sqr()).sum::<f32>() / near.len() as f32;
        }
        // (the oldest is next in turn)
        spectrum.copy_from_slice(&self.spectra[(self.frame + 1) % (WAIT + 1)]);
        let at = |age: usize, i: usize| self.power[(self.frame + FRAMES - age) % FRAMES][i];
        for (i, x) in spectrum.iter_mut().enumerate().skip(LOWEST) {
            let after = (0..WAIT).map(|age| at(age, i)).fold(f32::MAX, f32::min);
            let before = (WAIT + 1..FRAMES).map(|age| at(age, i)).fold(f32::MAX, f32::min);
            let gain = (ABOVE * after.max(before) / (at(WAIT, i) + 1e-9)).min(1.).sqrt().max(FLOOR);
            *x *= 1. - amount * (1. - gain);
        }
        // (counts on from where both turns start anew)
        self.frame = (self.frame + 1) % (FRAMES * (WAIT + 1));
    }
}

#[cfg(test)]
mod tests {
    use super::super::signals::{db, speech};
    use super::super::{Denoiser, FRAMES};
    use crate::Voice;

    fn cleaned(sound: &[f32], strength: f32) -> Vec<f32> {
        let voice = Voice { suppression: true, strength, ..Voice::default() };
        let mut d = Denoiser::default();
        let mut out = Vec::new();
        for block in sound.as_chunks::<FRAMES>().0 {
            let mut block = *block;
            d.process(&mut block, &voice);
            out.extend(block);
        }
        out.split_off(Denoiser::LATE * FRAMES)
    }
    /// Only what a click is made of: the voice's strongest sounds are lower.
    fn high(sound: &[f32]) -> Vec<f32> {
        let mut out = sound.to_vec();
        for _ in 0..3 {
            let mut low = 0.;
            out.iter_mut().for_each(|x| {
                low += (*x - low) * 0.18;
                *x -= low;
            });
        }
        out
    }
    /// Four keys a second, each a click on the way down and a weaker one on the way up.
    fn keys(seconds: usize) -> Vec<f32> {
        let mut seed = 88172645463325252u64;
        let mut out = vec![0.; 48000 * seconds];
        for key in 4..4 * seconds - 1 {
            for (at, loud) in [(0, 0.1), (4300, 0.06)] {
                for i in 0..1500 {
                    seed ^= seed << 13;
                    seed ^= seed >> 7;
                    seed ^= seed << 17;
                    let noise = (seed >> 40) as f32 / (1 << 23) as f32 - 1.;
                    // (at another moment of each syllable)
                    out[key * 12000 + key * 577 % 6000 + at + i] += noise * loud * (-(i as f32) / 240.).exp();
                }
            }
        }
        high(&out)
    }

    #[test]
    fn keys_go_from_under_a_voice() {
        let (voice, keys) = (speech(8), keys(8));
        let both: Vec<f32> = voice.iter().zip(&keys).map(|(a, b)| a + b).collect();
        for strength in [0.8, 1.] {
            let left: Vec<f32> = cleaned(&both, strength).iter().zip(cleaned(&voice, strength)).map(|(a, b)| a - b).collect();
            let change = db(&high(&left)[48000..], &high(&keys)[48000..left.len()]);
            // (RNNoise alone: 6 to 7 dB)
            assert!(change < -12., "strength {strength}: {change} dB");
        }
    }

    #[test]
    fn a_voice_without_keys_stays_as_it_is() {
        // The filter alone, without RNNoise's own opinion of this voice.
        let voice = speech(6);
        let (mut forward, mut backward) = (super::super::spectrum::Forward::new(), super::super::spectrum::Backward::new());
        let mut clicks = super::Clicks::new();
        let mut out = Vec::new();
        for block in voice.as_chunks::<FRAMES>().0 {
            let spectrum = forward.process(&block.map(|x| x * 32768.));
            clicks.process(spectrum, 1.);
            out.extend(backward.process(spectrum).map(|x| x / 32768.));
        }
        let out = out.split_off((super::WAIT + 1) * FRAMES);
        let (out, voice) = (high(&out), high(&voice[..out.len()]));
        let error: Vec<f32> = out.iter().zip(&voice).map(|(a, b)| a - b).collect();
        assert!(db(&error, &voice) < -15., "error {} dB", db(&error, &voice));
    }
}
