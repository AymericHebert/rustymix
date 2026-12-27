//! WASAPI shared-mode stereo bridge: from the microphone, processed, to a virtual cable or, for a test, to the headphones.
use crate::dsp::{Processor, SAMPLES, splice};
use crate::studio::{Patch, Strip, Voice};
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize};
use windows::Win32::System::Threading::{AvSetMmThreadCharacteristicsW, CreateEventW, WaitForSingleObject};
use windows::core::{HSTRING, Owned, Result, w};

/// Stereo samples of silence put ahead of the sound, 10 ms, to ride out uneven delivery.
const PRIME: usize = SAMPLES;

struct Control {
    strip: Strip,
    voice: Voice,
    ready: bool,
    stop: bool,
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
    pub fn new(patch: Patch, strip: &Strip, voice: &Voice) -> Self {
        let control = Arc::new(Mutex::new(Control {
            strip: strip.clone(),
            voice: voice.clone(),
            ready: false,
            stop: false,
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
                let result = stream(&endpoints, &params);
                unsafe { CoUninitialize() };
                result
            });
            if let Err(e) = result {
                let mut p = params.lock().unwrap();
                p.error = Some(if e.code() == windows::Win32::Foundation::E_ACCESSDENIED {
                    "Allow desktop apps under Windows Settings → Privacy → Microphone".into()
                } else {
                    format!("Audio stream unavailable ({:08X})", e.code().0)
                });
                p.ready = false;
                log::warn!("audio bridge: {e}");
            }
        });
        Self { patch, control, worker: Some(worker) }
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

fn stream(patch: &Patch, params: &Mutex<Control>) -> Result<()> {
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
        let event = Owned::new(CreateEventW(None, false, false, None)?);
        let input = open(&patch.from, AUDCLNT_STREAMFLAGS_EVENTCALLBACK)?;
        input.SetEventHandle(*event)?;
        let output = open(&patch.to, 0)?;
        let capture: IAudioCaptureClient = input.GetService()?;
        let render: IAudioRenderClient = output.GetService()?;
        let capacity = output.GetBufferSize()?;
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
        input.Start()?;
        let mut peak = 0f32;
        loop {
            {
                let mut c = params.lock().unwrap();
                if c.stop {
                    break;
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
                let (mut frames, mut flags) = (0, 0);
                capture.GetBuffer(&mut data, &mut frames, &mut flags, None, None)?;
                let silent = flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 || data.is_null();
                let sample = |j: usize| if silent { 0. } else { data.cast::<f32>().add(j).read_unaligned() };
                let count = frames as usize * 2;
                for j in 0..count {
                    block[used] = sample(j);
                    used += 1;
                    if used == SAMPLES {
                        processor.process(&mut block, &strip, Some(&voice));
                        if queue.len() > 8 * SAMPLES {
                            queue.drain(..SAMPLES);
                        }
                        let loudest = block.iter().fold(0f32, |m, x| m.max(x.abs()));
                        peak = peak.max(loudest);
                        if loudest > 0. {
                            heard = Instant::now();
                        }
                        queue.extend(block);
                        used = 0;
                    }
                }
                capture.ReleaseBuffer(frames)?;
            }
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
                    // Starting, or ran dry.
                    for _ in 0..PRIME {
                        queue.push_front(0.);
                    }
                    spare = usize::MAX;
                    checked = Instant::now();
                }
                spare = spare.min(waiting as usize);
                if checked.elapsed() > Duration::from_secs(1) {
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
            if queue.is_empty() {
                // Also wake on timeout to handle disconnects and stop requests.
                if WaitForSingleObject(*event, 25) == windows::Win32::Foundation::WAIT_FAILED {
                    return Err(windows::core::Error::from_thread());
                }
            } else {
                std::thread::sleep(Duration::from_millis(3));
            }
        }
        let _ = input.Stop();
        let _ = output.Stop();
    }
    Ok(())
}
