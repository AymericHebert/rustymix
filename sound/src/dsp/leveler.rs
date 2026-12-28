//! Smart gain control: brings a voice to the same loudness, however far the mouth is from the microphone. It listens to whole
//! sentences and moves slowly, where the compressor acts on single syllables.
//!
//! Only speech counts. In a pause the gain stays where it is, or it would go up until the room itself is loud.

/// The most it turns up or down, in dB.
const MOST: f32 = 24.;
/// Speech rises at least this far above the noise, in dB.
const ABOVE: f32 = 9.;
/// Nothing below this is speech, in dB.
const FAINT: f32 = -65.;

#[derive(Clone)]
pub struct Leveler {
    /// 10 ms.
    hop: usize,
    count: usize,
    sum: f32,
    /// What the pauses sound like, and speech. In dB.
    noise: f32,
    speech: Option<f32>,
    want: f32,
    gain: f32,
    glide: f32,
}
impl Leveler {
    pub fn new(rate: f64) -> Self {
        let glide = (1. / (0.05 * rate)) as f32;
        Self { hop: (rate / 100.).max(1.) as usize, count: 0, sum: 0., noise: 0., speech: None, want: 1., gain: 1., glide }
    }

    /// The gain for one sample of this `power`. `target` is the loudness in dB, or `None` to go back to no gain. `open` is
    /// whether the noise gate lets the sound through.
    pub fn next(&mut self, power: f32, target: Option<f32>, open: bool) -> f32 {
        match target {
            Some(target) => {
                self.sum += power;
                self.count += 1;
                if self.count >= self.hop {
                    let level = 10. * (self.sum / self.count as f32 + 1e-10).log10();
                    (self.sum, self.count) = (0., 0);
                    self.hear(level, target.clamp(-40., -6.), open);
                }
            }
            None => (self.want, self.speech, self.sum, self.count) = (1., None, 0., 0),
        }
        self.gain += (self.want - self.gain) * self.glide;
        // (it would only ever come close)
        if (self.gain - self.want).abs() < 1e-4 {
            self.gain = self.want;
        }
        self.gain
    }

    fn hear(&mut self, level: f32, target: f32, open: bool) {
        // Every pause shows the noise. Up it follows by 3 dB a second, in case a fan has started.
        self.noise = level.min(self.noise + 0.03);
        if open && level > FAINT && level > self.noise + ABOVE {
            // It starts from what needs no gain. Quicker down than up: too loud is worse than too quiet, and the loud parts of a
            // word are what one hears as its loudness.
            let speech = self.speech.get_or_insert(target);
            *speech += (level - *speech) * if level > *speech { 0.06 } else { 0.008 };
        }
        if let Some(speech) = self.speech {
            self.want = super::gain((target - speech).clamp(-MOST, MOST));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::signals::{db, fan, speech};
    use super::super::{FRAMES, Processor, SAMPLES};
    use crate::{Strip, Voice};

    fn leveled(sound: &[f32], voice: &Voice) -> Vec<f32> {
        let mut p = Processor::default();
        let mut out = Vec::new();
        for block in sound.as_chunks::<FRAMES>().0 {
            let mut pcm: [f32; SAMPLES] = std::array::from_fn(|i| block[i / 2]);
            p.process(&mut pcm, &Strip::default(), Some(voice));
            out.extend(pcm.iter().step_by(2));
        }
        out
    }
    fn on() -> Voice {
        Voice { auto_gain: true, target: -20., ..Voice::default() }
    }
    /// A voice at this level in dB, with a second of nothing in every three.
    fn talk(seconds: usize, level: f32) -> Vec<f32> {
        let voice = speech(seconds);
        let scale = 10f32.powf((level - db(&voice, &[1.])) / 20.);
        voice.iter().enumerate().map(|(i, x)| if i / 48000 % 3 == 2 { 0. } else { x * scale }).collect()
    }

    #[test]
    fn near_and_far_become_as_loud() {
        for level in [-42., -30., -20., -10.] {
            let sound: Vec<f32> = talk(12, level).iter().zip(fan(12, 1.)).map(|(a, b)| a + b * 0.03).collect();
            let out = leveled(&sound, &on());
            assert!(out.iter().all(|x| x.abs() <= 1.));
            let loud = db(&out[9 * 48000..11 * 48000], &[1.]);
            assert!((loud + 20.).abs() < 3., "{level} dB becomes {loud} dB");
        }
    }

    #[test]
    fn a_pause_does_not_turn_the_noise_up() {
        // Five seconds of a voice, then twenty of only the fan.
        let mut sound = fan(25, 1.);
        sound.iter_mut().for_each(|x| *x *= 0.3);
        sound.iter_mut().zip(talk(5, -30.)).for_each(|(a, b)| *a += b);
        let out = leveled(&sound, &on());
        let gain = |s: usize| db(&out[s * 48000..][..48000], &sound[s * 48000..][..48000]);
        assert!((gain(6) - gain(24)).abs() < 0.5, "{} dB, later {} dB", gain(6), gain(24));
        // And with nobody ever speaking it does nothing.
        let quiet = fan(10, 1.);
        assert_eq!(leveled(&quiet, &on()), quiet);
    }

    #[test]
    fn the_volume_stays_the_users() {
        let sound = talk(9, -35.);
        let (full, low) = (leveled(&sound, &on()), leveled(&sound, &Voice { volume: 0.25, ..on() }));
        assert!((db(&low, &full) + 12.04).abs() < 0.01);
        // The gate opens at the same voice, however loud the test is.
        let gate = Voice { gate: true, threshold: -40., ..Voice::default() };
        let (full, low) = (leveled(&sound, &gate), leveled(&sound, &Voice { volume: 0.25, ..gate }));
        assert!((db(&low, &full) + 12.04).abs() < 0.01);
    }
}
