//! Runs the real rustymix.exe on Windows with test apps playing, and measures what reaches the output device.
//! CI only: `audio-e2e path\to\rustymix.exe`. It ends rustymix the hard way several times.
use std::mem::ManuallyDrop;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::{StructuredStorage::*, *};
use windows::Win32::System::Variant::VT_BLOB;
use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, SendMessageW, WM_ENDSESSION};
use windows::core::*;

const TAU: f64 = std::f64::consts::TAU;
const CONV: u32 = AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
fn fmt() -> WAVEFORMATEX {
    WAVEFORMATEX { wFormatTag: 3, nChannels: 2, nSamplesPerSec: 48000, nAvgBytesPerSec: 384000, nBlockAlign: 8, wBitsPerSample: 32, cbSize: 0 }
}
fn sleep(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms))
}

#[implement(IActivateAudioInterfaceCompletionHandler)]
struct Done(mpsc::Sender<()>);
impl IActivateAudioInterfaceCompletionHandler_Impl for Done_Impl {
    fn ActivateCompleted(&self, _: Ref<IActivateAudioInterfaceAsyncOperation>) -> Result<()> {
        let _ = self.0.send(());
        Ok(())
    }
}

fn devices(flow: EDataFlow) -> Result<Vec<(String, String, IMMDevice)>> {
    unsafe {
        let e: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let list = e.EnumAudioEndpoints(flow, DEVICE_STATE_ACTIVE)?;
        (0..list.GetCount()?)
            .map(|i| {
                let d = list.Item(i)?;
                let name = d.OpenPropertyStore(STGM_READ)?.GetValue(&PKEY_Device_FriendlyName)?;
                Ok((d.GetId()?.to_string()?, PropVariantToStringAlloc(&name)?.to_string()?, d))
            })
            .collect()
    }
}
fn open(d: &IMMDevice, flags: u32) -> Result<IAudioClient> {
    unsafe {
        let c: IAudioClient = d.Activate(CLSCTX_ALL, None)?;
        c.Initialize(AUDCLNT_SHAREMODE_SHARED, flags | CONV, 10_000_000, 0, &fmt(), None)?;
        Ok(c)
    }
}
/// The app's own copy, as rustymix captures it.
fn process(pid: u32) -> Result<IAudioClient> {
    unsafe {
        let mut p = AUDIOCLIENT_ACTIVATION_PARAMS {
            ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
            Anonymous: AUDIOCLIENT_ACTIVATION_PARAMS_0 {
                ProcessLoopbackParams: AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS {
                    TargetProcessId: pid,
                    ProcessLoopbackMode: PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE,
                },
            },
        };
        let blob = BLOB { cbSize: size_of_val(&p) as u32, pBlobData: (&raw mut p).cast() };
        let pv = ManuallyDrop::new(PROPVARIANT {
            Anonymous: PROPVARIANT_0 {
                Anonymous: ManuallyDrop::new(PROPVARIANT_0_0 { vt: VT_BLOB, Anonymous: PROPVARIANT_0_0_0 { blob }, ..Default::default() }),
            },
        });
        let (tx, rx) = mpsc::channel();
        let cb: IActivateAudioInterfaceCompletionHandler = Done(tx).into();
        let op = ActivateAudioInterfaceAsync(VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK, &IAudioClient::IID, Some(&*pv), &cb)?;
        rx.recv_timeout(Duration::from_secs(8)).expect("activation");
        let (mut hr, mut o) = (HRESULT::default(), None);
        op.GetActivateResult(&mut hr, &mut o)?;
        hr.ok()?;
        let c: IAudioClient = o.unwrap().cast()?;
        c.Initialize(AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_LOOPBACK | CONV, 10_000_000, 0, &fmt(), None)?;
        Ok(c)
    }
}

/// A capture that never stops (process loopback does not survive Stop and Start). Left channel, with Windows' own timestamps.
struct Ear(IAudioClient, IAudioCaptureClient);
impl Ear {
    fn new(c: IAudioClient) -> Result<Self> {
        unsafe {
            let cap = c.GetService()?;
            c.Start()?;
            Ok(Self(c, cap))
        }
    }
    fn packets(&self) -> Result<Vec<(u64, Vec<f64>)>> {
        let mut v = Vec::new();
        unsafe {
            while self.1.GetNextPacketSize()? > 0 {
                let (mut d, mut n, mut f, mut at) = (std::ptr::null_mut(), 0, 0, 0);
                self.1.GetBuffer(&mut d, &mut n, &mut f, None, Some(&mut at))?;
                let s = |i: usize| if f & 2 != 0 { 0. } else { d.cast::<f32>().add(2 * i).read_unaligned() as f64 };
                v.push((at, (0..n as usize).map(s).collect()));
                self.1.ReleaseBuffer(n)?;
            }
        }
        Ok(v)
    }
    /// What is heard from now on, for `ms`.
    fn listen(&self, ms: u64) -> Result<Vec<f64>> {
        self.packets()?;
        let (t, mut v) = (Instant::now(), Vec::new());
        while t.elapsed() < Duration::from_millis(ms) {
            sleep(20);
            v.extend(self.packets()?.into_iter().flat_map(|p| p.1));
        }
        Ok(v)
    }
}
impl Drop for Ear {
    fn drop(&mut self) {
        let _ = unsafe { self.0.Stop() };
    }
}

/// How many programs record from `d` right now.
fn recorders(d: &IMMDevice) -> Result<usize> {
    unsafe {
        let list = d.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None)?.GetSessionEnumerator()?;
        let mut n = 0;
        for i in 0..list.GetCount()? {
            n += (list.GetSession(i)?.GetState()? == AudioSessionStateActive) as usize;
        }
        Ok(n)
    }
}

fn db(x: f64) -> f64 {
    20. * x.max(1e-12).log10()
}
fn rms(v: &[f64]) -> f64 {
    db((v.iter().map(|x| x * x).sum::<f64>() / v.len().max(1) as f64).sqrt())
}
/// Levels (dB) of the tones at `hz`, and of everything else.
fn analyse<const N: usize>(v: &[f64], hz: [f64; N]) -> ([f64; N], f64) {
    let v = &v[..v.len() / 4800 * 4800];
    let mut rest = v.to_vec();
    let levels = hz.map(|f| {
        let w = TAU * f / 48000.;
        let n = v.len().max(1) as f64;
        let a = v.iter().enumerate().map(|(i, x)| x * (w * i as f64).sin()).sum::<f64>() * 2. / n;
        let b = v.iter().enumerate().map(|(i, x)| x * (w * i as f64).cos()).sum::<f64>() * 2. / n;
        for (i, r) in rest.iter_mut().enumerate() {
            *r -= a * (w * i as f64).sin() + b * (w * i as f64).cos();
        }
        db((a * a + b * b).sqrt() / 2f64.sqrt())
    });
    (levels, rms(&rest))
}

/// A test app: `play <device id> tone <hz>`, `play <device id> noise` or `play <device id> clicks`.
fn play(id: &str, kind: &str, hz: f64) -> Result<()> {
    let d = devices(eRender)?.into_iter().find(|d| d.0 == id).expect("device").2;
    unsafe {
        let c: IAudioClient = d.Activate(CLSCTX_ALL, None)?;
        c.Initialize(AUDCLNT_SHAREMODE_SHARED, CONV, 1_000_000, 0, &fmt(), None)?;
        let r: IAudioRenderClient = c.GetService()?;
        let size = c.GetBufferSize()?;
        let (mut n, mut seed) = (0u64, 1u32);
        c.Start()?;
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(240) {
            let k = size - c.GetCurrentPadding()?;
            let b = r.GetBuffer(k)?.cast::<f32>();
            for i in 0..k as usize {
                let x = match kind {
                    "tone" => (n as f64 * hz * TAU / 48000.).sin() * 0.125,
                    "clicks" => if n % 24000 < 24 { 0.5 } else { 0. },
                    _ => {
                        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                        (seed as f64 / u32::MAX as f64 - 0.5) * 0.1
                    }
                } as f32;
                b.add(2 * i).write_unaligned(x);
                b.add(2 * i + 1).write_unaligned(x);
                n += 1;
            }
            r.ReleaseBuffer(k, 0)?;
            sleep(10);
        }
    }
    Ok(())
}

struct Kid(Child);
impl Kid {
    fn kill(mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
struct Lab {
    dir: PathBuf,
    mixer: PathBuf,
    failed: Vec<String>,
}
impl Lab {
    fn app(&self, name: &str, id: &str, kind: &str, hz: f64) -> Kid {
        let exe = self.dir.join(name);
        if !exe.exists() {
            std::fs::copy(std::env::current_exe().unwrap(), &exe).unwrap();
        }
        Kid(Command::new(exe).args(["play", id, kind, &hz.to_string()]).spawn().unwrap())
    }
    /// `cut`: the Game strip's gain at 1 kHz.
    fn mixer(&self, cut: f64, mic: (&str, &str, bool)) -> Kid {
        let bands: Vec<_> = [32., 64., 125., 250., 500., 1000., 2000., 4000., 8000., 16000.]
            .iter()
            .map(|hz| format!(r#"{{"kind":"Peak","hz":{hz:.1},"db":{:.1},"q":1.0}}"#, if *hz == 1000. { cut } else { 0. }))
            .collect();
        let config = format!(
            r#"{{"start_with_windows":false,"start_hidden":true,"assign":{{"game.exe":"Game","chat.exe":"Chat"}},
            "studio":{{"strips":[{{"eq":{{"name":"T","bands":[{}],"preamp":0.0}}}},{{}},{{}},{{}},{{"source":{:?},"output":{:?}}}],
            "voice":{{"suppression":{},"strength":1.0}}}}}}"#,
            bands.join(","), mic.0, mic.1, mic.2
        );
        std::fs::write(self.dir.join("config.json"), config).unwrap();
        let log = std::fs::File::options().create(true).append(true).open(self.dir.join("log.txt")).unwrap();
        let kid = Command::new(&self.mixer)
            .arg("--tray")
            .env("RUSTYMIX_CONFIG_DIR", &self.dir)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(log)
            .spawn()
            .unwrap();
        sleep(5000);
        Kid(kid)
    }
    fn check(&mut self, what: &str, got: f64, want: std::ops::RangeInclusive<f64>) {
        let ok = want.contains(&got);
        println!("{} {what}: {got:.2} (want {:.2} to {:.2})", if ok { "ok  " } else { "FAIL" }, want.start(), want.end());
        if !ok {
            self.failed.push(what.into());
        }
    }
}
/// How long after `a` a click arrives in `b`, in ms (middle of several).
fn delay(a: &Ear, b: &Ear) -> Result<f64> {
    a.packets()?;
    b.packets()?;
    let (mut pa, mut pb) = (Vec::new(), Vec::new());
    for _ in 0..150 {
        sleep(20);
        pa.extend(a.packets()?);
        pb.extend(b.packets()?);
    }
    let clicks = |p: &[(u64, Vec<f64>)]| {
        let top = p.iter().flat_map(|p| &p.1).fold(0f64, |m, x| m.max(x.abs()));
        let mut v: Vec<f64> = Vec::new();
        for (at, s) in p {
            for (i, x) in s.iter().enumerate() {
                let t = *at as f64 / 10_000. + i as f64 / 48.;
                if top > 0. && x.abs() > top * 0.4 && v.last().is_none_or(|l| t - l > 100.) {
                    v.push(t);
                }
            }
        }
        v
    };
    let (ca, cb) = (clicks(&pa), clicks(&pb));
    let mut d: Vec<f64> = ca.iter().filter_map(|a| cb.iter().map(|b| b - a).find(|d| (-50. ..300.).contains(d))).collect();
    d.sort_by(f64::total_cmp);
    println!("     clicks: {} in, {} out, delays {d:.1?}", ca.len(), cb.len());
    Ok(d.get(d.len() / 2).copied().unwrap_or(f64::NAN))
}

fn main() -> Result<()> {
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok()? };
    let args: Vec<String> = std::env::args().collect();
    if args[1] == "play" {
        return play(&args[2], &args[3], args[4].parse().unwrap());
    }
    let dir = std::env::temp_dir().join("rustymix-e2e");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut lab = Lab { dir, mixer: Path::new(&args[1]).canonicalize().unwrap(), failed: vec![] };
    let e: IMMDeviceEnumerator = unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)? };
    let out = unsafe { e.GetDefaultAudioEndpoint(eRender, eConsole)? };
    let id = unsafe { out.GetId()?.to_string()? };
    for (flow, name) in [(eRender, "out"), (eCapture, "in ")] {
        for d in devices(flow)? {
            println!("{name} {}{}", d.1, if d.0 == id { "  (default)" } else { "" });
        }
    }
    let off = ("", "", false);
    let ear = Ear::new(open(&out, AUDCLNT_STREAMFLAGS_LOOPBACK)?)?;
    let tones = [1000., 3000.];

    println!("\n# EQ on Game only, both apps on one device");
    let mut game = lab.app("game.exe", &id, "tone", 1000.);
    let chat = lab.app("chat.exe", &id, "tone", 3000.);
    sleep(2000);
    let ([g0, c0], n0) = analyse(&ear.listen(2000)?, tones);
    println!("     without rustymix: game {g0:.2} dB, chat {c0:.2} dB, rest {n0:.1} dB");
    let mixer = lab.mixer(-12., off);
    let ([g, c], n) = analyse(&ear.listen(3000)?, tones);
    lab.check("game change, dB", g - g0, -12.3..=-11.7);
    lab.check("chat change, dB", c - c0, -0.1..=0.1);
    lab.check("dropouts and noise, dB", n, -200. ..=-55.);

    println!("\n# killed: the watcher gives the sound back");
    mixer.kill();
    sleep(1500);
    let ([g, _], _) = analyse(&ear.listen(1000)?, tones);
    lab.check("game change, dB", g - g0, -0.1..=0.1);

    println!("\n# the app closes while processed, rustymix is gone when it returns");
    let mixer = lab.mixer(-12., off);
    let ([g, _], _) = analyse(&ear.listen(1000)?, tones);
    lab.check("game change, dB", g - g0, -12.3..=-11.7);
    game.kill();
    sleep(2500);
    mixer.kill();
    sleep(1000);
    game = lab.app("game.exe", &id, "tone", 1000.);
    sleep(1500);
    let ([g, _], _) = analyse(&ear.listen(1000)?, tones);
    lab.check("game change, dB", g - g0, -0.1..=0.1);

    println!("\n# Windows signs out");
    let mixer = lab.mixer(-12., off);
    let ([g, _], _) = analyse(&ear.listen(1000)?, tones);
    lab.check("game change, dB", g - g0, -12.3..=-11.7);
    unsafe {
        let window = FindWindowW(w!("rustymix-session-end"), None)?;
        SendMessageW(window, WM_ENDSESSION, Some(WPARAM(1)), Some(LPARAM(0)));
    }
    sleep(300);
    let ([g, _], _) = analyse(&ear.listen(1000)?, tones);
    lab.check("game change, dB", g - g0, -0.1..=0.1);
    mixer.kill();
    game.kill();
    chat.kill();

    println!("\n# added delay");
    let game = lab.app("game.exe", &id, "clicks", 0.);
    sleep(1500);
    let tap = Ear::new(process(game.0.id())?)?;
    let direct = delay(&tap, &ear)?;
    let mixer = lab.mixer(-1., off);
    let through = delay(&tap, &ear)?;
    lab.check("added delay, ms", through - direct, 0. ..=60.);
    mixer.kill();
    game.kill();
    drop(tap);

    println!("\n# microphone: noise into one cable, through rustymix into the other, recorded there as Discord would");
    let (plays, records) = (devices(eRender)?, devices(eCapture)?);
    let end = |name: &str| Some(name.split_once(" (")?.1.to_string());
    let cables = |list: Vec<(String, String, IMMDevice)>| {
        list.into_iter().filter(|d| d.1.contains("VB-Audio") && !d.1.contains("16 Ch")).collect::<Vec<_>>()
    };
    let (plays, records) = (cables(plays), cables(records));
    let room = plays.iter().find(|d| d.0 == id);
    let send = plays.iter().find(|d| d.0 != id);
    if let (Some(room), Some(send)) = (room, send) {
        let recording = |p: &(String, String, IMMDevice)| records.iter().find(|d| end(&d.1) == end(&p.1)).expect("recording end");
        let (mic, discord) = (recording(room), recording(send));
        let noise = lab.app("room.exe", &room.0, "noise", 0.);
        let mut level = [0.; 2];
        for (i, clean) in [false, true].into_iter().enumerate() {
            let mixer = lab.mixer(0., (&mic.0, &send.0, clean));
            lab.check("microphone open with nobody listening", recorders(&mic.2)? as f64, 0. ..=0.);
            let ear = Ear::new(open(&discord.2, 0)?)?;
            sleep(3000);
            lab.check("microphone open with Discord listening", recorders(&mic.2)? as f64, 1. ..=1.);
            level[i] = rms(&ear.listen(2000)?);
            mixer.kill();
        }
        noise.kill();
        lab.check("noise as Discord hears it, dB", level[0], -40. ..=-25.);
        lab.check("change with noise cancellation, dB", level[1] - level[0], -200. ..=-12.);
    } else {
        println!("skipped: needs two cables");
    }

    println!("\n{}", std::fs::read_to_string(lab.dir.join("log.txt")).unwrap_or_default());
    if lab.failed.is_empty() {
        println!("all good");
    } else {
        println!("FAILED: {}", lab.failed.join("; "));
        std::process::exit(1);
    }
    Ok(())
}
