//! WASAPI shared-mode stereo bridge. Category sources are dedicated render endpoints
//! captured in loopback mode. Microphone capture is opt-in and uses a capture endpoint.
use crate::dsp::{Processor, SAMPLES};
use crate::studio::{MIC, Patch, Strip, Voice};
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
    time::Duration,
};
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize};
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
use windows::core::{HSTRING, Owned, Result};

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
    pub fn new(i: usize, patch: Patch, strip: &Strip, voice: &Voice) -> Self {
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
            let result = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok() }.and_then(|_| {
                let result = stream(&endpoints, i == MIC, &params);
                unsafe { CoUninitialize() };
                result
            });
            if let Err(e) = result {
                let mut p = params.lock().unwrap();
                p.error = Some(format!("Audio stream unavailable ({:08X})", e.code().0));
                p.ready = false;
                log::warn!("audio bridge {i}: {e}");
            }
        });
        Self { patch, control, worker: Some(worker) }
    }
    pub fn update(&self, strip: &Strip, voice: &Voice) -> (bool, f32, Option<String>) {
        let mut c = self.control.lock().unwrap();
        c.strip.clone_from(strip);
        c.voice.clone_from(voice);
        (c.ready, std::mem::take(&mut c.peak), c.error.clone())
    }
}

fn stream(patch: &Patch, mic: bool, params: &Mutex<Control>) -> Result<()> {
    // SAFETY: all COM interfaces and WASAPI packets stay on their creating thread.
    // Stream format fixes the byte layout (two interleaved IEEE f32 samples per frame).
    unsafe {
        let enumerator: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let open = |id: &str, flags: u32| -> Result<IAudioClient> {
            let dev = enumerator.GetDevice(&HSTRING::from(id))?;
            let client: IAudioClient = dev.Activate(CLSCTX_ALL, None)?;
            let fmt = WAVEFORMATEX {
                wFormatTag: 3,
                nChannels: 2,
                nSamplesPerSec: 48000,
                nAvgBytesPerSec: 384000,
                nBlockAlign: 8,
                wBitsPerSample: 32,
                cbSize: 0,
            };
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
        let event = if mic { Some(Owned::new(CreateEventW(None, false, false, None)?)) } else { None };
        let input = open(&patch.from, if mic { AUDCLNT_STREAMFLAGS_EVENTCALLBACK } else { AUDCLNT_STREAMFLAGS_LOOPBACK })?;
        if let Some(handle) = &event {
            input.SetEventHandle(**handle)?;
        }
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
        output.Start()?;
        input.Start()?;
        let mut peak = 0f32;
        loop {
            {
                let mut c = params.lock().unwrap();
                if c.stop {
                    break;
                }
                strip.clone_from(&c.strip);
                voice.clone_from(&c.voice);
                c.ready = true;
                c.peak = c.peak.max(peak);
                peak = 0.;
            }
            while capture.GetNextPacketSize()? > 0 {
                let mut data = std::ptr::null_mut();
                let (mut frames, mut flags) = (0, 0);
                capture.GetBuffer(&mut data, &mut frames, &mut flags, None, None)?;
                let silent = flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 || data.is_null();
                for j in 0..frames as usize * 2 {
                    block[used] = if silent { 0. } else { data.cast::<f32>().add(j).read_unaligned() };
                    used += 1;
                    if used == SAMPLES {
                        processor.process(&mut block, &strip, mic.then_some(&voice));
                        if queue.len() > 5 * SAMPLES {
                            queue.drain(..SAMPLES);
                        }
                        for x in block {
                            peak = peak.max(x.abs());
                            queue.push_back(x)
                        }
                        used = 0;
                    }
                }
                capture.ReleaseBuffer(frames)?;
            }
            let count = capacity.saturating_sub(output.GetCurrentPadding()?).min((queue.len() / 2) as u32);
            if count > 0 {
                let dest = render.GetBuffer(count)?.cast::<f32>();
                for j in 0..2 * count as usize {
                    dest.add(j).write_unaligned(queue.pop_front().unwrap());
                }
                render.ReleaseBuffer(count, 0)?;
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
        let _ = output.Stop();
    }
    Ok(())
}
