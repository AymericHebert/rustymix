use super::*;
fn tone(f: f32, block: usize) -> [f32; SAMPLES] {
    std::array::from_fn(|i| 0.05 * (std::f32::consts::TAU * f * (FRAMES * block + i / 2) as f32 / 48000.).sin())
}
pub fn db(after: &[f32], before: &[f32]) -> f32 {
    20. * (rms(after) / rms(before)).log10()
}
/// Noise of a small fan at about -40 dB, with more or less of its hiss.
pub fn fan(seconds: usize, hiss: f32) -> Vec<f32> {
    let (mut seed, mut last) = (88172645463325252u64, 0.);
    let fan = (0..48000 * seconds).map(|_| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        last += ((seed >> 40) as f32 / (1 << 23) as f32 - 1. - last) * hiss;
        last * 0.017 * ((2. - hiss) / hiss).sqrt()
    });
    fan.collect()
}
/// Four syllables a second without a pause for breath. As in speech, the pitch moves (140 Hz, give or take 15) and each consonant
/// closes the mouth for a moment (70 ms).
pub fn speech(seconds: usize) -> Vec<f32> {
    use std::f32::consts::{PI, TAU};
    let mut turn = 0.;
    let voice = (0..48000 * seconds).map(|i| {
        let t = i as f32 / 48000.;
        turn += TAU * (140. + 15. * (TAU * 0.7 * t).sin()) / 48000.;
        let open = (t % 0.25 / 0.18).min(1.) * PI;
        (1..20).map(|h| (turn * h as f32).sin() / h as f32).sum::<f32>() * open.sin() * 0.25
    });
    voice.collect()
}
/// Only what a click is made of: the voice's strongest sounds are lower.
pub fn high(sound: &[f32]) -> Vec<f32> {
    let mut out = sound.to_vec();
    for _ in 0..3 {
        let mut low = 0.;
        out.iter_mut().for_each(|x| {
            low += (*x - low) * 0.18;
            *x -= low;
        });
    }
    out
}
/// Four keys a second, each a click on the way down and a weaker one on the way up.
pub fn keys(seconds: usize) -> Vec<f32> {
    let mut seed = 88172645463325252u64;
    let mut out = vec![0.; 48000 * seconds];
    for key in 4..4 * seconds - 1 {
        for (at, loud) in [(0, 0.1), (4300, 0.06)] {
            for i in 0..1500 {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                let noise = (seed >> 40) as f32 / (1 << 23) as f32 - 1.;
                // (at another moment of each syllable)
                out[key * 12000 + key * 577 % 6000 + at + i] += noise * loud * (-(i as f32) / 240.).exp();
            }
        }
    }
    high(&out)
}
fn rms(samples: &[f32]) -> f32 {
    (samples.iter().map(|x| x * x).sum::<f32>() / samples.len() as f32).sqrt()
}
#[test]
fn band_gain() {
    let mut s = Strip::default();
    let mut p = Processor::default();
    s.eq.bands[5].db = 6.;
    for j in 0..100 {
        let mut data = tone(1000., j);
        let before = rms(&data);
        p.process(&mut data, &s, None);
        if j > 2 {
            let gain = 20. * (rms(&data) / before).log10();
            assert!((gain - 6.).abs() < 0.01)
        }
    }
}
#[test]
fn independent_streams() {
    let mut s = Strip::default();
    let mut p = Processor::default();
    let mut p2 = Processor::default();
    s.eq.bands[5].db = -12.;
    for j in 0..100 {
        let mut data = tone(1000., j);
        let mut clean = data;
        p.process(&mut data, &s, None);
        p2.process(&mut clean, &Strip::default(), None);
        if j > 2 {
            assert!(rms(&data) < 0.27 * rms(&clean));
            assert_eq!(clean, tone(1000., j))
        }
    }
}
#[test]
fn suppression_reduces_stationary_noise() {
    let mut p = Processor::default();
    let voice = Voice { suppression: true, strength: 1., ..Default::default() };
    let mut val = 16u32;
    let mut input = 0.;
    let mut output = 0.;
    for i in 0..200 {
        let mut frame = [0.; SAMPLES];
        for pair in frame.as_chunks_mut::<2>().0 {
            val = val.wrapping_mul(1664525).wrapping_add(1013904223);
            pair.fill((val as f32 / u32::MAX as f32 - 0.5) * 0.05);
        }
        if i > 99 {
            input += rms(&frame)
        }
        p.process(&mut frame, &Strip::default(), Some(&voice));
        if i > 99 {
            output += rms(&frame)
        }
    }
    println!("Noise reduction: {:.1} dB", 20. * (input / output).log10());
    assert!(output < input * 0.5)
}
/// A sentence said over and over by eSpeak NG, for what tells a person from any other sound. (16-bit numbers, 16 kHz)
pub fn spoken(seconds: usize) -> Vec<f32> {
    let said = include_bytes!("spoken.pcm").as_chunks::<2>().0;
    let at = |i: usize| i16::from_le_bytes(said[i % said.len()]) as f32 / 32768.;
    (0..48000 * seconds).map(|i| at(i / 3) + (at(i / 3 + 1) - at(i / 3)) * (i % 3) as f32 / 3.).collect()
}
