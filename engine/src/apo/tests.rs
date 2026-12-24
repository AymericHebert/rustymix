//! The COM object as Windows' audio engine uses it, but in this process and with no device.
use super::*;
use rustymix_sound::Settings;
use std::mem::ManuallyDrop;
use std::sync::Mutex;
use windows::Win32::System::Com::IClassFactory;

const FRAMES: usize = 480;
/// The panic switch is shared.
static ONE: Mutex<()> = Mutex::new(());

fn create() -> IAudioProcessingObject {
    let mut p = null_mut();
    unsafe {
        crate::DllGetClassObject(&CLSID, &IClassFactory::IID, &mut p).unwrap();
        let apo: IAudioProcessingObject = IClassFactory::from_raw(p).CreateInstance(None::<&IUnknown>).unwrap();
        let init = APOInitBaseStruct { cbSize: size_of::<APOInitBaseStruct>() as u32, clsid: CLSID };
        apo.Initialize(std::slice::from_raw_parts((&raw const init).cast(), size_of_val(&init))).unwrap();
        apo
    }
}
fn format(rate: u32, channels: u16) -> Fmt {
    Fmt { rate, channels, bits: 32, float: true, mask: 0 }
}
fn with_locked(apo: &IAudioProcessingObject, f: Fmt, then: impl FnOnce(&IAudioProcessingObjectRT)) {
    let end = |mask| APO_CONNECTION_DESCRIPTOR {
        Type: APO_CONNECTION_BUFFER_TYPE_EXTERNAL,
        pBuffer: 0,
        u32MaxFrameCount: FRAMES as u32,
        pFormat: ManuallyDrop::new(Some(media::media_type(Fmt { mask, ..f }))),
        u32Signature: 0,
    };
    // One end with a speaker layout and one without, as with a program that records.
    let (mut a, mut b) = (end(3), end(0));
    let control: IAudioProcessingObjectConfiguration = apo.cast().unwrap();
    unsafe {
        control.LockForProcess(&[&a], &[&b]).unwrap();
        assert!(control.LockForProcess(&[&a], &[&b]).is_err(), "twice");
        then(&apo.cast().unwrap());
        control.UnlockForProcess().unwrap();
        ManuallyDrop::drop(&mut a.pFormat);
        ManuallyDrop::drop(&mut b.pFormat);
    }
}
/// One buffer through the object, from one place in memory to another. Gives the flags it came out with.
fn run(rt: &IAudioProcessingObjectRT, input: &[f32], output: &mut [f32], channels: usize, flags: APO_BUFFER_FLAGS) -> APO_BUFFER_FLAGS {
    let end = |p, flags| APO_CONNECTION_PROPERTY {
        pBuffer: p,
        u32ValidFrameCount: (input.len() / channels) as u32,
        u32BufferFlags: flags,
        u32Signature: 0,
    };
    let (a, mut b) = (end(input.as_ptr() as usize, flags), end(output.as_mut_ptr() as usize, BUFFER_INVALID));
    unsafe { rt.APOProcess(1, &(&raw const a), 1, &mut (&raw mut b)) };
    b.u32BufferFlags
}
/// Gives the object an EQ as the settings file would.
fn halve(apo: &IAudioProcessingObject, f: Fmt) {
    let (stream, mut control) = stream::open(f.rate, f.channels as usize, FRAMES).unwrap();
    let mut settings = Settings::default();
    settings.strip.eq.preamp = -6.0206;
    control.set(settings);
    unsafe { (*(*object::<0>(apo.as_raw())).rt()).stream = Some(stream) };
}

#[test]
fn sound_passes_through_or_is_processed() {
    let _one = ONE.lock();
    for f in [format(48000, 2), format(16000, 1), format(44100, 6)] {
        let n = f.channels as usize;
        let apo = create();
        with_locked(&apo, f, |rt| {
            let input = vec![0.5; 160 * n];
            let mut output = vec![9.; 160 * n];
            assert_eq!(run(rt, &input, &mut output, n, BUFFER_VALID), BUFFER_VALID);
            assert_eq!(output, input);
            assert_eq!(run(rt, &input, &mut output, n, BUFFER_SILENT), BUFFER_SILENT);
            halve(&apo, f);
            for _ in 0..10 {
                output.fill(9.);
                run(rt, &input, &mut output, n, BUFFER_VALID);
            }
            assert!(output.iter().all(|x| (x - 0.25).abs() < 1e-3), "{output:?}");
        });
    }
}

#[test]
fn more_channels_than_it_can_process_still_sound() {
    let _one = ONE.lock();
    with_locked(&create(), format(48000, 16), |rt| {
        let (input, mut output) = (vec![0.5; 1600], vec![0.; 1600]);
        run(rt, &input, &mut output, 16, BUFFER_VALID);
        assert_eq!(output, input);
    });
}

#[test]
fn a_panic_leaves_the_sound_as_it_was() {
    let _one = ONE.lock();
    let (apo, f) = (create(), format(48000, 2));
    with_locked(&apo, f, |rt| {
        halve(&apo, f);
        let (input, mut output) = (vec![0.5; 960], vec![0.; 960]);
        FORCE_PANIC.store(true, Ordering::Relaxed);
        assert_eq!(run(rt, &input, &mut output, 2, BUFFER_VALID), BUFFER_VALID);
        FORCE_PANIC.store(false, Ordering::Relaxed);
        assert_eq!(output, input);
        // From then on it keeps out of the way.
        output.fill(0.);
        run(rt, &input, &mut output, 2, BUFFER_VALID);
        assert_eq!(output, input);
    });
}

#[test]
fn other_formats_are_answered_with_float() {
    let apo = create();
    let ask = |f: Fmt, other: Fmt| {
        let (wanted, other, mut out) = (media::media_type(f), media::media_type(other), null_mut());
        let hr = unsafe {
            (Interface::vtable(&apo).IsInputFormatSupported)(apo.as_raw(), other.as_raw(), wanted.as_raw(), &mut out)
        };
        (hr, (!out.is_null()).then(|| media::read(&unsafe { IAudioMediaType::from_raw(out) }).unwrap()))
    };
    let good = format(48000, 2);
    let short = Fmt { bits: 16, float: false, ..good };
    assert_eq!(ask(good, good), (S_OK, Some(good)));
    assert_eq!(ask(good, short), (S_OK, Some(good)));
    assert_eq!(ask(short, good), (S_FALSE, Some(good)));
    // It cannot turn one channel into two, or one rate into another.
    assert_eq!(ask(format(48000, 1), good), (S_FALSE, Some(good)));
    assert_eq!(ask(format(16000, 2), good), (S_FALSE, Some(good)));
}

#[test]
fn it_can_live_inside_another_object() {
    // As Windows creates it: asked for IUnknown with an owner, whose methods the interfaces then use.
    #[windows::core::implement(windows::Win32::System::Com::IAgileObject)]
    struct Owner;
    impl windows::Win32::System::Com::IAgileObject_Impl for Owner_Impl {}
    let owner: windows::Win32::System::Com::IAgileObject = Owner.into();
    let owner: IUnknown = owner.cast().unwrap();
    unsafe {
        let mut p = null_mut();
        crate::DllGetClassObject(&CLSID, &IClassFactory::IID, &mut p).unwrap();
        let factory = IClassFactory::from_raw(p);
        assert!(factory.CreateInstance::<_, IAudioProcessingObject>(&owner).is_err());
        let inner: IUnknown = factory.CreateInstance(&owner).unwrap();
        let apo: IAudioProcessingObject = inner.cast().unwrap();
        assert_eq!(apo.cast::<IUnknown>().unwrap().as_raw(), owner.as_raw());
        assert!(apo.GetRegistrationProperties().is_ok_and(|p| (*p).clsid == CLSID));
    }
}
