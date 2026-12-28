//! Turns down the echo of the room: what the walls send back after the voice itself.
//!
//! In a room every frequency dies away at a steady pace. So the echo now is about as strong as the sound of 50 ms ago, less what
//! a common room takes in that time, and each frequency is turned down by how little it rises above that. It can only ever turn
//! down, so a wrong guess about the room makes it do less or a little more, and nothing worse.
//!
//! This is not for the sound of loudspeakers in the microphone: that is as fresh as the voice, and nothing here knows what they play.
use super::spectrum::BINS;
use realfft::num_complex::Complex32;

/// How many frames of 10 ms later sound counts as echo. What comes back sooner makes a voice fuller.
const LATE: usize = 5;
/// What is left of a sound's power after that time, in a room where it takes half a second to fall by 60 dB.
const LEFT: f32 = 0.25;
/// Turning echo down by at most 20 dB keeps the end of a word from being cut off.
const FLOOR: f32 = 0.1;

pub struct Echo {
    power: Vec<f32>,
    past: [Vec<f32>; LATE],
    /// The voice estimated in the last frame, relative to the echo.
    voice: Vec<f32>,
    frame: usize,
}
impl Echo {
    pub fn new() -> Self {
        Self { power: vec![0.; BINS], past: std::array::from_fn(|_| vec![0.; BINS]), voice: vec![0.; BINS], frame: 0 }
    }
    /// `amount` is 0..=1. With 0 it only listens.
    pub fn process(&mut self, spectrum: &mut [Complex32], amount: f32) {
        let past = &mut self.past[self.frame % LATE];
        for (i, x) in spectrum.iter_mut().enumerate() {
            let now = x.norm_sqr();
            let echo = LEFT * past[i] + 1e-9;
            self.power[i] = 0.6 * self.power[i] + 0.4 * now;
            past[i] = self.power[i];
            let over = (now / echo - 1.).clamp(0., 1e4);
            let ratio = 0.8 * self.voice[i] + 0.2 * over;
            let gain = (ratio / (1. + ratio)).max(FLOOR);
            self.voice[i] = (gain * gain * now / echo).min(1e4);
            *x *= 1. - amount * (1. - gain);
        }
        self.frame += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::super::signals::{db, speech};
    use super::super::{Denoiser, FRAMES};
    use crate::Voice;

    /// The sound after a [`Denoiser`] that only takes echo out, moved back in step with the input.
    fn without_echo(sound: &[f32], amount: f32) -> Vec<f32> {
        let voice = Voice { echo: true, echo_amount: amount, ..Voice::default() };
        let mut d = Denoiser::default();
        let mut out = Vec::new();
        for block in sound.as_chunks::<FRAMES>().0 {
            let mut block = *block;
            d.process(&mut block, &voice);
            out.extend(block);
        }
        out.split_off(Denoiser::LATE * FRAMES)
    }
    /// `sound` in a room where it takes `seconds` to fall by 60 dB, with as much echo as voice.
    fn room(sound: &[f32], seconds: f32) -> Vec<f32> {
        // Four combs and two all-passes, as Schroeder made rooms.
        let mut echo = vec![0f32; sound.len()];
        for delay in [1427, 1783, 1931, 2137] {
            let keep = 10f32.powf(-3. * delay as f32 / 48000. / seconds);
            let mut line = vec![0f32; sound.len()];
            for i in delay..sound.len() {
                line[i] = sound[i - delay] + keep * line[i - delay];
                echo[i] += line[i];
            }
        }
        for delay in [241, 83] {
            let mut out = vec![0f32; echo.len()];
            for i in 0..echo.len() {
                let (x, y) = if i < delay { (0., 0.) } else { (echo[i - delay], out[i - delay]) };
                out[i] = -0.7 * echo[i] + x + 0.7 * y;
            }
            echo = out;
        }
        let level = 10f32.powf(-db(&echo, sound) / 20.);
        sound.iter().zip(&echo).map(|(a, b)| a + b * level).collect()
    }
    /// Words of a second, with a second of nothing between them.
    fn words() -> Vec<f32> {
        speech(8).iter().enumerate().map(|(i, x)| if i / 48000 % 2 == 0 { *x } else { 0. }).collect()
    }

    #[test]
    fn a_room_gets_quieter_between_words() {
        let words = words();
        for (seconds, least) in [(0.3, 10.), (0.5, 8.), (0.8, 5.)] {
            let heard = room(&words, seconds);
            let out = without_echo(&heard, 1.);
            // From 100 to 300 ms after each word.
            let after = |s: &[f32]| [1, 3, 5].iter().flat_map(|w| s[w * 48000 + 4800..][..9600].to_vec()).collect::<Vec<_>>();
            let change = db(&after(&out), &after(&heard));
            assert!(change < -least, "{seconds} s: {change} dB");
        }
    }

    #[test]
    fn a_voice_without_echo_stays_as_it_is() {
        let words = words();
        let out = without_echo(&words, 1.);
        let words = &words[..out.len()];
        let error: Vec<f32> = out.iter().zip(words).map(|(a, b)| a - b).collect();
        assert!(db(&out, words) > -1.5, "level {} dB", db(&out, words));
        assert!(db(&error, words) < -10., "error {} dB", db(&error, words));
        let out = without_echo(words, 0.);
        let error: Vec<f32> = out.iter().zip(words).map(|(a, b)| a - b).collect();
        assert!(db(&error, words) < -100., "with nothing to do: {} dB", db(&error, words));
    }
}
