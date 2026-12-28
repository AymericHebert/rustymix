//! Smart gain control: brings a voice to the same loudness, however far the mouth is from the microphone. It listens to whole
//! sentences and moves slowly, where the compressor acts on single syllables. Only the first word sets it quickly.
//!
//! Only speech counts. In a pause the gain stays where it is, or it would go up until the room itself is loud.

/// The most it turns up or down, in dB.
const MOST: f32 = 24.;
/// Speech rises at least this far above the noise, in dB.
const ABOVE: f32 = 9.;
/// Nothing below this is speech, in dB.
const FAINT: f32 = -65.;
/// Speech goes on for longer than this, a key press does not. In steps of 10 ms.
const PRESS: usize = 8;
/// The first speech counts as much as if this much had been heard before it, so that one sound does not decide. In steps of 10 ms.
const DOUBT: f32 = 6.;

#[derive(Clone)]
pub struct Leveler {
    /// 10 ms.
    hop: usize,
    count: usize,
    sum: f32,
    /// What the pauses sound like, and speech. In dB.
    noise: f32,
    speech: Option<f32>,
    /// For how long the sound of now has been speech, and how much speech there was in all, without what may be a key.
    lasting: usize,
    heard: usize,
    want: f32,
    gain: f32,
    glide: f32,
}
impl Leveler {
    pub fn new(rate: f64) -> Self {
        let glide = (1. / (0.05 * rate)) as f32;
        Self { hop: (rate / 100.).max(1.) as usize, count: 0, sum: 0., noise: 0., speech: None, lasting: 0, heard: 0, want: 1., gain: 1., glide }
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
            None => (self.want, self.speech, self.lasting, self.heard, self.sum, self.count) = (1., None, 0, 0, 0., 0),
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
            self.lasting += 1;
            // It starts from what needs no gain, and finds the voice within the first word: the less it has heard, the more each
            // moment counts.
            let speech = self.speech.get_or_insert(target);
            let new = if self.lasting > PRESS { 1. / (self.heard as f32 + DOUBT) } else { 0. };
            self.heard = (self.heard + (self.lasting > PRESS) as usize).min(1000);
            // After that quicker down than up: too loud is worse than too quiet, and the loud parts of a word are what one hears as
            // its loudness.
            *speech += (level - *speech) * if level > *speech { 0.06f32 } else { 0.008 }.max(new);
        } else {
            self.lasting = 0;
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
    fn the_first_word_is_as_loud_as_the_rest() {
        for level in [-42., -30.] {
            let sound = talk(12, level);
            let out = leveled(&sound, &on());
            // One syllable after the other, and a second much later.
            let gain = |from: usize, to: usize| db(&out[from..to], &sound[from..to]);
            let first: [f32; 6] = std::array::from_fn(|i| gain(i * 12000, (i + 1) * 12000));
            let later = gain(9 * 48000, 10 * 48000);
            // (half a second is a short word)
            assert!(first[2..].iter().all(|x| (x - later).abs() < 4.), "{level} dB: {first:.1?} dB, later {later:.1} dB");
        }
    }

    #[test]
    fn a_key_before_the_first_word_is_no_voice() {
        // One faint press of 60 ms. The quiet noise after it shows the gain.
        let mut sound: Vec<f32> = fan(2, 1.).iter().map(|x| x * 0.003).collect();
        let key = fan(1, 1.);
        sound[24000..26880].iter_mut().zip(&key).for_each(|(a, b)| *a += b * 0.3);
        let out = leveled(&sound, &on());
        let gain = db(&out[48000..], &sound[48000..]);
        assert!(gain > 0. && gain < 3., "{gain} dB");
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
