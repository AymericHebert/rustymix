//! Whether someone speaks: what the noise gate opens for, and what smart gain control listens to. Earshot tells a voice from keys,
//! fans and bumps, however loud they are.

use super::{FRAMES, RATE};
use earshot::{Detector, FRAME_SIZE, SAMPLE_RATE};

/// How sure Earshot has to be that a voice has started, and that it goes on, of 1.
const SURE: f32 = 0.7;
const STAYS: f32 = 0.5;
/// Samples for each one it hears.
const EACH: usize = RATE as usize / SAMPLE_RATE;
const TAPS: usize = 48;
/// A sound that goes on for this many blocks without changing by more than `EVEN` dB is no key.
const LONG: usize = 50;
const EVEN: f32 = 15.;
/// Earshot needs up to 110 ms to be sure of a word, longer than the sound waits. Until then a word starts with this many blocks
/// that are at most `BELOW` times the power of the voice so far (-12 dB). A key is shorter, or not as loud.
const SUDDEN: usize = 4;
const BELOW: f32 = 0.063;
/// How many blocks of a voice tell how loud it is. Before the first it is taken to be at -30 dB.
const USUAL: f32 = 200.;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Heard {
    Voice,
    /// The start of a word, it seems, or a sound without a break: a hum, a whistle, or a fan. Nobody is to be silent because of a
    /// wrong guess, so for the noise gate it is as good as a voice.
    Maybe,
    Other,
}

pub struct Speech {
    ear: Box<Detector>,
    filter: [f32; TAPS],
    past: [f32; TAPS + FRAMES],
    frame: [f32; FRAME_SIZE],
    filled: usize,
    voice: bool,
    /// The power of the voice so far, and for how many blocks it has now been about as loud.
    usual: f32,
    sudden: usize,
    /// How loud each of the last blocks was, in dB.
    levels: [f32; LONG],
    /// How many blocks there were, up to the first `LONG`.
    blocks: usize,
    at: usize,
}
impl Speech {
    pub fn new() -> Self {
        // Nothing above 8 kHz may get through, or it would come back as another sound.
        let (half, keep) = (TAPS as f32 / 2., 7. / 24.);
        let mut filter = std::array::from_fn(|i| {
            let x = std::f32::consts::PI * (i as f32 + 0.5 - half);
            (x * keep).sin() / x * (0.42 + 0.5 * (x / half).cos() + 0.08 * (2. * x / half).cos())
        });
        let sum: f32 = filter.iter().sum();
        filter.iter_mut().for_each(|x| *x /= sum);
        // It takes the first thing it ever hears for a voice, so let that be silence.
        let mut ear = Detector::default_boxed();
        for _ in 0..20 {
            ear.predict(&[0f32; FRAME_SIZE][..]);
        }
        Self {
            ear,
            filter,
            past: [0.; TAPS + FRAMES],
            frame: [0.; FRAME_SIZE],
            filled: 0,
            voice: false,
            usual: 1e-3,
            sudden: 0,
            levels: [0.; LONG],
            blocks: 0,
            at: 0,
        }
    }

    /// Hears the next block, where 1 is full scale.
    pub fn process(&mut self, block: &[f32; FRAMES]) -> Heard {
        self.past.copy_within(FRAMES.., 0);
        self.past[TAPS..].copy_from_slice(block);
        for i in (EACH..=FRAMES).step_by(EACH) {
            self.frame[self.filled] = self.past[i..][..TAPS].iter().zip(&self.filter).map(|(a, b)| a * b).sum();
            self.filled += 1;
            if self.filled == FRAME_SIZE {
                self.filled = 0;
                self.voice = self.ear.predict(&self.frame[..]).as_f32() >= if self.voice { STAYS } else { SURE };
            }
        }
        let power = block.iter().map(|x| x * x).sum::<f32>() / FRAMES as f32;
        if self.voice {
            self.usual += (power - self.usual) / USUAL;
        }
        self.sudden = if power > self.usual * BELOW { self.sudden + 1 } else { 0 };
        self.levels[self.at] = 10. * (power + 1e-10).log10();
        self.at = (self.at + 1) % LONG;
        self.blocks = (self.blocks + 1).min(LONG);
        let (least, most) = self.levels.iter().fold((f32::MAX, f32::MIN), |(a, b), x| (a.min(*x), b.max(*x)));
        if self.voice {
            Heard::Voice
        } else if self.sudden >= SUDDEN || self.blocks == LONG && most - least < EVEN {
            Heard::Maybe
        } else {
            Heard::Other
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::FRAMES;
    use super::super::signals::{db, fan, keys, spoken};
    use super::{Heard, LONG, Speech};

    /// How much of the sound itself, without its pauses, counts as what.
    fn share(sound: &[f32], what: Heard) -> f32 {
        let mut ear = Speech::new();
        let blocks = sound.as_chunks::<FRAMES>().0;
        let heard: Vec<Heard> = blocks.iter().map(|b| ear.process(b)).collect();
        let level = db(sound, &[1.]);
        let loud: Vec<&Heard> = heard.iter().zip(blocks).filter(|(_, b)| db(*b, &[1.]) > level - 20.).map(|(h, _)| h).collect();
        loud.iter().filter(|h| ***h == what).count() as f32 / loud.len() as f32
    }

    #[test]
    fn it_tells_a_voice_from_keys_and_a_fan() {
        let (voice, keys, fan) = (spoken(8), keys(8), fan(8, 1.));
        // (as loud as someone close by, and as someone far away)
        for loud in [1., 0.03] {
            let part = |sound: &[f32], what| share(&sound.iter().map(|x| x * loud).collect::<Vec<_>>(), what);
            assert!(part(&voice, Heard::Voice) > 0.9, "voice x {loud}: {}", part(&voice, Heard::Voice));
            assert!(part(&keys, Heard::Other) > 0.9, "keys x {loud}: {}", part(&keys, Heard::Other));
            assert!(part(&fan, Heard::Voice) < 0.02, "fan x {loud}: {}", part(&fan, Heard::Voice));
        }
        let both: Vec<f32> = voice.iter().zip(keys).map(|(a, b)| a * 0.3 + b).collect();
        assert!(share(&both, Heard::Voice) > 0.9);
    }

    #[test]
    fn a_long_hum_is_not_taken_for_keys() {
        let hum: Vec<f32> = (0..96000).map(|i| 0.1 * (std::f32::consts::TAU * 220. * i as f32 / 48000.).sin()).collect();
        let mut ear = Speech::new();
        let heard: Vec<Heard> = hum.as_chunks::<FRAMES>().0.iter().map(|b| ear.process(b)).collect();
        assert!(heard[LONG..].iter().all(|h| *h != Heard::Other));
    }
}
