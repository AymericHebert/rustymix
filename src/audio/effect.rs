//! A private, fixed-format host for the Windows real-time APO interface.
//! The worker already owns the PID and buffers. We don't register a class in
//! audiodg.exe or infer an owner from an APOInitSystemEffects processing mode.
use crate::dsp::{FRAMES, Processor, SAMPLES};
use crate::studio::Strip;
use std::cell::RefCell;
use windows::Win32::Media::Audio::Apo::*;
use windows::core::{ComObject, implement};

#[derive(Default)]
struct State {
    processor: Processor,
    strip: Strip,
}

// The host creates, updates, calls and releases this interface on one worker.
// Private interfaces never leave the worker, including through a class factory.
#[implement(IAudioProcessingObjectRT)]
struct Effect(RefCell<State>);

impl IAudioProcessingObjectRT_Impl for Effect_Impl {
    fn CalcInputFrames(&self, frames: u32) -> u32 {
        frames
    }
    fn CalcOutputFrames(&self, frames: u32) -> u32 {
        frames
    }
    fn APOProcess(
        &self,
        nin: u32,
        pin: *const *const APO_CONNECTION_PROPERTY,
        nout: u32,
        pout: *mut *mut APO_CONNECTION_PROPERTY,
    ) {
        if nin != 1 || nout != 1 || pin.is_null() || pout.is_null() {
            return;
        }
        // SAFETY: run() owns the two descriptors and a writable stereo block for this call.
        unsafe {
            let (Some(input), Some(output)) = ((*pin).as_ref(), (*pout).as_mut()) else { return };
            output.u32ValidFrameCount = 0;
            output.u32BufferFlags = BUFFER_INVALID;
            if input.u32ValidFrameCount != FRAMES as u32 || output.pBuffer == 0 || !(output.pBuffer as *mut f32).is_aligned()
            {
                return;
            }
            output.u32ValidFrameCount = FRAMES as u32;
            if input.u32BufferFlags == BUFFER_SILENT {
                output.u32BufferFlags = BUFFER_SILENT;
                if let Ok(mut state) = self.0.try_borrow_mut() {
                    state.processor = Processor::default();
                }
                return;
            }
            if input.u32BufferFlags != BUFFER_VALID || input.pBuffer == 0 {
                return;
            }
            if input.pBuffer != output.pBuffer {
                std::ptr::copy(input.pBuffer as *const f32, output.pBuffer as *mut f32, SAMPLES);
            }
            output.u32BufferFlags = BUFFER_VALID;
            if let Ok(mut state) = self.0.try_borrow_mut() {
                let State { processor, strip } = &mut *state;
                processor.process(&mut *(output.pBuffer as *mut [f32; SAMPLES]), strip, None);
            }
        }
    }
}

pub struct StreamEffect {
    object: ComObject<Effect>,
    rt: IAudioProcessingObjectRT,
}
impl StreamEffect {
    pub fn new() -> Self {
        let object = ComObject::new(Effect(RefCell::new(State::default())));
        let rt = object.to_interface();
        Self { object, rt }
    }
    pub fn run(&self, block: &mut [f32; SAMPLES], strip: &Strip) {
        // Only copy a changed profile outside the real-time callback.
        let mut state = self.object.get().0.borrow_mut();
        if state.strip != *strip {
            state.strip.clone_from(strip);
            state.processor = Processor::default();
        }
        drop(state);
        let input = APO_CONNECTION_PROPERTY {
            pBuffer: block.as_mut_ptr() as usize,
            u32ValidFrameCount: FRAMES as u32,
            u32BufferFlags: BUFFER_VALID,
            ..Default::default()
        };
        let mut output = input;
        unsafe { self.rt.APOProcess(1, &(&raw const input), 1, &mut (&raw mut output)) };
        if output.u32BufferFlags != BUFFER_VALID {
            block.fill(0.);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn simultaneous_profiles_are_independent_through_the_windows_apo_vtable() {
        let game = StreamEffect::new();
        let chat = StreamEffect::new();
        let mut cut = Strip::default();
        cut.eq.preamp = -12.;
        for _ in 0..3 {
            let mut a = [0.4; SAMPLES];
            let mut b = a;
            game.run(&mut a, &cut);
            chat.run(&mut b, &Strip::default());
            assert!((a[0] - 0.10047546).abs() < 1e-5);
            assert_eq!(b, [0.4; SAMPLES]);
        }
        cut.bypass = true;
        let mut a = [0.4; SAMPLES];
        game.run(&mut a, &cut);
        assert_eq!(a, [0.4; SAMPLES]);
    }
}
