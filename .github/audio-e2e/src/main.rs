//! Puts RustyMix's engine into Windows' own audio, plays through two virtual cables and measures what comes out: one cable
//! stands for the headset, heard at its recording end, the other for the microphone, recorded as Discord would.
//! CI only, as administrator: `audio-e2e path\to\rustymix.exe`. It restarts Windows' audio several times.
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
fn open(d: &IMMDevice, call: bool) -> Result<IAudioClient> {
    unsafe {
        let c: IAudioClient2 = d.Activate(CLSCTX_ALL, None)?;
        if call {
            let mut p = AudioClientProperties { cbSize: size_of::<AudioClientProperties>() as u32, ..Default::default() };
            p.eCategory = AudioCategory_Communications;
            c.SetClientProperties(&p)?;
        }
        let c: IAudioClient = c.cast()?;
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

/// A test app: `play <device id> tone <hz>`, `play <device id> noise` or `play <device id> clicks`.
fn play(id: &str, kind: &str, hz: f64) -> Result<()> {
    let d = devices(eRender)?.into_iter().find(|d| d.0 == id).expect("device").2;
    unsafe {
        let c: IAudioClient = d.Activate(CLSCTX_ALL, None)?;
        c.Initialize(AUDCLNT_SHAREMODE_SHARED, CONV, 1_000_000, 0, &fmt(), None)?;
        let r: IAudioRenderClient = c.GetService()?;
        let clock: IAudioClock = c.GetService()?;
        let size = c.GetBufferSize()?;
        let (mut n, mut seed) = (0u64, 88172645463325252u64);
        let mut fan = 0.;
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
}
const TONES: [f64; 2] = [1000., 10000.];
impl Lab {
    fn app(&self, name: &str, id: &str, kind: &str, hz: f64) -> Kid {
        let exe = self.dir.join(name);
        if !exe.exists() {
            std::fs::copy(std::env::current_exe().unwrap(), &exe).unwrap();
        }
        Kid(Command::new(exe).args(["play", id, kind, &hz.to_string()]).spawn().unwrap())
    }
    /// Runs RustyMix with a headset EQ of `cut` dB at 1 kHz.
    fn mixer(&self, cut: f64, clean: bool) -> Kid {
        let bands: Vec<_> = [32., 64., 125., 250., 500., 1000., 2000., 4000., 8000., 16000.]
            .iter()
            .map(|hz| format!(r#"{{"kind":"Peak","hz":{hz:.1},"db":{:.1},"q":1.0}}"#, if *hz == 1000. { cut } else { 0. }))
            .collect();
        let config = format!(
            r#"{{"start_with_windows":false,"start_hidden":true,
            "studio":{{"headset":{{"output":{:?},"eq":{{"name":"T","bands":[{}],"preamp":0.0}}}},
            "strips":[{{}},{{}},{{}},{{}},{{"source":{:?}}}],"voice":{{"suppression":{clean},"strength":1.0}}}}}}"#,
            self.ends[0], bands.join(","), self.ends[2],
        );
        std::fs::write(self.dir.join("config.json"), config).unwrap();
        let log = std::fs::File::options().create(true).append(true).open(self.dir.join("log.txt")).unwrap();
        let kid = Command::new(&self.mixer)
            .arg("--tray")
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
        let apps = [self.app("game.exe", &self.ends[0], "tone", TONES[0]), self.app("chat.exe", &self.ends[0], "tone", TONES[1])];
        let ear = Ear::new(open(&self.end(1, eCapture)?, false)?)?;
        sleep(2000);
        let sound = ear.listen(2000)?;
        apps.into_iter().for_each(Kid::kill);
        Ok(analyse(&sound, TONES))
    }
    /// The level of a fan as a program hears it from the microphone.
    fn fan(&self, call: bool) -> Result<f64> {
        let fan = self.app("fan.exe", &self.ends[3], "noise", 0.);
        let ear = Ear::new(open(&self.end(2, eCapture)?, call)?)?;
        sleep(4000);
        let sound = ear.listen(2000)?;
        fan.kill();
        Ok(rms(&sound))
    }
    /// How long after an app plays a click it is heard, in ms (the middle of several, over three starts).
    fn delay(&self) -> Result<f64> {
        let mut all = Vec::new();
        for _ in 0..3 {
            let app = self.app("click.exe", &self.ends[0], "clicks", 0.);
            let ear = Ear::new(open(&self.end(1, eCapture)?, false)?)?;
            sleep(1000);
            ear.packets()?;
            let mut last = f64::MIN;
            for _ in 0..100 {
                sleep(20);
                let start: Option<f64> = std::fs::read_to_string(self.dir.join("clicks")).ok().and_then(|s| s.parse().ok());
                for (at, s) in ear.packets()? {
                    for (i, x) in s.iter().enumerate() {
                        let t = at as f64 / 10_000. + i as f64 / 48.;
                        if x.abs() > 0.2 && t - last > 100. {
                            last = t;
                            all.extend(start.map(|start| (t - start + 100.).rem_euclid(500.) - 100.));
                        }
                    }
                }
            }
            app.kill();
        }
        println!("     clicks heard after {all:.1?}");
        all.sort_by(f64::total_cmp);
        Ok(all.get(all.len() / 2).copied().unwrap_or(f64::NAN))
    }
    /// Everything about the two devices that the setup may touch, as the registry has it.
    fn registry(&self) -> String {
        let base = r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion";
        let guid = |i: usize| self.ends[i].rsplit('.').next().unwrap();
        let effects = |flow, i| format!(r"{base}\MMDevices\Audio\{flow}\{}\FxProperties", guid(i));
        [effects("Render", 0), effects("Capture", 2), format!(r"{base}\Audio")]
            .map(|key| {
                let out = Command::new("reg").args(["query", &key]).output().unwrap();
                String::from_utf8_lossy(&out.stdout).into_owned()
            })
            .concat()
    }
    fn check(&mut self, what: &str, got: f64, want: std::ops::RangeInclusive<f64>) {
        let ok = want.contains(&got);
        println!("{} {what}: {got:.2} (want {:.2} to {:.2})", if ok { "ok  " } else { "FAIL" }, want.start(), want.end());
        if !ok {
            self.failed.push(what.into());
        }
    }
}

/// Which registry entries make Windows run the engine on a recording device.
fn probe(mixer: &str) -> Result<()> {
    let run = |exe: &str, args: &[&str]| {
        let out = Command::new(exe).args(args).output().unwrap();
        String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr)
    };
    let short = |id: &str| id.rsplit('.').next().unwrap().to_string();
    let data = Path::new(r"C:\ProgramData\RustyMix\engine");
    std::fs::create_dir_all(data).unwrap();
    std::fs::write(data.join("engine.log"), "").unwrap();
    let speaker = short(&devices(eRender)?[0].0);
    println!("{}", run(mixer, &["--engine", &speaker]));
    let clsid = "{2a6e2bc9-93fd-4334-ae31-7bd13d26a7f7}";
    for (id, name, _) in devices(eCapture)? {
        let endpoint = format!(r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\MMDevices\Audio\Capture\{}", short(&id));
        println!("\n######## {name}\n{}", run("reg", &["query", &format!(r"{endpoint}\FxProperties"), "/s"]));
        let fx = format!(r"{}\FxProperties", &endpoint[5..]);
        // (asks for no more rights than it needs: more are refused)
        let open_key = format!("$k=[Microsoft.Win32.Registry]::LocalMachine.OpenSubKey('{fx}','ReadWriteSubTree','SetValue,QueryValues');");
        let restart = |builder| if builder { "Restart-Service AudioEndpointBuilder -Force; Start-Service Audiosrv" } else { "Restart-Service Audiosrv -Force" };
        const DEFAULT: &str = "'{C18E2F7E-933D-4965-B7D1-1EEF228D2AF3}'";
        const ALL: &str = "'{C18E2F7E-933D-4965-B7D1-1EEF228D2AF3}','{9E90EA20-B493-4FD1-A1A8-7E1361A956CF}',\
            '{98951333-B9CD-48B1-A0A3-FF40682D73F7}','{FC1CFC9B-B9D6-4CFA-B5E0-4BB2166878B2}'";
        // slots, modes, whether to also restart the endpoint builder, name them and say what kind of device they are for
        let tries: [(&[u32], &str, bool, bool); 8] = [
            (&[5], DEFAULT, false, false),
            (&[5], DEFAULT, true, false),
            (&[5], DEFAULT, true, true),
            (&[5], ALL, true, true),
            (&[6], ALL, true, true),
            (&[7], ALL, true, true),
            (&[1], DEFAULT, true, true),
            (&[13], DEFAULT, true, true),
        ];
        for (slots, modes, builder, named) in tries {
            let mut script = open_key.clone();
            for slot in slots {
                let class = format!("{{d04e05a6-594b-4fb6-a80d-01af5eed7d1d}},{slot}");
                script += &if *slot > 7 { format!("$k.SetValue('{class}',[string[]]@('{clsid}'),'MultiString');") } else { format!("$k.SetValue('{class}','{clsid}');") };
                let slot = if *slot > 7 { slot - 8 } else { *slot };
                script += &format!("$k.SetValue('{{d3993a3f-99c2-4402-b5ec-a92a0367664b}},{slot}',[string[]]@({modes}),'MultiString');");
            }
            if named {
                script += "$k.SetValue('{b725f130-47ef-101a-a5f1-02608c9eebac},10','RustyMix');";
                script += "$k.SetValue('{d04e05a6-594b-4fb6-a80d-01af5eed7d1d},0','{00000000-0000-0000-0000-000000000000}');";
            }
            println!("\n== slots {slots:?}, {} modes, builder restarted {builder}, named {named}", modes.matches(',').count() + 1);
            print!("{}", run("powershell", &["-c", &(script + "$k.GetValueNames();" + restart(builder))]));
            sleep(500);
            std::fs::write(data.join("engine.log"), "").unwrap();
            for call in [false, true] {
                let d = devices(eCapture)?.into_iter().find(|d| d.0 == id).unwrap().2;
                let heard = open(&d, call).and_then(Ear::new).and_then(|e| e.listen(500)).map(|v| v.len());
                println!("call {call}: {heard:?} samples\n{}", std::fs::read_to_string(data.join("engine.log")).unwrap());
            }
            run("powershell", &["-c", &(open_key.clone() + "$k.GetValueNames() | % { $k.DeleteValue($_) }")]);
        }
    }
    let log = "Get-WinEvent -LogName Microsoft-Windows-Audio/Operational,Microsoft-Windows-CodeIntegrity/Operational,System \
               -MaxEvents 300 | Where-Object Id -notin 65,178,180,7036 | Format-Table TimeCreated,ProviderName,Id,Message -Wrap | Out-String -Width 220";
    println!("{}", run("powershell", &["-c", log]));
    println!("{}", run(mixer, &["--engine"]));
    Ok(())
}

fn main() -> Result<()> {
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok()? };
    let args: Vec<String> = std::env::args().collect();
    if args[1] == "play" {
        return play(&args[2], &args[3], args[4].parse().unwrap());
    }
    if args[1] == "probe" {
        return probe(&args[2]);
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
    let mut lab = Lab { dir, mixer: Path::new(&args[1]).canonicalize().unwrap(), failed: vec![], ends: [headset, ear, mic, voice] };
    // The engine writes down what Windows asks of it if this exists.
    let data = Path::new(r"C:\ProgramData\RustyMix\engine");
    std::fs::create_dir_all(data).unwrap();
    std::fs::write(data.join("engine.log"), "").unwrap();

    println!("\n# as it is");
    let before = lab.registry();
    println!("{before}");
    let ([g0, c0], n0) = lab.hear()?;
    let (delay0, fan0) = (lab.delay()?, lab.fan(false)?);
    println!("     1 kHz {g0:.2} dB, 10 kHz {c0:.2} dB, rest {n0:.1} dB, delay {delay0:.1} ms, fan {fan0:.1} dB");

    println!("\n# the engine on both, with RustyMix never run");
    lab.engine(&[0, 2]);
    let ([g, c], _) = lab.hear()?;
    lab.check("1 kHz change, dB", g - g0, -0.1..=0.1);
    lab.check("10 kHz change, dB", c - c0, -0.1..=0.1);
    let fan = lab.fan(false)?;
    lab.check("fan change, dB", fan - fan0, -2. ..=2.);

    println!("\n# headset EQ and noise cancellation");
    let mixer = lab.mixer(-12., true);
    let ([g, c], n) = lab.hear()?;
    lab.check("1 kHz change, dB", g - g0, -12.1..=-11.9);
    lab.check("10 kHz change, dB", c - c0, -0.3..=0.1);
    lab.check("dropouts and noise, dB", n, -200. ..=-55.);
    for call in [false, true] {
        let fan = lab.fan(call)?;
        lab.check(if call { "fan change in a call, dB" } else { "fan change, dB" }, fan - fan0, -200. ..=-12.);
    }
    let delay = lab.delay()?;
    lab.check("added delay, ms", delay - delay0, -11. ..=11.);
    mixer.kill();

    println!("\n# RustyMix is gone, the EQ stays");
    let ([g, _], _) = lab.hear()?;
    lab.check("1 kHz change, dB", g - g0, -12.1..=-11.9);

    println!("\n# other settings");
    let mixer = lab.mixer(6., false);
    let ([g, _], _) = lab.hear()?;
    lab.check("1 kHz change, dB", g - g0, 5.9..=6.1);
    let fan = lab.fan(false)?;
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

    println!("\n{}", std::fs::read_to_string(lab.dir.join("log.txt")).unwrap_or_default());
    if lab.failed.is_empty() {
        println!("all good");
    } else {
        println!("FAILED: {}", lab.failed.join("; "));
        std::process::exit(1);
    }
    Ok(())
}
