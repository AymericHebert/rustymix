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
        let mut clean = pcm.map(|x| x / 32768.);
        self.net.process(&mut clean, voice.strength.clamp(0., 1.));
        let spectrum = self.forward.process(&clean.map(|x| x * 32768.));
        self.echo.process(spectrum, if voice.echo { voice.echo_amount.clamp(0., 1.) } else { 0. });
        self.backward.process(spectrum)
    }
}

/// Whether this PC can run it. The app does not offer it otherwise.
pub fn works() -> bool {
    Net::WORKS
}

/// Holds the place of DeepFilterNet, which is not in yet: as late as that, and so quiet at full strength that a test hears which
/// of the two ways is at work. Nothing but the tests runs it.
struct Net {
    past: [[f32; FRAMES]; Net::LATE],
    frame: usize,
}
impl Net {
    const WORKS: bool = cfg!(test);
    /// In blocks. (Going to frequencies and back for the echo takes one more.)
    const LATE: usize = Denoiser::LATE - 1;

    fn new() -> Self {
        Self { past: [[0.; FRAMES]; Net::LATE], frame: 0 }
    }
    fn reset(&mut self) {
        *self = Self::new();
    }
    fn process(&mut self, pcm: &mut [f32; FRAMES], strength: f32) {
        std::mem::swap(pcm, &mut self.past[self.frame]);
        self.frame = (self.frame + 1) % Net::LATE;
        pcm.iter_mut().for_each(|x| *x *= 1. - strength);
    }
}

#[cfg(test)]
mod tests {
    use super::super::signals::{db, speech};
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
        let sound = speech(3);
        let voice = |suppression, deep| Voice { suppression, strength: 1., deep, echo: true, echo_amount: 0., ..Voice::default() };
        let level = |out: &[f32]| db(&out[48000..], &sound[48000..out.len()]);
        // (what stands in for the network leaves nothing over)
        assert!(level(&through(&sound, |_| voice(true, true))) < -60.);
        assert!(level(&through(&sound, |_| voice(true, false))) > -20.);
        assert!(level(&through(&sound, |_| voice(false, true))).abs() < 0.1, "without noise cancellation it rests");
        // A quick change of mind ends where the last choice was.
        assert!(level(&through(&sound, |i| voice(true, i > 30 || i % 7 == 0))) < -60.);
        assert!(level(&through(&sound, |i| voice(true, i < 30 && i % 7 == 0))) > -20.);
    }
}
