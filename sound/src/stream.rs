//! [`crate::Settings`] applied to a live stream of any rate, layout and buffer size, on a thread that must never wait.
//! [`Stream`] belongs to that thread: it takes no lock and neither allocates nor frees. [`Control`] belongs to any other.
use crate::dsp::{Denoiser, FRAMES, MAX_CHANNELS, RATE, Shaper};
use crate::{Settings, Voice};
use std::collections::VecDeque;
use std::ptr::null_mut;
use std::sync::Arc;
use std::sync::atomic::{AtomicPtr, Ordering};

/// Settings, with what they need that takes memory.
struct Program {
    settings: Settings,
    cleaner: Option<Box<Cleaner>>,
}

#[derive(Default)]
struct Mailbox {
    next: AtomicPtr<Program>,
    /// Handed back by the stream, for the other side to free.
    spent: AtomicPtr<Program>,
}
fn take(slot: &AtomicPtr<Program>) -> Option<Box<Program>> {
    let p = slot.swap(null_mut(), Ordering::AcqRel);
    // SAFETY: whoever swaps a pointer out of a slot owns it, and every one came from `Box::into_raw`.
    (!p.is_null()).then(|| unsafe { Box::from_raw(p) })
}
impl Drop for Mailbox {
    fn drop(&mut self) {
        take(&self.next);
        take(&self.spent);
    }
}

pub struct Control {
    mail: Arc<Mailbox>,
    rate: u32,
    frames: usize,
    cleaning: bool,
}
impl Control {
    pub fn set(&mut self, settings: Settings) {
        take(&self.mail.spent);
        let unread = take(&self.mail.next).and_then(|p| p.cleaner);
        // The stream moves a cleaner it already has over to the new settings.
        let cleaner = settings
            .listens()
            .then(|| if self.cleaning { unread } else { Cleaner::new(self.rate, self.frames).map(Box::new) })
            .flatten();
        self.cleaning = settings.listens();
        let old = self.mail.next.swap(Box::into_raw(Box::new(Program { settings, cleaner })), Ordering::AcqRel);
        debug_assert!(old.is_null());
    }
}

pub struct Stream {
    mail: Arc<Mailbox>,
    now: Box<Program>,
    shaper: Shaper,
    /// The settings being left, playing on until the new ones have taken over.
    old: Option<(Box<Program>, Shaper)>,
    /// How many frames until the new settings are heard fully. They fade in over the last [`Stream::fade`] of them.
    left: usize,
    spare: Vec<f32>,
    rate: u32,
    channels: usize,
    /// Frames of silence since the last sound.
    silence: usize,
}

/// `frames` is the most that will ever be asked for at once. `None` for a layout that cannot be processed.
pub fn open(rate: u32, channels: usize, frames: usize) -> Option<(Stream, Control)> {
    if rate == 0 || !(1..=MAX_CHANNELS).contains(&channels) {
        return None;
    }
    let mail = Arc::new(Mailbox::default());
    let stream = Stream {
        mail: mail.clone(),
        now: Box::new(Program { settings: Settings::default(), cleaner: None }),
        shaper: Shaper::new(rate as f64, channels),
        old: None,
        left: 0,
        spare: vec![0.; frames * channels],
        rate,
        channels,
        silence: 0,
    };
    Some((stream, Control { mail, rate, frames, cleaning: false }))
}

impl Stream {
    fn fade(&self) -> usize {
        self.rate as usize / 100
    }

    /// Processes interleaved sound in place. `silent` promises that it is all zeros. Gives whether there is now sound in it.
    pub fn process(&mut self, pcm: &mut [f32], silent: bool) -> bool {
        // (more than was promised cannot be faded: `spare` is too small)
        if pcm.len() > self.spare.len() {
            return !silent;
        }
        if self.old.is_none() && self.mail.spent.load(Ordering::Acquire).is_null() {
            self.turn();
        }
        let frames = pcm.len() / self.channels;
        self.silence = if silent { self.silence.saturating_add(frames) } else { 0 };
        // Let what is on its way out finish, then rest.
        if self.old.is_none() && (!self.now.settings.changes() || self.silence > self.rate as usize) {
            return !silent;
        }
        let (spare, fade) = (&mut self.spare[..pcm.len()], self.rate as usize / 100);
        let Program { settings, cleaner } = &mut *self.now;
        if let Some((old, shaper)) = &mut self.old {
            // Both use the one cleaner if they can, but its strength is the new one's.
            if old.settings.listens() && old.cleaner.is_none() {
                clean(settings, cleaner, pcm, self.channels);
                spare.copy_from_slice(pcm);
            } else {
                spare.copy_from_slice(pcm);
                clean(settings, cleaner, pcm, self.channels);
                clean(&old.settings, &mut old.cleaner, spare, self.channels);
            }
            shape(&old.settings, shaper, spare, old.cleaner.as_deref().or(cleaner.as_deref()));
        } else {
            clean(settings, cleaner, pcm, self.channels);
        }
        shape(settings, &mut self.shaper, pcm, cleaner.as_deref());
        if self.old.is_some() {
            for (new, old) in pcm.chunks_exact_mut(self.channels).zip(spare.chunks_exact(self.channels)) {
                let t = 1. - (self.left as f32 / fade as f32).min(1.);
                for (new, old) in new.iter_mut().zip(old) {
                    *new = old + (*new - old) * t;
                }
                self.left = self.left.saturating_sub(1);
            }
        }
        if self.left == 0
            && let Some((old, _)) = self.old.take()
        {
            self.mail.spent.store(Box::into_raw(old), Ordering::Release);
        }
        true
    }

    /// Takes new settings, if there are any.
    fn turn(&mut self) {
        let Some(mut next) = take(&self.mail.next) else { return };
        // A cleaner starts with silence: let it catch up unheard.
        let warm = if next.cleaner.is_some() { (Denoiser::LATE + 1) * self.fade() } else { 0 };
        if next.settings.listens() && next.cleaner.is_none() {
            next.cleaner = self.now.cleaner.take();
        }
        if !self.now.settings.changes() {
            // Nothing to keep playing but the plain sound, and no history worth carrying over.
            self.shaper = Shaper::new(self.rate as f64, self.channels);
        }
        let old = std::mem::replace(&mut self.now, next);
        self.left = warm + self.fade();
        self.old = Some((old, self.shaper.clone()));
    }
}

fn clean(settings: &Settings, cleaner: &mut Option<Box<Cleaner>>, pcm: &mut [f32], channels: usize) {
    if let (Some(v), Some(cleaner)) = (settings.voice.as_ref().filter(|v| v.listens()), cleaner) {
        cleaner.process(pcm, channels, v);
    }
}
fn shape(settings: &Settings, shaper: &mut Shaper, pcm: &mut [f32], cleaner: Option<&Cleaner>) {
    if settings.changes() {
        shaper.process(pcm, &settings.strip, settings.voice.as_ref(), cleaner.map(|c| c.denoiser.heard()));
    }
}

/// The [`Denoiser`] for a stream that is not in blocks of 10 ms at 48 kHz.
struct Cleaner {
    denoiser: Denoiser,
    /// To 48 kHz and back. `None` if it is that already.
    rates: Option<(Resampler, Resampler)>,
    waiting: VecDeque<f32>,
    done: VecDeque<f32>,
}
impl Cleaner {
    fn new(rate: u32, frames: usize) -> Option<Self> {
        let rates = if rate as f64 == RATE {
            None
        } else {
            Some((Resampler::new(rate, RATE as u32)?, Resampler::new(RATE as u32, rate)?))
        };
        let most = |r: f64| (frames as f64 * r).ceil() as usize + 4 * FRAMES;
        Some(Self {
            denoiser: Denoiser::default(),
            rates,
            waiting: VecDeque::with_capacity(most(RATE / rate as f64)),
            done: VecDeque::with_capacity(2 * most((rate as f64 / RATE).max(1.))),
        })
    }

    fn process(&mut self, pcm: &mut [f32], channels: usize, voice: &Voice) {
        for frame in pcm.chunks_exact(channels) {
            let x = frame.iter().sum::<f32>() / channels as f32;
            match &mut self.rates {
                Some((up, _)) => up.push(x, |x| self.waiting.push_back(x)),
                None => self.waiting.push_back(x),
            }
        }
        while self.waiting.len() >= FRAMES {
            let mut block = [0.; FRAMES];
            for (x, waiting) in block.iter_mut().zip(self.waiting.drain(..FRAMES)) {
                *x = waiting
            }
            self.denoiser.process(&mut block, voice);
            for x in block {
                match &mut self.rates {
                    Some((_, down)) => down.push(x, |x| self.done.push_back(x)),
                    None => self.done.push_back(x),
                }
            }
        }
        // Whatever is short at the start is made up with silence, and with that there is always enough from then on.
        let frames = pcm.len() / channels;
        let short = frames.saturating_sub(self.done.len());
        for (i, frame) in pcm.chunks_exact_mut(channels).enumerate() {
            frame.fill(if i < short { 0. } else { self.done.pop_front().unwrap_or(0.) });
        }
    }
}

/// Changes the sample rate by the ratio of two whole numbers, with a windowed sinc.
struct Resampler {
    up: usize,
    down: usize,
    taps: usize,
    /// `up` filters of `taps` each, one for every place an output sample can fall between two input samples.
    table: Vec<f32>,
    past: Vec<f32>,
    phase: usize,
}
impl Resampler {
    fn new(from: u32, to: u32) -> Option<Self> {
        let (mut a, mut b) = (from, to);
        while b != 0 {
            (a, b) = (b, a % b);
        }
        let (up, down) = ((to / a) as usize, (from / a) as usize);
        // All the usual rates are far below this. Others would need a huge table.
        if up > 640 || down > 640 {
            return None;
        }
        let keep = 0.92 * (up as f64 / down as f64).min(1.);
        let half = (16. / keep).ceil();
        let taps = 2 * half as usize;
        let mut table = Vec::with_capacity(up * taps);
        for p in 0..up {
            let row = (0..taps).map(|k| {
                let d = k as f64 - half + p as f64 / up as f64;
                let x = std::f64::consts::PI * d;
                let sinc = if d == 0. { 1. } else { (x * keep).sin() / (x * keep) };
                let w = x / half;
                sinc * (0.42 + 0.5 * w.cos() + 0.08 * (2. * w).cos())
            });
            let row: Vec<f64> = row.collect();
            let sum: f64 = row.iter().sum();
            table.extend(row.iter().map(|x| (x / sum) as f32));
        }
        Some(Self { up, down, taps, table, past: vec![0.; taps], phase: 0 })
    }
    fn push(&mut self, x: f32, mut out: impl FnMut(f32)) {
        self.past.copy_within(..self.taps - 1, 1);
        self.past[0] = x;
        while self.phase < self.up {
            let row = &self.table[self.phase * self.taps..][..self.taps];
            out(row.iter().zip(&self.past).map(|(a, b)| a * b).sum());
            self.phase += self.down;
        }
        self.phase -= self.up;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Strip;
    use std::alloc::{GlobalAlloc, Layout, System};
    use std::cell::Cell;
    use std::f32::consts::TAU;

    thread_local!(static ALLOCATIONS: Cell<usize> = const { Cell::new(0) });
    struct Counting;
    unsafe impl GlobalAlloc for Counting {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            let _ = ALLOCATIONS.try_with(|n| n.set(n.get() + 1));
            unsafe { System.alloc(layout) }
        }
        unsafe fn dealloc(&self, p: *mut u8, layout: Layout) {
            let _ = ALLOCATIONS.try_with(|n| n.set(n.get() + 1));
            unsafe { System.dealloc(p, layout) }
        }
    }
    #[global_allocator]
    static COUNTING: Counting = Counting;

    /// Plays `sound` through in uneven buffers and counts what the audio thread allocated or freed.
    fn play(stream: &mut Stream, sound: &mut [f32], channels: usize, most: usize) -> usize {
        let (mut at, mut n) = (0, 0);
        let before = ALLOCATIONS.get();
        while at < sound.len() {
            let len = ([most, most / 3, most / 2 + 1][n % 3] * channels).min(sound.len() - at);
            stream.process(&mut sound[at..at + len], false);
            (at, n) = (at + len, n + 1);
        }
        ALLOCATIONS.get() - before
    }
    fn tone(hz: f32, rate: u32, channels: usize, seconds: f32) -> Vec<f32> {
        let n = (rate as f32 * seconds) as usize * channels;
        (0..n).map(|i| 0.2 * (TAU * hz * (i / channels) as f32 / rate as f32).sin()).collect()
    }
    fn rms(s: &[f32]) -> f32 {
        (s.iter().map(|x| x * x).sum::<f32>() / s.len() as f32).sqrt()
    }
    fn db(after: &[f32], before: &[f32]) -> f32 {
        20. * (rms(after) / rms(before)).log10()
    }
    fn eq(gain: f32) -> Settings {
        let mut strip = Strip::default();
        strip.eq.bands[5].db = gain;
        Settings { strip, voice: None }
    }

    #[test]
    fn the_same_eq_on_every_device() {
        for (rate, channels) in [(16000, 1), (44100, 2), (48000, 8), (96000, 6), (192000, 2)] {
            let (mut stream, mut control) = open(rate, channels, rate as usize / 100).unwrap();
            let dry = tone(1000., rate, channels, 1.);
            let mut wet = dry.clone();
            play(&mut stream, &mut wet, channels, rate as usize / 100);
            assert_eq!(wet, dry, "untouched without settings");
            control.set(eq(-9.));
            let late = wet.len() / 2;
            assert_eq!(play(&mut stream, &mut wet, channels, rate as usize / 100), 0);
            let change = db(&wet[late..], &dry[late..]);
            assert!((change + 9.).abs() < 0.05, "{rate} Hz × {channels}: {change} dB");
        }
        assert!(open(48000, 9, 480).is_none() && open(0, 2, 480).is_none());
    }

    #[test]
    fn a_change_is_heard_without_a_click() {
        let (mut stream, mut control) = open(48000, 2, 480).unwrap();
        let mut sound = tone(200., 48000, 2, 2.);
        for (i, part) in sound.chunks_mut(960 * 10).enumerate() {
            control.set(if i % 4 == 0 { Settings::default() } else { eq([12., -20., 5.][i % 3]) });
            assert_eq!(play(&mut stream, part, 2, 480), 0);
        }
        let steepest = sound.windows(3).fold(0f32, |m, w| m.max((w[2] - w[0]).abs()));
        // The tone itself moves by 0.0052 from one sample to the next.
        assert!(steepest < 0.0085, "a step of {steepest}");
    }

    #[test]
    fn rates_there_and_back() {
        for rate in [8000, 16000, 24000, 32000, 44100, 96000, 192000] {
            let hz = 0.3 * (rate as f32).min(48000.);
            let (mut up, mut down) = (Resampler::new(rate, 48000).unwrap(), Resampler::new(48000, rate).unwrap());
            let sound = tone(hz, rate, 1, 0.5);
            let mut out = Vec::new();
            sound.iter().for_each(|x| up.push(*x, |x| down.push(x, |x| out.push(x))));
            assert!(out.len().abs_diff(sound.len()) < 100, "{rate}: {} for {}", out.len(), sound.len());
            let half = out.len() / 2;
            let change = db(&out[half..], &sound[..half]);
            assert!(change.abs() < 0.1, "{rate}: {change} dB");
        }
        assert!(Resampler::new(47999, 48000).is_none());
    }

    #[test]
    fn noise_goes_from_any_microphone() {
        let voice = Voice { suppression: true, strength: 1., ..Voice::default() };
        let on = Settings { strip: Strip::default(), voice: Some(voice) };
        // RNNoise's Fourier transform plans itself once on every thread.
        Denoiser::default().process(&mut [0.; FRAMES], on.voice.as_ref().unwrap());
        let rates = [(16000, 1, 160), (44100, 2, 441), (48000, 1, 480), (48000, 2, 128), (96000, 2, 960)];
        for (deep, (rate, channels, most)) in [false, true].into_iter().flat_map(|deep| rates.map(|r| (deep, r))) {
            let mut on = on.clone();
            on.voice.as_mut().unwrap().deep = deep;
            let mut seed = 88172645463325252u64;
            let noise = (0..rate as usize * 5).flat_map(|_| {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                let x = 0.01 * ((seed >> 40) as f32 / (1 << 23) as f32 - 1.);
                std::iter::repeat_n(x, channels)
            });
            let noise: Vec<f32> = noise.collect();
            let mut out = noise.clone();
            let (mut stream, mut control) = open(rate, channels, most).unwrap();
            control.set(on.clone());
            assert_eq!(play(&mut stream, &mut out, channels, most), 0, "{rate} Hz allocates");
            let late = out.len() * 4 / 5;
            let left = db(&out[late..], &noise[late..]);
            assert!(left < -18., "{rate} Hz: {left} dB");
            // Once the stream is up nothing may drop out: with no strength the sound comes through whole, only later.
            let mut plain = on.clone();
            plain.voice.as_mut().unwrap().strength = 0.;
            control.set(plain.clone());
            let sound = tone(440., rate, channels, 2.);
            let mut out = sound.clone();
            assert_eq!(play(&mut stream, &mut out, channels, most), 0);
            let late = out.len() / 2;
            assert!(db(&out[late..], &sound[late..]).abs() < 0.05, "{rate} Hz drops sound");
        }
    }

    #[test]
    fn the_gate_knows_a_voice_at_any_rate() {
        use crate::dsp::signals::{keys, spoken};
        let gate = Settings { strip: Strip::default(), voice: Some(Voice { gate: true, threshold: -50., ..Voice::default() }) };
        // (the last one cannot be brought to 48 kHz: there only the loudness counts)
        for (rate, channels, most) in [(16000, 1, 160), (44100, 2, 441), (48000, 2, 128), (47999, 1, 480)] {
            let through = |sound: Vec<f32>| {
                let at = |i: usize| sound[(i as f64 * 48000. / rate as f64) as usize];
                let sound: Vec<f32> = (0..rate as usize * 4).flat_map(|i| std::iter::repeat_n(at(i), channels)).collect();
                let mut out = sound.clone();
                let (mut stream, mut control) = open(rate, channels, most).unwrap();
                control.set(gate.clone());
                assert_eq!(play(&mut stream, &mut out, channels, most), 0, "{rate} Hz allocates");
                // (after the moment in which the gate takes over)
                let from = rate as usize / 5 * channels;
                db(&out[from..], &sound[from..])
            };
            assert!(through(spoken(4)).abs() < 1., "{rate} Hz: {} dB", through(spoken(4)));
            let keys = through(keys(4));
            assert!(if rate == 47999 { keys > -3. } else { keys < -60. }, "{rate} Hz: {keys} dB");
        }
    }

    #[test]
    fn noise_cancellation_starts_and_stops_without_a_gap() {
        let (mut stream, mut control) = open(48000, 1, 480).unwrap();
        let voice = |suppression| Voice { suppression, strength: 0., ..Voice::default() };
        let mut sound = tone(200., 48000, 1, 1.);
        for (i, part) in sound.chunks_mut(4800).enumerate() {
            control.set(Settings { strip: Strip::default(), voice: Some(voice(i % 2 == 1)) });
            part.chunks_mut(480).for_each(|p| assert!(stream.process(p, false) || i == 0));
        }
        // No 5 ms, a whole turn of the tone, may be quieter than it was. (Fading to a copy 40 ms late is in step at 200 Hz.)
        let least = sound.as_chunks::<240>().0.iter().map(|c| rms(c)).fold(f32::MAX, f32::min);
        assert!(least > 0.13, "falls to {least}");
    }

    #[test]
    fn a_change_lets_no_uncleaned_sound_through() {
        let (mut stream, mut control) = open(48000, 1, 480).unwrap();
        // Turning everything a voice has, with the noise cancellation, the echo or both on. (Whatever comes past them is 40 ms
        // early, which is half a turn at 212.5 Hz, and would take the tone away for a moment.)
        let voice = |i: usize| Voice {
            suppression: [true, false, true][i % 3],
            echo: [false, true, true][i % 3],
            strength: 0.,
            echo_amount: 0.,
            deep: i % 2 == 1,
            ratio: i as f32,
            ..Voice::default()
        };
        let mut sound = tone(212.5, 48000, 1, 1.);
        for (i, part) in sound.chunks_mut(4800).enumerate() {
            control.set(Settings { strip: Strip::default(), voice: Some(voice(i)) });
            assert_eq!(play(&mut stream, part, 1, 480), 0);
        }
        let least = sound[4800..].chunks(960).map(rms).fold(f32::MAX, f32::min);
        assert!(least > 0.13, "falls to {least}");
    }

    #[test]
    fn silence_ends_the_work_after_the_tail() {
        let (mut stream, mut control) = open(48000, 2, 480).unwrap();
        control.set(eq(6.));
        play(&mut stream, &mut tone(100., 48000, 2, 0.1), 2, 480);
        let mut quiet = [0.; 960];
        assert!(stream.process(&mut quiet, true));
        assert!(rms(&quiet) > 0., "the filters ring on");
        let busy = (0..200).filter(|_| stream.process(&mut [0.; 960], true)).count();
        assert!((90..110).contains(&busy), "{busy}");
    }

    #[test]
    fn unread_settings_are_replaced_and_freed() {
        let (mut stream, mut control) = open(48000, 1, 480).unwrap();
        let voice = |suppression| Settings { strip: Strip::default(), voice: Some(Voice { suppression, ..Voice::default() }) };
        for on in [true, true, false, true, true] {
            control.set(voice(on));
        }
        play(&mut stream, &mut tone(100., 48000, 1, 0.1), 1, 480);
        assert!(stream.now.cleaner.is_some(), "the cleaner of an unread message is not lost");
        control.set(voice(true));
        play(&mut stream, &mut tone(100., 48000, 1, 0.1), 1, 480);
        assert!(stream.now.cleaner.is_some(), "nor that of the settings before");
    }
}
