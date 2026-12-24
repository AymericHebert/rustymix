//! WASAPI shared-mode stereo bridge. Category sources are dedicated render endpoints
//! captured in loopback mode. Microphone capture is opt-in and uses a capture endpoint.
use super::veil::{self, CUT};
use crate::dsp::{Processor, SAMPLES, splice};
use crate::studio::{MIC, Patch, Strip, Voice};
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize};
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::Win32::System::Threading::{AvSetMmThreadCharacteristicsW, CreateEventW, WaitForSingleObject};
use windows::core::{HSTRING, Owned, Result, w};

/// Stereo samples of silence put ahead of the sound, 10 ms, to ride out uneven delivery.
const PRIME: usize = SAMPLES;
/// How much sound, in frames, a veiled app may still deliver at full level before giving up on it: 4 s.
const PATIENCE: u32 = 4 * 48000;

struct Control {
    strip: Strip,
    voice: Voice,
    ready: bool,
    stop: bool,
    audible: bool,
    /// Trying again would end the same way.
    hopeless: bool,
    peak: f32,
    error: Option<String>,
}
pub struct Bridge {
    pub patch: Patch,
    control: Arc<Mutex<Control>>,
    worker: Option<std::thread::JoinHandle<()>>,
}
impl Drop for Bridge {
    fn drop(&mut self) {
        self.control.lock().unwrap().stop = true;
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}
impl Bridge {
    pub fn new(i: usize, patch: Patch, strip: &Strip, voice: &Voice) -> Self {
        Self::start(i, patch, strip, voice, None)
    }
    /// `patch.from` empty: the copy replaces the app where it plays (see [`veil`]) instead of coming off a bus.
    pub fn for_app(i: usize, patch: Patch, strip: &Strip, pid: u32) -> Self {
        Self::start(i, patch, strip, &Voice::default(), Some(pid))
    }
    fn start(i: usize, patch: Patch, strip: &Strip, voice: &Voice, pid: Option<u32>) -> Self {
        let control = Arc::new(Mutex::new(Control {
            strip: strip.clone(),
            voice: voice.clone(),
            ready: false,
            stop: false,
            audible: pid.is_none(),
            hopeless: false,
            peak: 0.,
            error: None,
        }));
        let params = control.clone();
        let endpoints = patch.clone();
        let worker = std::thread::spawn(move || {
            // Ahead of a busy game, as Windows' own audio threads are.
            let mut task = 0;
            let _ = unsafe { AvSetMmThreadCharacteristicsW(w!("Pro Audio"), &mut task) };
            let result = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok() }.and_then(|_| {
                let result = stream(&endpoints, i == MIC, &params, pid);
                unsafe { CoUninitialize() };
                result
            });
            if let Err(e) = result {
                let mut p = params.lock().unwrap();
                p.hopeless = e.code() == NOT_VEILED;
                p.error = Some(if p.hopeless {
                    "This app cannot be processed".into()
                } else if i == MIC && e.code() == windows::Win32::Foundation::E_ACCESSDENIED {
                    "Allow desktop apps under Windows Settings → Privacy → Microphone".into()
                } else {
                    format!("Audio stream unavailable ({:08X})", e.code().0)
                });
                p.ready = false;
                log::warn!("audio bridge {i}: {e}");
            }
        });
        Self { patch, control, worker: Some(worker) }
    }
    pub fn forward(&self, audible: bool) {
        self.control.lock().unwrap().audible = audible;
    }
    pub fn failed(&self) -> bool {
        self.control.lock().unwrap().error.is_some()
    }
    pub fn hopeless(&self) -> bool {
        self.control.lock().unwrap().hopeless
    }
    pub fn app_update(&self, strip: &Strip) -> (bool, f32, Option<String>) {
        let mut c = self.control.lock().unwrap();
        if c.strip != *strip {
            c.strip.clone_from(strip);
        }
        (c.ready, std::mem::take(&mut c.peak), c.error.clone())
    }
    pub fn update(&self, strip: &Strip, voice: &Voice) -> (bool, f32, Option<String>) {
        let mut c = self.control.lock().unwrap();
        if c.strip != *strip {
            c.strip.clone_from(strip);
        }
        c.voice.clone_from(voice);
        (c.ready, std::mem::take(&mut c.peak), c.error.clone())
    }
}

/// The copy never showed the cut: this build of Windows, or this app, cannot be processed in place.
pub const NOT_VEILED: windows::core::HRESULT = windows::core::HRESULT(0xA0520001u32 as i32);

fn stream(patch: &Patch, mic: bool, params: &Mutex<Control>, pid: Option<u32>) -> Result<()> {
    // SAFETY: all COM interfaces and WASAPI packets stay on their creating thread.
    // Stream format fixes the byte layout (two interleaved IEEE f32 samples per frame).
    unsafe {
        let enumerator: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let fmt = WAVEFORMATEX {
            wFormatTag: 3,
            nChannels: 2,
            nSamplesPerSec: 48000,
            nAvgBytesPerSec: 384000,
            nBlockAlign: 8,
            wBitsPerSample: 32,
            cbSize: 0,
        };
        let open = |id: &str, flags: u32| -> Result<IAudioClient> {
            let dev = enumerator.GetDevice(&HSTRING::from(id))?;
            let client: IAudioClient = dev.Activate(CLSCTX_ALL, None)?;
            client.Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                flags
                    | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
                    | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY
                    | AUDCLNT_STREAMFLAGS_NOPERSIST,
                400000,
                0,
                &fmt,
                None,
            )?;
            Ok(client)
        };
        // Declare the event first so it outlives the capture client, including on error.
        let event = if mic || pid.is_some() { Some(Owned::new(CreateEventW(None, false, false, None)?)) } else { None };
        let input = if let Some(pid) = pid {
            let client = super::loopback::activate(pid, || params.lock().unwrap().stop)?;
            client.Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                AUDCLNT_STREAMFLAGS_LOOPBACK | AUDCLNT_STREAMFLAGS_EVENTCALLBACK | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
                0,
                0,
                &fmt,
                None,
            )?;
            client
        } else {
            open(&patch.from, if mic { AUDCLNT_STREAMFLAGS_EVENTCALLBACK } else { AUDCLNT_STREAMFLAGS_LOOPBACK })?
        };
        if let Some(handle) = &event {
            input.SetEventHandle(**handle)?;
        }
        // Meter-only previews never activate a playback endpoint.
        let output = (!patch.to.is_empty()).then(|| open(&patch.to, 0)).transpose()?;
        let capture: IAudioCaptureClient = input.GetService()?;
        let render = output.as_ref().map(|o| o.GetService::<IAudioRenderClient>()).transpose()?;
        let capacity = output.as_ref().map(|o| o.GetBufferSize()).transpose()?.unwrap_or(0);
        // Undo the veil's cut, but only on sound that has been through it.
        let insert = pid.is_some() && patch.from.is_empty();
        let mut exposed = 0;
        let mut hold = 0;
        let mut processor = Processor::default();
        let mut queue = VecDeque::<f32>::with_capacity(8 * SAMPLES);
        let mut block = [0.; SAMPLES];
        let mut used = 0;
        let mut strip = Strip::default();
        let mut voice = Voice::default();
        // The output runs only while there is sound: an open silent stream would keep the PC awake.
        let mut running = false;
        let mut heard = Instant::now();
        // The least sound waiting in the device this second. What is always there is only delay.
        let mut spare = usize::MAX;
        let mut checked = Instant::now();
        // How old the sound is when Windows hands it over, in ms: least and most this second.
        let mut age = (f64::MAX, 0f64);
        let mut tick = 0;
        QueryPerformanceFrequency(&mut tick)?;
        let mut audible = false;
        input.Start()?;
        let mut peak = 0f32;
        loop {
            {
                let mut c = params.lock().unwrap();
                if c.stop {
                    break;
                }
                if audible != c.audible {
                    queue.clear();
                    used = 0;
                    audible = c.audible;
                }
                if strip != c.strip {
                    strip.clone_from(&c.strip);
                }
                voice.clone_from(&c.voice);
                c.ready = true;
                c.peak = c.peak.max(peak);
                peak = 0.;
            }
            // Bound each drain so a perpetually busy source cannot block Quit.
            for _ in 0..16 {
                if capture.GetNextPacketSize()? == 0 {
                    break;
                }
                let mut data = std::ptr::null_mut();
                let (mut frames, mut flags, mut at, mut now) = (0, 0, 0, 0);
                capture.GetBuffer(&mut data, &mut frames, &mut flags, None, Some(&mut at))?;
                QueryPerformanceCounter(&mut now)?;
                let old = now as f64 * 1000. / tick as f64 - at as f64 / 10_000.;
                age = (age.0.min(old), age.1.max(old));
                let silent = flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 || data.is_null();
                let sample = |j: usize| if silent { 0. } else { data.cast::<f32>().add(j).read_unaligned() };
                let count = frames as usize * 2;
                let mut lift = 1.;
                if insert {
                    let loudest = (0..count).fold(0f32, |m, j| m.max(sample(j).abs()));
                    if !veil::is_veiled(loudest) {
                        // The app itself is heard here: say nothing, and nothing just after while Windows ramps the volume.
                        hold = 3;
                        exposed = if audible { exposed + frames } else { 0 };
                        if exposed > PATIENCE {
                            capture.ReleaseBuffer(frames)?;
                            return Err(windows::core::Error::from_hresult(NOT_VEILED));
                        }
                    } else if hold > 0 {
                        hold -= 1;
                    } else {
                        exposed = 0;
                    }
                    lift = if hold > 0 { 0. } else { 1. / CUT };
                }
                for j in 0..count {
                    block[used] = sample(j) * lift;
                    used += 1;
                    if used == SAMPLES {
                        processor.process(&mut block, &strip, mic.then_some(&voice));
                        if queue.len() > 8 * SAMPLES {
                            queue.drain(..SAMPLES);
                        }
                        let loudest = block.iter().fold(0f32, |m, x| m.max(x.abs()));
                        peak = peak.max(loudest);
                        if loudest > 0. {
                            heard = Instant::now();
                        }
                        if audible {
                            queue.extend(block);
                        }
                        used = 0;
                    }
                }
                capture.ReleaseBuffer(frames)?;
            }
            if let (Some(output), Some(render)) = (&output, &render) {
                let awake = heard.elapsed() < Duration::from_secs(3);
                if running && !awake {
                    output.Stop()?;
                    output.Reset()?;
                    running = false;
                }
                if !awake {
                    queue.clear();
                }
                if !queue.is_empty() {
                    let waiting = if running { output.GetCurrentPadding()? } else { 0 };
                    if waiting == 0 {
                        log::debug!("bridge: starts, {} frames queued", queue.len() / 2);
                        // Starting, or ran dry.
                        for _ in 0..PRIME {
                            queue.push_front(0.);
                        }
                        spare = usize::MAX;
                        checked = Instant::now();
                    }
                    spare = spare.min(waiting as usize);
                    if checked.elapsed() > Duration::from_secs(1) {
                        log::debug!("bridge: {spare} frames always waiting, {} queued, sound {:.1} to {:.1} ms old", queue.len() / 2, age.0, age.1);
                        age = (f64::MAX, 0.);
                        if spare != usize::MAX && spare > PRIME / 2 {
                            let cut = (spare - PRIME / 4).min(queue.len() / 4);
                            splice(&mut queue, cut);
                        }
                        spare = usize::MAX;
                        checked = Instant::now();
                    }
                    let count = capacity.saturating_sub(waiting).min((queue.len() / 2) as u32);
                    if count > 0 {
                        let dest = render.GetBuffer(count)?.cast::<f32>();
                        for j in 0..2 * count as usize {
                            dest.add(j).write_unaligned(queue.pop_front().unwrap());
                        }
                        render.ReleaseBuffer(count, 0)?;
                    }
                    if !running {
                        output.Start()?;
                        running = true;
                    }
                }
            }
            if let Some(handle) = &event
                && queue.is_empty()
            {
                // Also wake on timeout to handle disconnects and stop requests.
                if WaitForSingleObject(**handle, 25) == windows::Win32::Foundation::WAIT_FAILED {
                    return Err(windows::core::Error::from_thread());
                }
            } else {
                std::thread::sleep(Duration::from_millis(3));
            }
        }
        let _ = input.Stop();
        if let Some(o) = &output {
            let _ = o.Stop();
        }
    }
    Ok(())
}

/// Open the exact process-loopback path used in the UI without targeting any
/// other process or creating a renderer. Works on a headless Windows audio host.
#[test]
#[ignore = "requires Windows build 20348+ and Windows Audio"]
fn process_loopback_smoke() {
    let strip = Strip { per_app: true, ..Default::default() };
    let patch = Patch { from: String::new(), to: String::new() };
    let worker = Bridge::for_app(0, patch, &strip, std::process::id());
    let start = std::time::Instant::now();
    loop {
        let (ready, _, err) = worker.app_update(&strip);
        assert!(err.is_none(), "{err:?}");
        if ready {
            std::thread::sleep(Duration::from_millis(200));
            let (ready, _, err) = worker.app_update(&strip);
            assert!(ready && err.is_none(), "{err:?}");
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(8), "WASAPI activation timed out");
        std::thread::sleep(Duration::from_millis(25));
    }
}
