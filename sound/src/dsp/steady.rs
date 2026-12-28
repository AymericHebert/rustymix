//! Takes steady noise (a fan, hiss, hum) out of the microphone ahead of RNNoise, which removes keyboards and voices nearby but
//! can take a hissy fan for a voice and let it through.
//!
//! Speech comes and goes in every frequency; steady noise is what remains in the pauses. So the least power each frequency had
//! over the last two seconds or so is the noise, and each frequency is turned down by how little it rises above that.
use super::spectrum::BINS;
use realfft::num_complex::Complex32;

/// The past is kept as the least power of each of these stretches, so that the oldest can be forgotten.
const STRETCHES: usize = 8;
const STRETCH: usize = 30;
/// The least of a noise's fluctuating power lies below its mean by about this.
const BIAS: f32 = 4.0;
/// Turning noise down by at most 24 dB leaves no gurgling remains.
const FLOOR: f32 = 0.063;

pub struct Steady {
    power: Vec<f32>,
    least: Vec<[f32; STRETCHES]>,
    /// The speech estimated in the last frame, relative to the noise.
    speech: Vec<f32>,
    frame: usize,
}

impl Steady {
    pub fn new() -> Self {
        Self {
            power: vec![0.; BINS],
            least: vec![[f32::MAX; STRETCHES]; BINS],
            speech: vec![0.; BINS],
            frame: 0,
        }
    }

    /// One frame in place.
    pub fn process(&mut self, spectrum: &mut [Complex32]) {
        let stretch = self.frame / STRETCH % STRETCHES;
        let fresh = self.frame.is_multiple_of(STRETCH);
        for (i, x) in spectrum.iter_mut().enumerate() {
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
        self.frame += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dsp::signals::{db, fan, speech};
    use crate::dsp::spectrum::{Backward, Forward};
    use crate::dsp::{FRAMES, Processor, SAMPLES};
    use crate::{Strip, Voice};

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
        // Some 25 dB above the fan.
        let voice = speech(6);
        let (mut forward, mut backward) = (Forward::new(), Backward::new());
        let mut steady = Steady::new();
        let mut out = Vec::new();
        for (voice, fan) in voice.as_chunks::<FRAMES>().0.iter().zip(fan(6, 1.).as_chunks::<FRAMES>().0) {
            let spectrum = forward.process(&std::array::from_fn(|i| (voice[i] + fan[i]) * 32768.));
            steady.process(spectrum);
            out.extend(backward.process(spectrum).map(|x| x / 32768.));
        }
        let (out, voice) = (&out[FRAMES * 201..], &voice[FRAMES * 200..voice.len() - FRAMES]);
        let error: Vec<f32> = out.iter().zip(voice).map(|(a, b)| a - b).collect();
        assert!(db(out, voice).abs() < 1., "level {} dB", db(out, voice));
        assert!(db(&error, voice) < -12., "error {} dB", db(&error, voice));
    }
}
