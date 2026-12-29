//! Noise cancellation with a larger network than RNNoise, in the place of it, [`super::steady`] and [`super::clicks`]. The echo
//! attenuation comes after it. It is as late as they are together, so that one can take over from the other at any time.
use super::{Denoiser, FRAMES, echo, spectrum};
use crate::Voice;

pub struct Deep {
    net: Net,
    forward: spectrum::Forward,
    echo: echo::Echo,
    backward: spectrum::Backward,
}
impl Deep {
    /// `None` where it cannot run. RNNoise then does the work, whatever the settings say.
    pub fn new() -> Option<Self> {
        works().then(|| Self {
            net: Net::new(),
            forward: spectrum::Forward::new(),
            echo: echo::Echo::new(),
            backward: spectrum::Backward::new(),
        })
    }
    /// Before it starts again after a rest.
    pub fn forget(&mut self) {
        self.net.reset();
    }
    /// Sound as RNNoise takes it, at the strength of 16-bit numbers.
    pub fn process(&mut self, pcm: &[f32; FRAMES], voice: &Voice) -> [f32; FRAMES] {
        let mut clean = pcm.map(|x| x / 32768. * LOUDER);
        self.net.process(&mut clean, voice.strength.clamp(0., 1.));
        let spectrum = self.forward.process(&clean.map(|x| x * 32768. / LOUDER));
        self.echo.process(spectrum, if voice.echo { voice.echo_amount.clamp(0., 1.) } else { 0. });
        self.backward.process(spectrum)
    }
}

/// It hears the microphone 20 dB louder than it is, because it takes a very quiet voice for noise. It has no upper limit.
const LOUDER: f32 = 10.;

/// Whether this PC can run it fast enough for live sound. The app does not offer it otherwise.
pub fn works() -> bool {
    // (what its quick way of calculating needs; without that it is many times slower)
    #[cfg(target_arch = "x86_64")]
    return is_x86_feature_detected!("avx2") && is_x86_feature_detected!("fma") && is_x86_feature_detected!("f16c");
    #[cfg(not(target_arch = "x86_64"))]
    return false;
}

/// DeepFilterNet3. It takes memory only in `new`.
struct Net(Box<dfn3_rs::Denoiser>);
// (going to frequencies and back for the echo takes the one block that is left)
const _: () = assert!(dfn3_rs::ALGORITHM_DELAY + FRAMES == Denoiser::LATE * FRAMES && dfn3_rs::FRAME_SIZE == FRAMES);
impl Net {
    fn new() -> Self {
        let mut net = dfn3_rs::Denoiser::new();
        // To save work it can silence whatever it guesses to be only noise. It guesses wrong too often, and cuts holes into a voice.
        net.set_thresholds(f32::NEG_INFINITY, f32::INFINITY, f32::INFINITY);
        Self(Box::new(net))
    }
    fn reset(&mut self) {
        self.0.reset();
    }
    fn process(&mut self, pcm: &mut [f32; FRAMES], strength: f32) {
        // It leaves as much of the noise as this many dB turn it down. (100 is the same as all of them.)
        let most = if strength < 0.9999 { -20. * (1. - strength).log10() } else { 100. };
        self.0.set_attenuation_limit_smooth(most, std::time::Duration::from_millis(10));
        self.0.process_frame(pcm);
    }
}

#[cfg(test)]
mod tests {
    use super::super::signals::{db, fan, speech, spoken};
    use super::super::{Denoiser, FRAMES};
    use crate::Voice;

    /// What comes out of one [`Denoiser`] while `voice` gives the settings of every block, moved back in step with the input.
    fn through(sound: &[f32], voice: impl Fn(usize) -> Voice) -> Vec<f32> {
        let mut d = Denoiser::default();
        let mut out = Vec::new();
        for (i, block) in sound.as_chunks::<FRAMES>().0.iter().enumerate() {
            let mut block = *block;
            d.process(&mut block, &voice(i));
            out.extend(block);
        }
        out.split_off(Denoiser::LATE * FRAMES)
    }

    #[test]
    fn taking_over_and_back_is_not_heard() {
        let sound = speech(4);
        // With no strength either way leaves the voice whole, so whatever is missing was lost in between.
        for echo in [false, true] {
            let out = through(&sound, |i| Voice {
                suppression: true,
                strength: 0.,
                deep: i / 40 % 2 == 1,
                echo,
                echo_amount: 0.,
                ..Voice::default()
            });
            let lost: Vec<f32> = out.iter().zip(&sound).map(|(a, b)| a - b).collect();
            assert!(db(&lost, &sound) < -60., "{} dB", db(&lost, &sound));
        }
    }

    #[test]
    fn it_works_only_when_it_is_chosen() {
        if !super::works() {
            return;
        }
        let sound: Vec<f32> = speech(4).iter().zip(fan(4, 1.)).map(|(a, b)| a + b).collect();
        let voice = |suppression, deep| Voice { suppression, strength: 1., deep, echo: true, echo_amount: 0., ..Voice::default() };
        let (deep, usual) = (through(&sound, |_| voice(true, true)), through(&sound, |_| voice(true, false)));
        // How far apart two results are in the last second, next to the sound itself.
        let apart = |a: &[f32], b: &[f32]| {
            let off: Vec<f32> = a[144000..].iter().zip(&b[144000..]).map(|(a, b)| a - b).collect();
            db(&off, &sound[144000..a.len()])
        };
        let far = apart(&deep, &usual);
        assert!(far > -20., "the two sound different: {far} dB");
        assert!(apart(&through(&sound, |_| voice(false, true)), &sound) < -60., "without noise cancellation it rests");
        // A quick change of mind ends where the last choice was.
        let (on, off) = (through(&sound, |i| voice(true, i > 30 || i % 7 == 0)), through(&sound, |i| voice(true, i < 30 && i % 7 == 0)));
        assert!(apart(&on, &deep) < far - 10., "{} dB, {far} dB", apart(&on, &deep));
        assert!(apart(&off, &usual) < far - 10., "{} dB, {far} dB", apart(&off, &usual));
    }

    #[test]
    fn it_takes_noise_out() {
        if !super::works() {
            return;
        }
        let noise = fan(5, 1.);
        for (strength, most) in [(1., -25.), (0.8, -12.)] {
            let out = through(&noise, |_| Voice { suppression: true, strength, deep: true, ..Voice::default() });
            let left = db(&out[96000..], &noise[96000..out.len()]);
            assert!(left < most, "strength {strength}: {left} dB");
        }
    }

    #[test]
    fn a_voice_is_never_taken_for_noise() {
        if !super::works() {
            return;
        }
        // From a loud voice to one that is 40 dB quieter, in a room with a fan 25 dB below it.
        for quieter in [0., 20., 40.] {
            let level = 10f32.powf(-quieter / 20.);
            let voice: Vec<f32> = spoken(8).iter().map(|x| x * level).collect();
            let noise = fan(8, 1.);
            let gain = 10f32.powf((-25. - db(&noise, &voice)) / 20.);
            let sound: Vec<f32> = voice.iter().zip(noise).map(|(a, b)| a + b * gain).collect();
            let out = through(&sound, |_| Voice { suppression: true, strength: 1., deep: true, ..Voice::default() });
            for from in [2, 4, 6] {
                let second = from * 48000..(from + 1) * 48000;
                let change = db(&out[second.clone()], &voice[second]);
                assert!(change.abs() < 2., "{quieter} dB quieter, second {from}: {change} dB");
            }
        }
    }
}
