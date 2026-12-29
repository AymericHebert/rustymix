//! Puts RustyMix's engine into Windows' own audio, plays through two virtual cables and measures what comes out: one cable
//! stands for the headset, heard at its recording end, the other for the microphone, recorded as Discord would.
//! CI only, as administrator: `audio-e2e path\to\rustymix.exe`. It restarts Windows' audio several times.
mod pane;
mod routes;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::{StructuredStorage::*, *};
use windows::core::*;

const TAU: f64 = std::f64::consts::TAU;
const CONV: u32 = AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
fn fmt() -> WAVEFORMATEX {
    WAVEFORMATEX { wFormatTag: 3, nChannels: 2, nSamplesPerSec: 48000, nAvgBytesPerSec: 384000, nBlockAlign: 8, wBitsPerSample: 32, cbSize: 0 }
}
fn sleep(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms))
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
fn client(d: &IMMDevice, use_: AUDIO_STREAM_CATEGORY) -> Result<IAudioClient> {
    unsafe {
        let c: IAudioClient2 = d.Activate(CLSCTX_ALL, None)?;
        let mut p = AudioClientProperties { cbSize: size_of::<AudioClientProperties>() as u32, ..Default::default() };
        p.eCategory = use_;
        c.SetClientProperties(&p)?;
        c.cast()
    }
}
fn open(d: &IMMDevice, call: bool) -> Result<IAudioClient> {
    unsafe {
        let c = client(d, if call { AudioCategory_Communications } else { AudioCategory_Other })?;
        c.Initialize(AUDCLNT_SHAREMODE_SHARED, CONV, 10_000_000, 0, &fmt(), None)?;
        Ok(c)
    }
}
/// A running capture: the left channel, with Windows' own timestamps.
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

/// A sentence that eSpeak NG says over and over (16-bit numbers, 16 kHz). A neural network takes made-up tones for noise.
const SPOKEN: &[u8] = include_bytes!("../../../sound/src/dsp/spoken.pcm");
fn spoken(n: u64) -> f64 {
    let said = SPOKEN.as_chunks::<2>().0;
    let at = |i: u64| i16::from_le_bytes(said[i as usize % said.len()]) as f64 / 32768. * 0.3;
    at(n / 3) + (at(n / 3 + 1) - at(n / 3)) * (n % 3) as f64 / 3.
}

/// A test app: `play <device id> tone <hz>`, the same as `call` or `movie`, or `play <device id>` with `noise`, `voice`, `keys` or `clicks`.
fn play(id: &str, kind: &str, hz: f64) -> Result<()> {
    let d = devices(eRender)?.into_iter().find(|d| d.0 == id).expect("device").2;
    unsafe {
        let c = client(&d, match kind {
            "call" => AudioCategory_Communications,
            "movie" => AudioCategory_Movie,
            _ => AudioCategory_Other,
        })?;
        c.Initialize(AUDCLNT_SHAREMODE_SHARED, CONV, 10_000_000, 0, &fmt(), None)?;
        let r: IAudioRenderClient = c.GetService()?;
        let clock: IAudioClock = c.GetService()?;
        let size = c.GetBufferSize()?;
        let (mut n, mut seed) = (0u64, 88172645463325252u64);
        let mut fan = 0.;
        c.Start()?;
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(240) {
            let k = size - c.GetCurrentPadding()?;
            if k == size && n > 0 {
                println!("     (the test app itself ran out of sound after {:.2} s)", t.elapsed().as_secs_f64());
            }
            let b = r.GetBuffer(k)?.cast::<f32>();
            for i in 0..k as usize {
                let x = match kind {
                    "tone" | "call" | "movie" => (n as f64 * hz * TAU / 48000.).sin() * 0.125,
                    "clicks" => if n % 24000 < 24 { 0.5 } else { 0. },
                    "voice" => spoken(n),
                    // (each 10 ms, four times a second)
                    "keys" if n % 12000 >= 480 => 0.,
                    "keys" => {
                        seed ^= seed << 13;
                        seed ^= seed >> 7;
                        seed ^= seed << 17;
                        (seed >> 32) as f64 / u32::MAX as f64 * 0.2 - 0.1
                    }
                    _ => {
                        seed ^= seed << 13;
                        seed ^= seed >> 7;
                        seed ^= seed << 17;
                        // Rumbling like a fan. RNNoise is made for rooms: on pure white hiss its result varies widely.
                        fan += (((seed >> 32) as f64 / u32::MAX as f64 - 0.5) * 0.3 - fan) * 0.2;
                        fan
                    }
                } as f32;
                b.add(2 * i).write_unaligned(x);
                b.add(2 * i + 1).write_unaligned(x);
                n += 1;
            }
            r.ReleaseBuffer(k, 0)?;
            sleep(10);
            if kind == "clicks" {
                // When Windows plays the first sample of each half second, on the clock the captures are stamped with.
                let (mut at, mut now) = (0, 0);
                clock.GetPosition(&mut at, Some(&mut now))?;
                let start = now as f64 / 10_000. - at as f64 * 1000. / clock.GetFrequency()? as f64;
                std::fs::write(std::env::temp_dir().join("rustymix-e2e/clicks"), start.to_string()).unwrap();
            }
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
    /// The endpoint IDs of the headset, its recording end, the microphone and the end to play into it.
    ends: [String; 4],
    /// Where RustyMix itself sends the microphone, if anywhere.
    send: String,
    /// An output that is not the one shown in the window, with its EQ at 1 kHz in dB.
    other: Option<(usize, f64)>,
    /// The output shown, and whether the window is open.
    shown: usize,
    window: bool,
    /// Whether noise is cancelled by DeepFilterNet.
    deep: bool,
    /// Whether the noise gate and the low cut are on.
    gate: bool,
}
/// The two cables as microphones: one has a driver from before Windows 8.1, whose effects have places of their own.
const OLD: [usize; 2] = [3, 2];
const NEW: [usize; 2] = [0, 1];
const TONES: [f64; 2] = [1000., 10000.];
impl Lab {
    fn app(&self, name: &str, id: &str, kind: &str, hz: f64) -> Kid {
        let exe = self.dir.join(name);
        if !exe.exists() {
            std::fs::copy(std::env::current_exe().unwrap(), &exe).unwrap();
        }
        Kid(Command::new(exe).args(["play", id, kind, &hz.to_string()]).spawn().unwrap())
    }
    /// Runs RustyMix with a headset EQ of `cut` dB at 1 kHz, and the recording end `mic` as the microphone.
    fn mixer(&self, cut: f64, mic: usize, clean: bool) -> Kid {
        let strip = |end: usize, cut: f64| {
            let bands: Vec<_> = [32., 64., 125., 250., 500., 1000., 2000., 4000., 8000., 16000.]
            .iter()
            .map(|hz| format!(r#"{{"kind":"Peak","hz":{hz:.1},"db":{:.1},"q":1.0}}"#, if *hz == 1000. { cut } else { 0. }))
            .collect();
            format!(r#"{{"output":{:?},"eq":{{"name":"T","bands":[{}],"preamp":0.0}}}}"#, self.ends[end], bands.join(","))
        };
        let other = self.other.map(|(end, cut)| format!("{:?}:{}", self.ends[end], strip(end, cut))).unwrap_or_default();
        let config = format!(
            r#"{{"start_with_windows":false,
            "studio":{{"headset":{},"other_outputs":{{{other}}},
            "strips":[{{}},{{}},{{}},{{}},{{"source":{:?},"output":{:?}}}],"voice":{{"suppression":{clean},"strength":1.0,"deep":{},"gate":{},"threshold":-50.0,"low_cut":{}}}}}}}"#,
            strip(self.shown, cut), self.ends[mic], self.send, self.deep, self.gate, self.gate,
        );
        std::fs::write(self.dir.join("config.json"), config).unwrap();
        let log = std::fs::File::options().create(true).append(true).open(self.dir.join("log.txt")).unwrap();
        let kid = Command::new(&self.mixer)
            .args((!self.window).then_some("--tray"))
            .env("RUSTYMIX_CONFIG_DIR", &self.dir)
            .env("RUST_LOG", "rustymix=info,warn")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(log)
            .spawn()
            .unwrap();
        sleep(4000);
        Kid(kid)
    }
    /// What the app has done as administrator: gives exactly these devices the engine.
    fn engine(&mut self, on: &[usize]) {
        let guids = on.iter().map(|i| self.ends[*i].rsplit('.').next().unwrap());
        let t = Instant::now();
        let code = Command::new(&self.mixer).arg("--engine").args(guids).status().unwrap().code();
        println!("     setup took {:.1} s", t.elapsed().as_secs_f64());
        self.check("setup exit code", code.unwrap_or(-1) as f64, 0. ..=0.);
    }
    fn end(&self, i: usize, flow: EDataFlow) -> Result<IMMDevice> {
        Ok(devices(flow)?.into_iter().find(|d| d.0 == self.ends[i]).expect("device").2)
    }
    /// The two tones as they come out of the headset, and what else does.
    fn hear(&self) -> Result<([f64; 2], f64)> {
        self.hear_for(2000)
    }
    /// These machines drop 10 ms of sound now and then, also without the engine: so if there is a gap, it has to be there again
    /// and again to count.
    fn hear_for(&self, ms: u64) -> Result<([f64; 2], f64)> {
        let mut result = self.hear_once(ms)?;
        for _ in 0..2 {
            if result.1 <= -55. {
                break;
            }
            result = self.hear_once(ms)?;
        }
        Ok(result)
    }
    fn hear_once(&self, ms: u64) -> Result<([f64; 2], f64)> {
        let apps = [self.app("game.exe", &self.ends[0], "tone", TONES[0]), self.app("chat.exe", &self.ends[0], "tone", TONES[1])];
        let ear = Ear::new(open(&self.end(1, eCapture)?, false)?)?;
        sleep(2000);
        let sound = ear.listen(ms)?;
        apps.into_iter().for_each(Kid::kill);
        let result = analyse(&sound, TONES);
        if result.1 > -55. {
            // Where it is not two steady tones: how each 10 ms differs from the 10 ms before, in which both fit exactly.
            let parts: Vec<_> = sound.as_chunks::<480>().0.iter().collect();
            let odd = parts.windows(2).enumerate().filter_map(|(i, p)| {
                let change = rms(&p[0].iter().zip(p[1].iter()).map(|(a, b)| a - b).collect::<Vec<_>>());
                (change > -60.).then(|| format!("{} ms: {:.0} dB, changed by {change:.0}", (i + 1) * 10, rms(p[1])))
            });
            println!("     uneven at {:#?}", odd.take(12).collect::<Vec<_>>());
        }
        Ok(result)
    }
    /// The first tone when it comes from a `call`, such as Discord's, or a `movie`.
    fn hear_as(&self, kind: &str) -> Result<f64> {
        self.hear_app("voice.exe", kind)
    }
    fn hear_app(&self, name: &str, kind: &str) -> Result<f64> {
        self.hear_at(NEW, name, kind)
    }
    /// The first tone, played by `name` into one end of a cable and heard at the other.
    fn hear_at(&self, [to, from]: [usize; 2], name: &str, kind: &str) -> Result<f64> {
        // (again if the machine dropped some sound, as in `hear_for`: a jump in the tone falsifies its level)
        for last in [false, false, true] {
            let app = self.app(name, &self.ends[to], kind, TONES[0]);
            let ear = Ear::new(open(&self.end(from, eCapture)?, false)?)?;
            sleep(2000);
            let sound = ear.listen(1000)?;
            app.kill();
            // (a cable whose ends run at different rates changes the pitch by as much)
            let pitches = [1., 44.1 / 48., 48. / 44.1].map(|by| (by, analyse(&sound, [TONES[0] * by])));
            let (by, ([level], rest)) = pitches.into_iter().max_by(|a, b| a.1.0[0].total_cmp(&b.1.0[0])).unwrap();
            if by != 1. {
                println!("     heard at {:.0} Hz, rest {rest:.1} dB", TONES[0] * by);
            }
            if rest <= -55. || last {
                return Ok(level);
            }
            println!("     {name}, {kind}: {level:.2} dB, but uneven (rest {rest:.1} dB)");
        }
        unreachable!()
    }
    /// The level of a fan as a program hears it from the microphone `mic`, the end of a cable played into at `room`.
    fn fan(&self, ends: [usize; 2], call: bool) -> Result<f64> {
        self.room("noise", ends, call)
    }
    /// The same of any sound a test app plays. (of a voice the whole sentence, wherever in it this starts)
    fn room(&self, kind: &str, [room, mic]: [usize; 2], call: bool) -> Result<f64> {
        let fan = self.app("fan.exe", &self.ends[room], kind, 0.);
        let ear = Ear::new(open(&self.end(mic, eCapture)?, call)?)?;
        sleep(4000);
        let sound = ear.listen(if kind == "voice" { SPOKEN.len() as u64 / 32 } else { 2000 })?;
        fan.kill();
        Ok(rms(&sound))
    }
    /// How long after an app plays a click it is heard, in ms. Where in Windows' 10 ms cycle a stream happens to start changes
    /// it by as much, so this is the mean of several starts.
    fn delay(&self) -> Result<f64> {
        let mut all = Vec::new();
        for _ in 0..8 {
            let mut these = Vec::new();
            let app = self.app("click.exe", &self.ends[0], "clicks", 0.);
            let ear = Ear::new(open(&self.end(1, eCapture)?, false)?)?;
            sleep(700);
            ear.packets()?;
            let mut last = f64::MIN;
            for _ in 0..60 {
                sleep(20);
                let start: Option<f64> = std::fs::read_to_string(self.dir.join("clicks")).ok().and_then(|s| s.parse().ok());
                for (at, s) in ear.packets()? {
                    for (i, x) in s.iter().enumerate() {
                        let t = at as f64 / 10_000. + i as f64 / 48.;
                        if x.abs() > 0.2 && t - last > 100. {
                            last = t;
                            these.extend(start.map(|start| (t - start + 100.).rem_euclid(500.) - 100.));
                        }
                    }
                }
            }
            app.kill();
            these.sort_by(f64::total_cmp);
            all.push(these.get(these.len() / 2).copied().unwrap_or(f64::NAN));
        }
        println!("     clicks heard after {all:.1?}");
        Ok(all.iter().sum::<f64>() / all.len() as f64)
    }
    /// Everything about the devices that the setup may touch, as the registry has it.
    fn registry(&self) -> String {
        let base = r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion";
        let guid = |i: usize| self.ends[i].rsplit('.').next().unwrap();
        let effects = |flow, i| format!(r"{base}\MMDevices\Audio\{flow}\{}\FxProperties", guid(i));
        [effects("Render", 0), effects("Capture", 1), effects("Capture", 2), effects("Render", 3), format!(r"{base}\Audio")]
            .map(|key| {
                let out = Command::new("reg").args(["query", &key]).output().unwrap();
                String::from_utf8_lossy(&out.stdout).into_owned()
            })
            .concat()
    }
    /// Installs RustyMix as a user would, with everything it can put on a PC, and has it uninstall itself.
    fn uninstall(&mut self, g0: f64, before: &str) -> Result<()> {
        let folder = self.dir.join("RustyMix 100% & (co) %TEMP%");
        let settings = PathBuf::from(std::env::var_os("APPDATA").unwrap()).join("rustymix");
        assert!(!settings.exists(), "RustyMix is in use here");
        for dir in [&folder, &settings] {
            std::fs::create_dir_all(dir).unwrap();
        }
        let exe = folder.join("rustymix.exe");
        std::fs::copy(&self.mixer, &exe).unwrap();
        for text in ["README.md", "LICENSE"] {
            std::fs::copy(Path::new("../..").join(text), folder.join(text)).unwrap();
        }
        let config = format!(
            r#"{{"start_with_windows":true,"channels":[{{"volume":0.25,"muted":false}},{{}},{{}},{{}}],
            "studio":{{"headset":{{"output":{:?}}},"strips":[{{}},{{}},{{}},{{}},{{"source":{:?}}}]}}}}"#,
            self.ends[0], self.ends[2],
        );
        std::fs::write(settings.join("config.json"), config).unwrap();
        self.engine(&[0, 2]);
        let start = |arg: &str| Command::new(&exe).arg(arg).env("RUST_LOG", "rustymix=info").spawn().unwrap();
        let mixer = Kid(start("--tray"));
        sleep(4000);
        let quiet = self.hear_app("quiet.exe", "tone")?;
        self.check("level of an app turned down, dB", quiet - g0, -12.2..=-11.9);
        // An app that is open when RustyMix goes. (Not asked to quit, which would give the volumes back already.)
        let app = self.app("quiet.exe", &self.ends[0], "tone", TONES[0]);
        sleep(2000);
        mixer.kill();
        let run = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
        let there = |key: &str, more: &[&str]| Command::new("reg").arg("query").arg(key).args(more).output().unwrap().status.success();
        self.check("starts with Windows", there(run, &["/v", "rustymix"]) as u8 as f64, 1. ..=1.);

        let (since, mut gone) = (Instant::now(), start("--uninstall"));
        let code = loop {
            match gone.try_wait().unwrap() {
                Some(status) => break status.code().unwrap_or(-1),
                None if since.elapsed() > Duration::from_secs(60) => {
                    let _ = gone.kill();
                    break -2;
                }
                None => sleep(100),
            }
        };
        println!("     uninstalling took {:.1} s", since.elapsed().as_secs_f64());
        self.check("uninstall exit code", code as f64, 0. ..=0.);
        app.kill();
        sleep(4000);
        let level = self.hear_app("quiet.exe", "tone")?;
        self.check("level of that app afterwards, dB", level - g0, -0.1..=0.1);
        self.check("registry changed", (self.registry() != before) as u8 as f64, 0. ..=0.);
        let class = "{2A6E2BC9-93FD-4334-AE31-7BD13D26A7F7}";
        let mut left: Vec<String> = [
            r"HKLM\SOFTWARE\RustyMix".to_string(),
            format!(r"HKLM\SOFTWARE\Classes\CLSID\{class}"),
            format!(r"HKLM\SOFTWARE\Classes\AudioEngine\AudioProcessingObjects\{class}"),
        ]
        .into_iter()
        .filter(|k| there(k, &[]))
        .collect();
        left.extend(there(run, &["/v", "rustymix"]).then(|| "the start with Windows".into()));
        let folders = [Path::new(r"C:\Program Files\RustyMix"), Path::new(r"C:\ProgramData\RustyMix"), &settings, &folder];
        left.extend(folders.iter().filter(|p| p.exists()).map(|p| p.display().to_string()));
        println!("     left: {left:?}");
        self.check("things left", left.len() as f64, 0. ..=0.);
        Ok(())
    }
    /// Which of the four ends have the engine, by its own notes.
    fn engine_on(&self) -> Vec<usize> {
        let has = |i: &usize| {
            let key = format!(r"HKLM\SOFTWARE\RustyMix\Engine\Devices\{}", self.ends[*i].rsplit('.').next().unwrap());
            Command::new("reg").args(["query", &key]).output().unwrap().status.success()
        };
        (0..4).filter(has).collect()
    }
    /// Clicks the button that sets up the output shown or takes the engine off it, and waits until these have the engine.
    fn click_setup(&mut self, what: &str, places: &[(i32, i32)], want: &[usize]) -> Result<()> {
        let pane = pane::Pane { mixer: self.mixer.clone() };
        for at in places {
            pane.click(*at)?;
        }
        let since = Instant::now();
        while self.engine_on() != want && since.elapsed() < Duration::from_secs(20) {
            sleep(200);
        }
        // (it goes on to see whether Windows starts the engine)
        sleep(8000);
        let on = self.engine_on();
        println!("     {what}: the engine is on {on:?}, wanted on {want:?}");
        self.check(what, (on == want) as u8 as f64, 1. ..=1.);
        Ok(())
    }
    fn check(&mut self, what: &str, got: f64, want: std::ops::RangeInclusive<f64>) {
        let ok = want.contains(&got);
        println!("{} {what}: {got:.2} (want {:.2} to {:.2})", if ok { "ok  " } else { "FAIL" }, want.start(), want.end());
        if !ok {
            self.failed.push(what.into());
        }
    }
}

fn main() -> Result<()> {
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok()? };
    let args: Vec<String> = std::env::args().collect();
    if args[1] == "play" {
        return play(&args[2], &args[3], args[4].parse().unwrap());
    }
    if args[1] == "where" {
        return routes::whereabouts(&args[2]);
    }
    if args[1] == "routes" {
        return routes::run(&args[2]);
    }
    if args[1] == "window" {
        return pane::run(&args[2]);
    }
    let dir = std::env::temp_dir().join("rustymix-e2e");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let cables = |flow| -> Result<Vec<(String, String)>> {
        let all = devices(flow)?;
        all.iter().for_each(|d| println!("{} {}", if flow == eRender { "out" } else { "in " }, d.1));
        Ok(all.into_iter().filter(|d| d.1.contains("VB-Audio") && !d.1.contains("16")).map(|d| (d.0, d.1)).collect())
    };
    let (plays, records) = (cables(eRender)?, cables(eCapture)?);
    let cable = |usual: bool| {
        let end = |list: &[(String, String)]| {
            list.iter().find(|d| d.1.contains("VB-Audio Virtual Cable") == usual).expect("two cables").0.clone()
        };
        (end(&plays), end(&records))
    };
    let ((headset, ear), (voice, mic)) = (cable(true), cable(false));
    let mut lab = Lab { dir, mixer: Path::new(&args[1]).canonicalize().unwrap(), failed: vec![], ends: [headset, ear, mic, voice], send: String::new(), other: None, shown: 0, window: false, deep: false, gate: false };
    // The engine writes down what Windows asks of it if this exists.
    let data = Path::new(r"C:\ProgramData\RustyMix\engine");
    std::fs::create_dir_all(data).unwrap();
    std::fs::write(data.join("engine.log"), "").unwrap();

    println!("\n# as it is");
    let before = lab.registry();
    println!("{before}");
    let ([g0, c0], n0) = lab.hear()?;
    let ([_, _], long0) = lab.hear_for(15000)?;
    println!("     15 s of it: rest {long0:.1} dB");
    let as0 = [lab.hear_as("call")?, lab.hear_as("movie")?];
    let (delay0, fan0) = (lab.delay()?, lab.fan(OLD, false)?);
    let voice0 = lab.room("voice", OLD, false)?;
    let keys0 = lab.room("keys", OLD, false)?;
    println!("     voice {voice0:.1} dB, keys {keys0:.1} dB");
    println!("     1 kHz {g0:.2} dB, 10 kHz {c0:.2} dB, rest {n0:.1} dB, delay {delay0:.1} ms, fan {fan0:.1} dB");

    println!("\n# the engine on both, with RustyMix never run");
    lab.engine(&[0, 2]);
    let ([g, c], _) = lab.hear()?;
    lab.check("1 kHz change, dB", g - g0, -0.1..=0.1);
    lab.check("10 kHz change, dB", c - c0, -0.1..=0.1);
    let fan = lab.fan(OLD, false)?;
    lab.check("fan change, dB", fan - fan0, -2. ..=2.);

    println!("\n# headset EQ and noise cancellation");
    let mixer = lab.mixer(-12., 2, true);
    let ([g, c], n) = lab.hear()?;
    lab.check("1 kHz change, dB", g - g0, -12.1..=-11.9);
    lab.check("10 kHz change, dB", c - c0, -0.3..=0.1);
    lab.check("dropouts and noise, dB", n, -200. ..=-55.);
    let ([g, _], n) = lab.hear_for(15000)?;
    lab.check("1 kHz change over 15 s, dB", g - g0, -12.1..=-11.9);
    lab.check("dropouts and noise over 15 s, dB", n, -200. ..=-55.);
    for (kind, before) in ["call", "movie"].into_iter().zip(as0) {
        let level = lab.hear_as(kind)?;
        lab.check(&format!("1 kHz change in a {kind}, dB"), level - before, -12.1..=-11.9);
    }
    for call in [false, true] {
        let fan = lab.fan(OLD, call)?;
        lab.check(if call { "fan change in a call, dB" } else { "fan change, dB" }, fan - fan0, -200. ..=-12.);
    }
    let delay = lab.delay()?;
    lab.check("added delay, ms", delay - delay0, -11. ..=11.);
    mixer.kill();

    println!("\n# noise cancellation with DeepFilterNet");
    lab.deep = true;
    let mixer = lab.mixer(-12., 2, true);
    for call in [false, true] {
        // (it leaves nothing at all of a fan, as a microphone would that has lost its sound: so a voice has to come through whole)
        let fan = lab.fan(OLD, call)?;
        lab.check(if call { "fan change in a call, dB" } else { "fan change, dB" }, fan - fan0, -300. ..=-20.);
        let voice = lab.room("voice", OLD, call)?;
        lab.check(if call { "voice change in a call, dB" } else { "voice change, dB" }, voice - voice0, -2. ..=2.);
    }
    let ([_, _], n) = lab.hear()?;
    lab.check("dropouts and noise, dB", n, -200. ..=-55.);
    mixer.kill();
    lab.deep = false;

    println!("\n# only the noise gate and the low cut");
    lab.gate = true;
    let mixer = lab.mixer(-12., 2, false);
    for call in [false, true] {
        let keys = lab.room("keys", OLD, call)?;
        lab.check(if call { "keys change in a call, dB" } else { "keys change, dB" }, keys - keys0, -300. ..=-30.);
        let voice = lab.room("voice", OLD, call)?;
        lab.check(if call { "voice change in a call, dB" } else { "voice change, dB" }, voice - voice0, -1. ..=1.);
    }
    mixer.kill();
    lab.gate = false;

    println!("\n# RustyMix is gone, the EQ stays");
    let ([g, _], _) = lab.hear()?;
    lab.check("1 kHz change, dB", g - g0, -12.1..=-11.9);

    println!("\n# other settings");
    let mixer = lab.mixer(6., 2, false);
    let ([g, _], _) = lab.hear()?;
    lab.check("1 kHz change, dB", g - g0, 5.9..=6.1);
    let fan = lab.fan(OLD, false)?;
    lab.check("fan change, dB", fan - fan0, -2. ..=2.);
    println!("{}", std::fs::read_to_string(data.join("engine.log")).unwrap_or_default());
    for f in std::fs::read_dir(data.join("status")).into_iter().flatten().flatten() {
        println!("     {}", std::fs::read_to_string(f.path()).unwrap_or_default());
    }

    println!("\n# off the microphone again, while the headset keeps it");
    lab.engine(&[0]);
    let ([g, _], _) = lab.hear()?;
    lab.check("1 kHz change, dB", g - g0, 5.9..=6.1);
    mixer.kill();

    println!("\n# another output with an EQ of its own");
    let other0 = lab.hear_at(OLD, "game.exe", "tone")?;
    lab.engine(&[0, 3]);
    lab.other = Some((3, -6.));
    let mixer = lab.mixer(-12., 1, false);
    for (what, ends, before, want) in [("shown", NEW, g0, -12.), ("other", OLD, other0, -6.)] {
        let level = lab.hear_at(ends, "game.exe", "tone")?;
        lab.check(&format!("1 kHz change on the {what} output, dB"), level - before, want - 0.1..=want + 0.1);
    }
    println!("     the EQ taken off the one shown");
    lab.engine(&[3]);
    for (what, ends, before, want) in [("shown", NEW, g0, 0.), ("other", OLD, other0, -6.)] {
        let level = lab.hear_at(ends, "game.exe", "tone")?;
        lab.check(&format!("1 kHz change on the {what} output, dB"), level - before, want - 0.1..=want + 0.1);
    }
    mixer.kill();

    println!("\n# the same with the buttons in the window");
    lab.engine(&[0]);
    (lab.shown, lab.other, lab.window) = (3, Some((0, -12.)), true);
    let mixer = lab.mixer(-6., 1, false);
    let [set_up, remove] = [[pane::EQUALIZER, pane::SET_UP], [pane::STATUS, pane::REMOVE]];
    for (what, places, want, other) in [("Set up output EQ", set_up, &[0, 3][..], -6.), ("Remove output EQ", remove, &[0], 0.)] {
        lab.click_setup(what, &places, want)?;
        for (output, ends, before, want) in [("first", NEW, g0, -12.), ("shown", OLD, other0, other)] {
            let level = lab.hear_at(ends, "game.exe", "tone")?;
            lab.check(&format!("1 kHz change on the {output} output, dB"), level - before, want - 0.1..=want + 0.1);
        }
    }
    mixer.kill();
    (lab.shown, lab.other, lab.window) = (0, None, false);

    println!("\n# a microphone with a newer driver");
    lab.engine(&[]);
    std::fs::create_dir_all(data).unwrap();
    std::fs::write(data.join("engine.log"), "").unwrap();
    let fan1 = lab.fan(NEW, false)?;
    lab.engine(&[1]);
    let mixer = lab.mixer(0., 1, true);
    for call in [false, true] {
        let fan = lab.fan(NEW, call)?;
        lab.check(if call { "fan change in a call, dB" } else { "fan change, dB" }, fan - fan1, -200. ..=-12.);
    }
    mixer.kill();
    println!("{}", std::fs::read_to_string(data.join("engine.log")).unwrap_or_default());

    println!("\n# all removed");
    lab.engine(&[]);
    let ([g, c], _) = lab.hear()?;
    lab.check("1 kHz change, dB", g - g0, -0.1..=0.1);
    lab.check("10 kHz change, dB", c - c0, -0.1..=0.1);
    let after = lab.registry();
    if after != before {
        println!("{after}");
    }
    lab.check("registry changed", (after != before) as u8 as f64, 0. ..=0.);
    let left = [r"C:\Program Files\RustyMix", r"C:\ProgramData\RustyMix"].iter().filter(|p| Path::new(p).exists()).count();
    lab.check("folders left", left as f64, 0. ..=0.);

    println!("\n# the microphone sent to the other cable, without the engine");
    let default = unsafe {
        let all: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        all.GetDefaultAudioEndpoint(eRender, eConsole)?.GetId()?.to_string().unwrap()
    };
    // (RustyMix refuses to send to the default output)
    let ([room, mic], [to, from]) = if lab.ends[OLD[0]] == default { (OLD, NEW) } else { (NEW, OLD) };
    let direct = lab.fan([room, mic], false)?;
    lab.send = lab.ends[to].clone();
    for clean in [false, true] {
        let mixer = lab.mixer(0., mic, clean);
        let fan = lab.fan([room, from], false)?;
        let (what, want) = if clean { ("cleaned", -200. ..=-12.) } else { ("as it is", -2. ..=2.) };
        lab.check(&format!("fan change, {what}, dB"), fan - direct, want);
        mixer.kill();
    }

    println!("\n# uninstalled");
    lab.uninstall(g0, &before)?;

    println!("\n{}", std::fs::read_to_string(lab.dir.join("log.txt")).unwrap_or_default());
    if lab.failed.is_empty() {
        println!("all good");
    } else {
        println!("FAILED: {}", lab.failed.join("; "));
        std::process::exit(1);
    }
    Ok(())
}
