//! Which volume control silences the original without silencing the process-loopback copy, and does it outlive the app?
use std::mem::ManuallyDrop;
use std::process::{Child, Command};
use std::sync::mpsc;
use std::time::{Duration, Instant};
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::{StructuredStorage::*, *};
use windows::Win32::System::Variant::VT_BLOB;
use windows::core::*;

#[implement(IActivateAudioInterfaceCompletionHandler)]
struct Done(mpsc::Sender<()>);
impl IActivateAudioInterfaceCompletionHandler_Impl for Done_Impl {
    fn ActivateCompleted(&self, _: Ref<IActivateAudioInterfaceAsyncOperation>) -> Result<()> {
        let _ = self.0.send(());
        Ok(())
    }
}
fn fmt() -> WAVEFORMATEX {
    WAVEFORMATEX { wFormatTag: 3, nChannels: 2, nSamplesPerSec: 48000, nAvgBytesPerSec: 384000, nBlockAlign: 8, wBitsPerSample: 32, cbSize: 0 }
}
const CONV: u32 = AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;

unsafe fn process(pid: u32) -> Result<IAudioClient> { unsafe {
    let mut p = AUDIOCLIENT_ACTIVATION_PARAMS {
        ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
        Anonymous: AUDIOCLIENT_ACTIVATION_PARAMS_0 { ProcessLoopbackParams: AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS {
            TargetProcessId: pid, ProcessLoopbackMode: PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE } },
    };
    let blob = BLOB { cbSize: size_of_val(&p) as u32, pBlobData: (&raw mut p).cast() };
    let pv = ManuallyDrop::new(PROPVARIANT { Anonymous: PROPVARIANT_0 { Anonymous: ManuallyDrop::new(PROPVARIANT_0_0 {
        vt: VT_BLOB, Anonymous: PROPVARIANT_0_0_0 { blob }, ..Default::default() }) } });
    let (tx, rx) = mpsc::channel();
    let cb: IActivateAudioInterfaceCompletionHandler = Done(tx).into();
    let op = ActivateAudioInterfaceAsync(VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK, &IAudioClient::IID, Some(&*pv), &cb)?;
    rx.recv_timeout(Duration::from_secs(8)).expect("activation");
    let (mut hr, mut o) = (HRESULT::default(), None);
    op.GetActivateResult(&mut hr, &mut o)?;
    hr.ok()?;
    let c: IAudioClient = o.unwrap().cast()?;
    c.Initialize(AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_LOOPBACK | CONV, 2_000_000, 0, &fmt(), None)?;
    Ok(c)
} }
unsafe fn endpoint(d: &IMMDevice, flags: u32) -> Result<IAudioClient> { unsafe {
    let c: IAudioClient = d.Activate(CLSCTX_ALL, None)?;
    c.Initialize(AUDCLNT_SHAREMODE_SHARED, flags | CONV, 2_000_000, 0, &fmt(), None)?;
    Ok(c)
} }
/// RMS of the last part of a short capture.
unsafe fn rms(c: &IAudioClient) -> Result<f64> { unsafe {
    // Never stopped: a process-loopback client delivers nothing after Stop, Reset, Start.
    let cap: IAudioCaptureClient = c.GetService()?;
    let _ = c.Start();
    let mut v = Vec::new();
    let t = Instant::now();
    while t.elapsed() < Duration::from_millis(900) {
        while cap.GetNextPacketSize()? > 0 {
            let (mut d, mut n, mut f) = (std::ptr::null_mut(), 0, 0);
            cap.GetBuffer(&mut d, &mut n, &mut f, None, None)?;
            for i in 0..n as usize * 2 {
                v.push(if f & 2 != 0 { 0. } else { d.cast::<f32>().add(i).read_unaligned() as f64 });
            }
            cap.ReleaseBuffer(n)?;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    if v.is_empty() { println!("  (no packets)") }
    let v = &v[v.len() * 2 / 3..];
    Ok((v.iter().map(|x| x * x).sum::<f64>() / v.len().max(1) as f64).sqrt())
} }
/// Level of the 1 kHz tone, and everything that is not that tone relative to it.
unsafe fn quality(c: &IAudioClient, gain: f64) -> Result<(f64, f64)> { unsafe {
    rms(c)?;
    let cap: IAudioCaptureClient = c.GetService()?;
    let mut v = Vec::new();
    while v.len() < 24000 {
        while cap.GetNextPacketSize()? > 0 {
            let (mut d, mut n, mut f) = (std::ptr::null_mut(), 0, 0);
            cap.GetBuffer(&mut d, &mut n, &mut f, None, None)?;
            for i in 0..n as usize { v.push(d.cast::<f32>().add(2 * i).read_unaligned() as f64 * gain) }
            cap.ReleaseBuffer(n)?;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let v = &v[..24000];
    let (mut a, mut b) = (0., 0.);
    let w = std::f64::consts::TAU * 1000. / 48000.;
    for (i, x) in v.iter().enumerate() { a += x * (w * i as f64).sin(); b += x * (w * i as f64).cos() }
    a *= 2. / v.len() as f64; b *= 2. / v.len() as f64;
    let e = v.iter().enumerate().map(|(i, x)| (x - a * (w * i as f64).sin() - b * (w * i as f64).cos()).powi(2)).sum::<f64>() / v.len() as f64;
    let level = (a * a + b * b).sqrt() / 2f64.sqrt();
    Ok((level, 20. * (e.sqrt() / level).log10()))
} }
unsafe fn tone() -> Result<()> { unsafe {
    let e: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
    let c = endpoint(&e.GetDefaultAudioEndpoint(eRender, eConsole)?, 0)?;
    let r: IAudioRenderClient = c.GetService()?;
    let cap = c.GetBufferSize()?;
    let mut n = 0u64;
    let t = Instant::now();
    c.Start()?;
    while t.elapsed() < Duration::from_secs(120) {
        let k = cap - c.GetCurrentPadding()?;
        let b = r.GetBuffer(k)?.cast::<f32>();
        for i in 0..k as usize {
            let x = (n as f64 * 1000. * std::f64::consts::TAU / 48000.).sin() as f32 * 0.25;
            b.add(2 * i).write_unaligned(x);
            b.add(2 * i + 1).write_unaligned(x);
            n += 1;
        }
        r.ReleaseBuffer(k, 0)?;
        std::thread::sleep(Duration::from_millis(10));
    }
    Ok(())
} }
unsafe fn session(d: &IMMDevice, pid: u32) -> Result<IAudioSessionControl2> { unsafe {
    let m: IAudioSessionManager2 = d.Activate(CLSCTX_ALL, None)?;
    for _ in 0..100 {
        let l = m.GetSessionEnumerator()?;
        for i in 0..l.GetCount()? {
            let s: IAudioSessionControl2 = l.GetSession(i)?.cast()?;
            if s.GetProcessId().ok() == Some(pid) { return Ok(s) }
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!("no session for {pid}")
} }
fn child() -> Child { Command::new(std::env::current_exe().unwrap()).arg("tone").spawn().unwrap() }

fn main() -> Result<()> { unsafe {
    CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
    if std::env::args().nth(1).as_deref() == Some("tone") { return tone() }
    let e: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
    let d = e.GetDefaultAudioEndpoint(eRender, eConsole)?;
    let mut kid = child();
    let s = session(&d, kid.id())?;
    let v: ISimpleAudioVolume = s.cast()?;
    let ch: Result<IChannelAudioVolume> = s.cast();
    println!("channel volume interface: {:?}", ch.as_ref().map(|c| c.GetChannelCount()));
    let meter: Endpoints::IAudioMeterInformation = s.cast()?;
    let app = process(kid.id())?;
    let out = endpoint(&d, AUDCLNT_STREAMFLAGS_LOOPBACK)?;
    let null = std::ptr::null();
    let show = |what: &str| -> Result<()> {
        std::thread::sleep(Duration::from_millis(200));
        println!("{what:<26} app copy {:.6}   audible {:.6}   session meter {:.4}", rms(&app)?, rms(&out)?, meter.GetPeakValue()?);
        Ok(())
    };
    show("untouched")?;
    v.SetMasterVolume(0.5, null)?; show("session 0.5")?;
    v.SetMasterVolume(0.0, null)?; show("session 0")?;
    v.SetMasterVolume(1.0, null)?; v.SetMute(true, null)?; show("session mute")?;
    v.SetMute(false, null)?; show("restored")?;
    if let Ok(c) = &ch {
        let n = c.GetChannelCount()?;
        for i in 0..n { c.SetChannelVolume(i, 0., null)? }
        show("channels 0")?;
        v.SetMasterVolume(0.5, null)?; show("channels 0, session 0.5")?;
        println!("session volume still reads {}", v.GetMasterVolume()?);
        for i in 0..n { c.SetChannelVolume(i, 1., null)? }
        v.SetMasterVolume(1.0, null)?; show("all restored")?;
        // The copy is post-volume. How faithful is it after a deep cut and the matching gain?
        for (cut, vol) in [(1f32, 1f32), (1e-2, 1.), (1e-3, 1.), (1e-4, 1.), (1e-5, 1.), (1e-4, 0.5), (1e-4, 0.03)] {
            for i in 0..n { c.SetChannelVolume(i, cut, null)? }
            v.SetMasterVolume(vol, null)?;
            std::thread::sleep(Duration::from_millis(300));
            let (level, noise) = quality(&app, 1. / cut as f64)?;
            println!("cut {cut:e} vol {vol}: reads {:e}  rebuilt {level:.6} (want {:.6})  noise {noise:.1} dB  still audible {:.8}",
                c.GetChannelVolume(0)?, 0.1767767 * vol as f64, rms(&out)?);
        }
        for i in 0..n { c.SetChannelVolume(i, 1., null)? }
        v.SetMasterVolume(1., null)?;
    }
    kid.kill().unwrap();
    Ok(())
} }
