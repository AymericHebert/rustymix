//! Sound as frequencies and back, a frame of 10 ms at a time. Forward and back together are one frame late.
use super::FRAMES;
use realfft::num_complex::Complex32;
use realfft::{ComplexToReal, RealFftPlanner, RealToComplex};
use std::sync::Arc;

const SIZE: usize = 2 * FRAMES;
pub const BINS: usize = FRAMES + 1;

fn window() -> Vec<f32> {
    (0..SIZE).map(|i| (std::f32::consts::PI * (i as f32 + 0.5) / SIZE as f32).sin()).collect()
}

pub struct Forward {
    plan: Arc<dyn RealToComplex<f32>>,
    window: Vec<f32>,
    time: Vec<f32>,
    spectrum: Vec<Complex32>,
    scratch: Vec<Complex32>,
    last: [f32; FRAMES],
}
impl Forward {
    pub fn new() -> Self {
        let plan = RealFftPlanner::new().plan_fft_forward(SIZE);
        let scratch = plan.make_scratch_vec();
        Self { plan, window: window(), time: vec![0.; SIZE], spectrum: vec![Complex32::default(); BINS], scratch, last: [0.; FRAMES] }
    }
    pub fn process(&mut self, pcm: &[f32; FRAMES]) -> &mut [Complex32] {
        for i in 0..FRAMES {
            self.time[i] = self.last[i] * self.window[i];
            self.time[i + FRAMES] = pcm[i] * self.window[i + FRAMES];
        }
        self.last = *pcm;
        // (lengths are fixed above, so it cannot fail)
        let _ = self.plan.process_with_scratch(&mut self.time, &mut self.spectrum, &mut self.scratch);
        &mut self.spectrum
    }
}

pub struct Backward {
    plan: Arc<dyn ComplexToReal<f32>>,
    window: Vec<f32>,
    time: Vec<f32>,
    spectrum: Vec<Complex32>,
    scratch: Vec<Complex32>,
    tail: [f32; FRAMES],
}
impl Backward {
    pub fn new() -> Self {
        let plan = RealFftPlanner::new().plan_fft_inverse(SIZE);
        let scratch = plan.make_scratch_vec();
        Self { plan, window: window(), time: vec![0.; SIZE], spectrum: vec![Complex32::default(); BINS], scratch, tail: [0.; FRAMES] }
    }
    pub fn process(&mut self, spectrum: &[Complex32]) -> [f32; FRAMES] {
        self.spectrum.copy_from_slice(spectrum);
        self.spectrum[0].im = 0.;
        self.spectrum[BINS - 1].im = 0.;
        let _ = self.plan.process_with_scratch(&mut self.spectrum, &mut self.time, &mut self.scratch);
        let pcm = std::array::from_fn(|i| self.tail[i] + self.time[i] * self.window[i] / SIZE as f32);
        for i in 0..FRAMES {
            self.tail[i] = self.time[i + FRAMES] * self.window[i + FRAMES] / SIZE as f32;
        }
        pcm
    }
}
