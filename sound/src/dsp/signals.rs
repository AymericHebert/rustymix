use super::*;
fn tone(f: f32, block: usize) -> [f32; SAMPLES] {
    std::array::from_fn(|i| 0.05 * (std::f32::consts::TAU * f * (FRAMES * block + i / 2) as f32 / 48000.).sin())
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
