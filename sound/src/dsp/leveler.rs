//! Smart gain control: brings a voice to the same loudness, however far the mouth is from the microphone. The first word sets it
//! quickly. From then on it stays where it is, however a sentence rises and falls, until the voice as a whole has become louder
//! or quieter: slowly for a small change, and soon for someone who has leaned back. The compressor is what acts on single syllables.
//!
//! Only speech counts. In a pause the gain stays where it is, or it would go up until the room itself is loud.

/// The most it turns up or down, in dB.
const MOST: f32 = 24.;
/// It never makes the noise in the pauses louder than this, in dB.
const HUSH: f32 = -45.;
/// Speech rises at least this far above the noise, in dB.
const ABOVE: f32 = 9.;
/// Nothing below this is speech, in dB.
const FAINT: f32 = -65.;
/// Speech goes on for longer than this, a key press does not. In steps of 10 ms.
const PRESS: usize = 8;
/// The first speech counts as much as if this much had been heard before it, so that one sound does not decide. In steps of 10 ms.
const DOUBT: f32 = 3.;
/// How much speech it listens to, in steps of 10 ms: for how loud a word is, and for how loud the voice is.
const WORD: f32 = 40.;
const VOICE: f32 = 400.;
/// It finds the voice in this much speech. Then it moves only when it is off by more than `LOOSE` dB, until it is within `CLOSE`,
/// and takes about `SLOW` steps of speech for it.
const START: usize = 300;
const LOOSE: f32 = 3.;
const CLOSE: f32 = 0.5;
const SLOW: f32 = 100.;
/// Words that are this far from how loud the voice was, in dB, for this many steps of speech, mean that the person has moved. Then
/// it listens and moves at these speeds for `HURRY` steps of speech.
const FAR: f32 = 6.;
const AWAY: usize = 120;
const HURRY: usize = 250;
const VOICE_MOVED: f32 = 80.;
const SOON: f32 = 40.;

#[derive(Clone)]
pub struct Leveler {
    /// 10 ms.
    hop: usize,
    count: usize,
    sum: f32,
    /// What the pauses sound like, in dB.
    noise: f32,
    /// The power of the last word, and how loud the voice is, in dB.
    word: f32,
    speech: Option<f32>,
    /// For how long the sound of now has been speech, and how much speech there was in all, without what may be a key.
    lasting: usize,
    heard: usize,
    /// For how long the words have been `FAR` off, and for how much longer it hurries.
    away: usize,
    hurry: usize,
    /// The gain in dB, and whether it is on its way to another.
    lift: f32,
    moving: bool,
    /// The loudness it was last asked for, in dB.
    target: f32,
    want: f32,
    gain: f32,
    glide: f32,
}
impl Leveler {
    pub fn new(rate: f64) -> Self {
        let glide = (1. / (0.05 * rate)) as f32;
        Self { hop: (rate / 100.).max(1.) as usize, count: 0, sum: 0., noise: 0., word: 0., speech: None, lasting: 0, heard: 0, away: 0, hurry: 0, lift: 0., moving: false, target: 0., want: 1., gain: 1., glide }
    }

    /// The gain for one sample of this `power`. `target` is the loudness in dB, or `None` to go back to no gain. `voice` is
    /// whether it is one, and the noise gate lets it through.
    pub fn next(&mut self, power: f32, target: Option<f32>, voice: bool) -> f32 {
        match target {
            Some(target) => {
                self.sum += power;
                self.count += 1;
                if self.count >= self.hop {
                    let level = 10. * (self.sum / self.count as f32 + 1e-10).log10();
                    (self.sum, self.count) = (0., 0);
                    self.hear(level, target.clamp(-40., -6.), voice);
                }
            }
            None => {
                (self.want, self.lift, self.speech, self.lasting, self.heard) = (1., 0., None, 0, 0);
                (self.away, self.hurry, self.sum, self.count) = (0, 0, 0., 0);
            }
        }
        self.gain += (self.want - self.gain) * self.glide;
        // (it would only ever come close)
        if (self.gain - self.want).abs() < 1e-4 {
            self.gain = self.want;
        }
        self.gain
    }

    fn hear(&mut self, level: f32, target: f32, voice: bool) {
        // Every pause shows the noise. In one it soon follows up too, in case a fan has started.
        self.noise = level.min(self.noise + if voice { 0. } else { (level - self.noise) * 0.03 });
        if voice && level > FAINT && level > self.noise + ABOVE {
            self.lasting += 1;
            if self.lasting > PRESS {
                // It starts from what needs no gain. The less it has heard, the more each moment counts.
                let new = 1. / (self.heard as f32 + DOUBT);
                let power = 10f32.powf(level / 10.);
                self.word += (power - self.word) * if self.heard == 0 { 1. } else { new.max(1. / WORD) };
                self.heard = (self.heard + 1).min(1000);
                let word = 10. * self.word.log10();
                self.speech = Some(match self.speech {
                    Some(speech) if self.heard as f32 > WORD => {
                        let off = word - speech;
                        self.away = if off.abs() > FAR { self.away + 1 } else { 0 };
                        self.hurry = if self.away >= AWAY { HURRY } else { self.hurry.saturating_sub(1) };
                        speech + off * new.max(1. / if self.hurry > 0 { VOICE_MOVED } else { VOICE })
                    }
                    _ => word + (target - word) * DOUBT * new,
                });
            }
        } else {
            self.lasting = 0;
        }
        // Another loudness is what the user wants now, however small the step.
        let step = target - std::mem::replace(&mut self.target, target);
        let Some(speech) = self.speech else { return };
        self.lift = (self.lift + step).clamp(-MOST, MOST);
        let most = (HUSH - self.noise).clamp(0., MOST);
        let off = (target - speech).clamp(-MOST, most) - self.lift;
        if self.heard < START {
            self.lift += off;
        } else {
            self.moving = off.abs() > if self.moving { CLOSE } else { LOOSE };
            if self.moving && self.lasting > PRESS {
                self.lift += off / if self.hurry > 0 { SOON } else { SLOW };
            }
        }
        self.want = super::gain(self.lift);
    }
}

#[cfg(test)]
mod tests {
    use super::super::signals::{db, fan, speech, spoken};
    use super::super::{Denoiser, FRAMES, Processor, SAMPLES};
    use crate::{Strip, Voice};

    /// What comes out, moved back in step with the input. `voice` gives the settings of every block.
    fn leveled_with(sound: &[f32], voice: impl Fn(usize) -> Voice) -> Vec<f32> {
        let mut p = Processor::default();
        let mut out = Vec::new();
        let rest = [[0.; FRAMES]; Denoiser::LATE];
        for (n, block) in sound.as_chunks::<FRAMES>().0.iter().chain(&rest).enumerate() {
            let mut pcm: [f32; SAMPLES] = std::array::from_fn(|i| block[i / 2]);
            p.process(&mut pcm, &Strip::default(), Some(&voice(n)));
            out.extend(pcm.iter().step_by(2));
        }
        out.split_off(Denoiser::LATE * FRAMES)
    }
    fn leveled(sound: &[f32], voice: &Voice) -> Vec<f32> {
        leveled_with(sound, |_| voice.clone())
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
    fn it_stays_still_while_a_sentence_rises_and_falls() {
        // The gain of each 10 ms in which someone speaks, from the third second on.
        let gains = |sound: &[f32]| -> Vec<f32> {
            let out = leveled(sound, &on());
            let parts = out.as_chunks::<480>().0.iter().zip(sound.as_chunks::<480>().0).skip(300);
            parts.filter(|(_, b)| db(*b, &[1.]) > -50.).map(|(a, b)| db(a, b)).collect()
        };
        let swing = |g: &[f32]| g.iter().fold(f32::MIN, |m, x| m.max(*x)) - g.iter().fold(f32::MAX, |m, x| m.min(*x));
        // A person, and one who stresses every other word by 6 dB.
        let plain: Vec<f32> = spoken(16).iter().map(|x| x * 0.3).collect();
        let lively: Vec<f32> = plain.iter().enumerate().map(|(i, x)| if i / 19200 % 2 == 0 { x * 2. } else { *x }).collect();
        for sound in [&plain, &lively] {
            assert!(swing(&gains(sound)) < 1., "{} dB", swing(&gains(sound)));
        }
        // It still follows someone who moves away from the microphone or closer to it.
        for (change, name) in [(0.25, "away"), (4., "closer")] {
            let moved: Vec<f32> = plain.iter().chain(&plain).enumerate().map(|(i, x)| if i < 8 * 48000 { *x } else { x * change }).collect();
            let gains = gains(&moved);
            let off = (gains[gains.len() - 1] - gains[0]).abs();
            assert!((off - 12.).abs() < 3.1, "{name}: {off} dB");
        }
    }

    #[test]
    fn it_soon_follows_someone_who_moves() {
        let plain: Vec<f32> = spoken(24).iter().map(|x| x * 0.3).collect();
        for (change, name) in [(0.25, "away"), (4., "closer")] {
            let moved: Vec<f32> = plain.iter().enumerate().map(|(i, x)| if i < 10 * 48000 { *x } else { x * change }).collect();
            let out = leveled(&moved, &on());
            let gain = |s: usize| db(&out[s * 48000..][..48000], &moved[s * 48000..][..48000]);
            // (7 seconds, with the pauses between the sentences)
            let off = [17, 22].map(|s| (gain(s) - gain(9)).abs());
            assert!((off[0] - 12.).abs() < 3.1 && (off[1] - off[0]).abs() < 1., "{name}: {off:?} dB");
        }
    }

    #[test]
    fn it_does_not_make_a_loud_room_louder() {
        // Someone far away, with a fan at -60 dB.
        let sound: Vec<f32> = talk(12, -44.).iter().zip(fan(12, 1.)).map(|(a, b)| a + b * 0.1).collect();
        let out = leveled(&sound, &on());
        let room = db(&out[8 * 48000 + 24000..9 * 48000], &[1.]);
        assert!((-47.0..-43.).contains(&room), "{room} dB");
    }

    #[test]
    fn another_loudness_counts_at_once() {
        let sound: Vec<f32> = spoken(12).iter().map(|x| x * 0.3).collect();
        let out = leveled_with(&sound, |i| Voice { target: if i < 800 + Denoiser::LATE { -30. } else { -28. }, ..on() });
        let parts = out.as_chunks::<FRAMES>().0.iter().zip(sound.as_chunks::<FRAMES>().0).enumerate();
        let gains: Vec<(usize, f32)> = parts.filter(|(_, (_, b))| db(*b, &[1.]) > -50.).map(|(i, (a, b))| (i, db(a, b))).collect();
        let (before, after) = (gains.iter().rfind(|g| g.0 < 800).unwrap().1, gains.iter().find(|g| g.0 > 850).unwrap().1);
        assert!((after - before - 2.).abs() < 0.3, "{before} dB, then {after} dB");
    }

    #[test]
    fn a_key_before_the_first_word_is_no_voice() {
        // One faint press of 60 ms. The quiet noise after it shows the gain.
        let mut sound: Vec<f32> = fan(2, 1.).iter().map(|x| x * 0.003).collect();
        let key = fan(1, 1.);
        sound[24000..26880].iter_mut().zip(&key).for_each(|(a, b)| *a += b * 0.3);
        let out = leveled(&sound, &on());
        let gain = db(&out[48000..], &sound[48000..]);
        assert!(gain.abs() < 0.1, "{gain} dB");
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
        assert!(leveled(&quiet, &on()).iter().zip(&quiet).all(|(a, b)| (a - b).abs() < 1e-6));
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
