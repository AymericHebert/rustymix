//! The COM object: one class, four interfaces (`IAudioProcessingObject`, `...RT`, `...Configuration`, and
//! `IAudioSystemEffects2` with its base), written by hand over the `windows` crate's vtable types.
//!
//! By hand, not with `#[implement]`, for two reasons: `IsInputFormatSupported` has to answer `S_FALSE` *and* hand back a
//! suggested format, which the generated glue (a `Result` that is either a value with `S_OK` or an error) cannot say, and
//! every entry point must catch a panic, which the generated glue does not do. From rustyeq, see `lib.rs`.
//!
//! Threads. The audio engine calls `Initialize`, `LockForProcess` and `UnlockForProcess` one at a time, and promises that
//! `APOProcess` never runs while a lock or unlock is. So the stream lives in an `UnsafeCell` that `LockForProcess` and
//! `UnlockForProcess` write and `APOProcess` uses, with no lock and no atomic in between: that promise is the whole
//! synchronisation. What the thread that follows the settings hands over goes through the stream's own `Control`.

use std::cell::UnsafeCell;
use std::ffi::c_void;
use std::mem::{offset_of, size_of};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::ptr::null_mut;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering, fence};

use rustymix_sound::place;
use rustymix_sound::stream::{self, Stream};
use windows::Win32::Foundation::{E_FAIL, E_INVALIDARG, E_NOINTERFACE, E_OUTOFMEMORY, E_POINTER, HANDLE, S_FALSE, S_OK};
use windows::Win32::Media::Audio::Apo::*;
use windows::Win32::Media::Audio::PKEY_AudioEndpoint_GUID;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemAlloc};
use windows::Win32::System::Variant::{VT_BSTR, VT_LPWSTR};
use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
use windows::core::{GUID, HRESULT, IUnknown, IUnknown_Vtbl, Interface};

use crate::follow::Follower;
use crate::media::{self, Fmt};
use crate::{CLSID, log};

/// Set by a test to see a panic on the audio thread turn into sound that passes through.
#[cfg(test)]
static FORCE_PANIC: AtomicBool = AtomicBool::new(false);

/// The effect that was in the slot before us, which runs first.
struct Chain {
    apo: IAudioProcessingObject,
    rt: IAudioProcessingObjectRT,
    cfg: IAudioProcessingObjectConfiguration,
}

/// What the audio thread touches. Written only by `Initialize`, `LockForProcess` and `UnlockForProcess`.
#[derive(Default)]
struct Rt {
    locked: bool,
    /// `None` for a layout that cannot be processed: the sound then only passes through.
    stream: Option<Stream>,
    channels: usize,
    max_frames: usize,
    chain: Option<Chain>,
    follower: Option<Follower>,
}

struct RtCell(UnsafeCell<Rt>);
// SAFETY: see the module comment: the audio engine never runs APOProcess at the same time as a lock or unlock.
unsafe impl Sync for RtCell {}

/// What only the control methods touch.
struct Config {
    initialized: bool,
    guid: Option<String>,
    lost_effect: bool,
    format: Option<Fmt>,
}

#[repr(C)]
pub struct Apo {
    // one pointer per interface, in this order, back to back: a method called through interface N finds the object by
    // stepping back N pointers
    apo: *const IAudioProcessingObject_Vtbl,
    rt_if: *const IAudioProcessingObjectRT_Vtbl,
    cfg_if: *const IAudioProcessingObjectConfiguration_Vtbl,
    fx: *const IAudioSystemEffects2_Vtbl,
    /// The non-delegating IUnknown (COM aggregation): the audio engine creates effects inside an object of its own and
    /// holds this one to control the inner object's lifetime. Index 4.
    inner: *const IUnknown_Vtbl,
    /// The controlling object when we were created aggregated: the IUnknown methods of the four interfaces go to it. Not
    /// reference-counted, as aggregation demands (it owns us, not the other way round).
    outer: *mut c_void,
    refs: AtomicU32,
    config: Mutex<Config>,
    rt: RtCell,
    /// A panic happened: from now on the instance only copies input to output.
    broken: AtomicBool,
}

impl Apo {
    /// A new object with one reference, which the caller owns. `outer` is the controlling IUnknown when the object is
    /// created aggregated (then the caller must hold it through `inner_unknown`), or null.
    pub fn create(outer: *mut c_void) -> *mut Apo {
        Box::into_raw(Box::new(Apo {
            apo: &APO_VT,
            rt_if: &RT_VT,
            cfg_if: &CFG_VT,
            fx: &FX_VT,
            inner: &INNER_VT,
            outer,
            refs: AtomicU32::new(1),
            config: Mutex::new(Config { initialized: false, guid: None, lost_effect: false, format: None }),
            rt: RtCell(UnsafeCell::new(Rt::default())),
            broken: AtomicBool::new(false),
        }))
    }

    fn rt(&self) -> *mut Rt {
        self.rt.0.get()
    }

    fn config(&self) -> std::sync::MutexGuard<'_, Config> {
        self.config.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// The object behind interface number `N`.
unsafe fn object<const N: usize>(this: *mut c_void) -> *mut Apo {
    // SAFETY: the caller got `this` from one of our vtable pointers, which sit at index N of an `Apo`.
    unsafe { (this as *mut *const c_void).sub(N) as *mut Apo }
}

/// Runs a COM method's body; a panic marks the instance broken and answers `E_FAIL`.
fn guard(a: &Apo, f: impl FnOnce() -> HRESULT) -> HRESULT {
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(h) => h,
        Err(_) => {
            a.broken.store(true, Ordering::Relaxed);
            E_FAIL
        }
    }
}

// ---- IUnknown ----------------------------------------------------------------------------------------------------

/// Answers a query for any of our interfaces with a pointer to the right vtable slot. None for other ids.
unsafe fn query(a: *mut Apo, iid: &GUID) -> Option<*mut c_void> {
    let slot = if *iid == IUnknown::IID || *iid == IAudioProcessingObject::IID {
        0
    } else if *iid == IAudioProcessingObjectRT::IID {
        1
    } else if *iid == IAudioProcessingObjectConfiguration::IID {
        2
    } else if *iid == IAudioSystemEffects::IID || *iid == IAudioSystemEffects2::IID {
        3
    } else {
        return None;
    };
    // SAFETY: `a` is a live object; the four interface pointers are its first four fields.
    Some(unsafe { (a as *mut *const c_void).add(slot) as *mut c_void })
}

/// `QueryInterface` for code that holds the object itself (the class factory).
///
/// # Safety
/// `a` is a live object, and `iid` and `out` are null or valid.
pub unsafe fn query_interface(a: *mut Apo, iid: *const GUID, out: *mut *mut c_void) -> HRESULT {
    if iid.is_null() || out.is_null() {
        return E_POINTER;
    }
    // SAFETY: both pointers were checked, `a` is live.
    unsafe {
        *out = null_mut();
        match query(a, &*iid) {
            Some(p) => {
                (*a).refs.fetch_add(1, Ordering::Relaxed);
                *out = p;
                S_OK
            }
            None => E_NOINTERFACE,
        }
    }
}

/// The controlling object's IUnknown, when we are aggregated.
unsafe fn outer_vtbl(a: *mut Apo) -> Option<(*mut c_void, &'static IUnknown_Vtbl)> {
    // SAFETY: `a` is live; an outer pointer is a COM object, whose first field is its vtable.
    unsafe {
        let o = (*a).outer;
        (!o.is_null()).then(|| (o, &**(o as *const *const IUnknown_Vtbl)))
    }
}

unsafe extern "system" fn qi<const N: usize>(this: *mut c_void, iid: *const GUID, out: *mut *mut c_void) -> HRESULT {
    // SAFETY: `this` is one of our interface pointers; an aggregated object answers through its controlling object.
    unsafe {
        let a = object::<N>(this);
        match outer_vtbl(a) {
            Some((o, vt)) => (vt.QueryInterface)(o, iid, out),
            None => query_interface(a, iid, out),
        }
    }
}

unsafe extern "system" fn add_ref<const N: usize>(this: *mut c_void) -> u32 {
    // SAFETY: as above.
    unsafe {
        let a = object::<N>(this);
        match outer_vtbl(a) {
            Some((o, vt)) => (vt.AddRef)(o),
            None => (*a).refs.fetch_add(1, Ordering::Relaxed) + 1,
        }
    }
}

/// Drops one reference; the last one frees the object (and with it the chain and the follower thread).
///
/// # Safety
/// `a` is a live object and the caller owns one of its references.
pub unsafe fn release(a: *mut Apo) -> u32 {
    // SAFETY: the caller owns a reference, so the object is live.
    unsafe {
        let n = (*a).refs.fetch_sub(1, Ordering::Release) - 1;
        if n == 0 {
            fence(Ordering::Acquire);
            // a panic while tearing down would unwind into the audio engine: leak instead
            let _ = catch_unwind(AssertUnwindSafe(|| drop(Box::from_raw(a))));
        }
        n
    }
}

unsafe extern "system" fn release_n<const N: usize>(this: *mut c_void) -> u32 {
    // SAFETY: as above.
    unsafe {
        let a = object::<N>(this);
        match outer_vtbl(a) {
            Some((o, vt)) => (vt.Release)(o),
            None => release(a),
        }
    }
}

const fn unknown<const N: usize>() -> IUnknown_Vtbl {
    IUnknown_Vtbl { QueryInterface: qi::<N>, AddRef: add_ref::<N>, Release: release_n::<N> }
}

/// Index of the non-delegating IUnknown among the object's vtable pointers.
const INNER: usize = 4;

/// The non-delegating IUnknown, for the object that aggregates us: IUnknown is this pointer itself; the other interfaces
/// are ours, each AddRef'd through itself (which goes to the controlling object, as aggregation's rules say).
static INNER_VT: IUnknown_Vtbl = IUnknown_Vtbl { QueryInterface: inner_qi, AddRef: inner_add_ref, Release: inner_release };

/// The non-delegating IUnknown pointer of an object.
///
/// # Safety
/// `a` is a live object.
pub unsafe fn inner_unknown(a: *mut Apo) -> *mut c_void {
    // SAFETY: the vtable pointers are the object's first fields.
    unsafe { (a as *mut *const c_void).add(INNER) as *mut c_void }
}

unsafe extern "system" fn inner_qi(this: *mut c_void, iid: *const GUID, out: *mut *mut c_void) -> HRESULT {
    if iid.is_null() || out.is_null() {
        return E_POINTER;
    }
    // SAFETY: `this` is our non-delegating IUnknown, `iid` and `out` were checked.
    unsafe {
        let a = object::<INNER>(this);
        *out = null_mut();
        if *iid == IUnknown::IID {
            (*a).refs.fetch_add(1, Ordering::Relaxed);
            *out = this;
            return S_OK;
        }
        match query(a, &*iid) {
            Some(p) => {
                // through the interface's own AddRef: the controlling object's count, when there is one
                let vt = &**(p as *const *const IUnknown_Vtbl);
                (vt.AddRef)(p);
                *out = p;
                S_OK
            }
            None => E_NOINTERFACE,
        }
    }
}

unsafe extern "system" fn inner_add_ref(this: *mut c_void) -> u32 {
    // SAFETY: `this` is our non-delegating IUnknown.
    unsafe { (*object::<INNER>(this)).refs.fetch_add(1, Ordering::Relaxed) + 1 }
}

unsafe extern "system" fn inner_release(this: *mut c_void) -> u32 {
    // SAFETY: as above; the caller owns a reference.
    unsafe { release(object::<INNER>(this)) }
}

// ---- IAudioProcessingObject --------------------------------------------------------------------------------------

static APO_VT: IAudioProcessingObject_Vtbl = IAudioProcessingObject_Vtbl {
    base__: unknown::<0>(),
    Reset: m_reset,
    GetLatency: m_get_latency,
    GetRegistrationProperties: m_get_registration_properties,
    Initialize: m_initialize,
    IsInputFormatSupported: m_is_input_format_supported,
    IsOutputFormatSupported: m_is_output_format_supported,
    GetInputChannelCount: m_get_input_channel_count,
};

unsafe extern "system" fn m_reset(this: *mut c_void) -> HRESULT {
    // SAFETY: `this` is our interface 0.
    let a = unsafe { &*object::<0>(this) };
    guard(a, || S_OK)
}

unsafe extern "system" fn m_get_latency(this: *mut c_void, out: *mut i64) -> HRESULT {
    // SAFETY: `this` is our interface 0.
    let a = unsafe { &*object::<0>(this) };
    guard(a, || {
        if out.is_null() {
            return E_POINTER;
        }
        // SAFETY: the chain is only changed by Initialize, never at the same time as this.
        let chain = unsafe { (*a.rt()).chain.as_ref() };
        // we add nothing: our filters run in the buffer they are given, with no delay
        let latency = chain.and_then(|c| unsafe { c.apo.GetLatency() }.ok()).unwrap_or(0);
        // SAFETY: `out` was checked.
        unsafe { *out = latency };
        S_OK
    })
}

unsafe extern "system" fn m_get_registration_properties(this: *mut c_void, out: *mut *mut APO_REG_PROPERTIES) -> HRESULT {
    // SAFETY: `this` is our interface 0.
    let a = unsafe { &*object::<0>(this) };
    guard(a, || {
        if out.is_null() {
            return E_POINTER;
        }
        // SAFETY: allocated for the caller, who frees it with CoTaskMemFree; every field is plain data.
        unsafe {
            let p = CoTaskMemAlloc(size_of::<APO_REG_PROPERTIES>()) as *mut APO_REG_PROPERTIES;
            if p.is_null() {
                return E_OUTOFMEMORY;
            }
            let mut r: APO_REG_PROPERTIES = std::mem::zeroed();
            r.clsid = CLSID;
            r.Flags = APO_FLAG(APO_FLAG_INPLACE.0 | APO_FLAG_FRAMESPERSECOND_MUST_MATCH.0 | APO_FLAG_BITSPERSAMPLE_MUST_MATCH.0 | APO_FLAG_SAMPLESPERFRAME_MUST_MATCH.0);
            copy_wide(&mut r.szFriendlyName, place::NAME);
            copy_wide(&mut r.szCopyrightInfo, "RustyMix");
            r.u32MajorVersion = 1;
            r.u32MinorVersion = 0;
            r.u32MinInputConnections = 1;
            r.u32MaxInputConnections = 1;
            r.u32MinOutputConnections = 1;
            r.u32MaxOutputConnections = 1;
            r.u32MaxInstances = u32::MAX;
            r.u32NumAPOInterfaces = 1;
            r.iidAPOInterfaceList[0] = IAudioProcessingObject::IID;
            p.write(r);
            *out = p;
        }
        S_OK
    })
}

fn copy_wide(dst: &mut [u16; 256], s: &str) {
    for (d, c) in dst.iter_mut().zip(s.encode_utf16().take(255)) {
        *d = c;
    }
}

/// The endpoint's id out of the property store the audio engine gives at `Initialize`.
fn endpoint_guid(store: &IPropertyStore) -> Option<String> {
    // SAFETY: GetValue fills a PROPVARIANT, which clears itself when dropped; a VT_LPWSTR holds a valid wide string.
    unsafe {
        let pv = store.GetValue(&PKEY_AudioEndpoint_GUID).ok()?;
        let v = &pv.Anonymous.Anonymous;
        match pv.vt() {
            VT_LPWSTR => v.Anonymous.pwszVal.to_string().ok(), // what the audio engine stores
            VT_BSTR => Some(v.Anonymous.bstrVal.to_string()),
            _ => None,
        }
    }
}

/// Makes the effect that was in the slot before, initialized with the same data we got. `Err` if there is one that fails.
fn load_chain(guid: &str, data: &[u8]) -> Result<Option<Chain>, ()> {
    let key = windows_registry::LOCAL_MACHINE.open(format!(r"{}\{guid}", place::DEVICES));
    let Some(class) = key.and_then(|k| k.get_string(place::ORIGINAL)).ok().filter(|s| !s.is_empty()) else { return Ok(None) };
    let class = GUID::try_from(class.trim_matches(['{', '}'])).map_err(|_| ())?;
    if class == CLSID {
        return Err(()); // ourselves: a loop
    }
    // SAFETY: COM calls on interfaces we own; a failure on any step drops what was made.
    unsafe {
        let make = || -> windows::core::Result<Chain> {
            let apo: IAudioProcessingObject = CoCreateInstance(&class, None, CLSCTX_INPROC_SERVER)?;
            let rt = apo.cast::<IAudioProcessingObjectRT>()?;
            let cfg = apo.cast::<IAudioProcessingObjectConfiguration>()?;
            apo.Initialize(data)?;
            Ok(Chain { apo, rt, cfg })
        };
        make().map(Some).map_err(|e| log(|| format!("effect {class:?}: {e}")))
    }
}

unsafe extern "system" fn m_initialize(this: *mut c_void, cb: u32, data: *const u8) -> HRESULT {
    // SAFETY: `this` is our interface 0.
    let a = unsafe { &*object::<0>(this) };
    guard(a, || {
        let mut cfg = a.config();
        if cfg.initialized {
            return APOERR_ALREADY_INITIALIZED;
        }
        if data.is_null() {
            return E_POINTER;
        }
        if (cb as usize) < size_of::<APOInitBaseStruct>() {
            return E_INVALIDARG;
        }
        // SAFETY: `cb` bytes at `data` are the caller's; only fields inside both `cb` and the struct's own `cbSize` are read.
        let (guid, bytes) = unsafe {
            let base = (data as *const APOInitBaseStruct).read_unaligned();
            let known = (cb as usize).min(base.cbSize as usize);
            let end = offset_of!(APOInitSystemEffects, pAPOEndpointProperties) + size_of::<usize>();
            // all three system-effects structs start the same way, up to the endpoint's property store
            let guid = (known >= end && (data as usize).is_multiple_of(std::mem::align_of::<APOInitSystemEffects>()))
                .then(|| (*(data as *const APOInitSystemEffects)).pAPOEndpointProperties.as_ref().and_then(endpoint_guid))
                .flatten();
            (guid, std::slice::from_raw_parts(data, cb as usize))
        };
        let guid = guid.and_then(|g| place::guid(&g));
        let chain = guid.as_ref().map_or(Ok(None), |g| load_chain(g, bytes));
        log(|| format!("Initialize {guid:?}, chain {:?}", chain.as_ref().map(Option::is_some)));
        cfg.guid = guid;
        cfg.lost_effect = chain.is_err();
        // SAFETY: nothing is processing yet.
        unsafe { (*a.rt()).chain = chain.ok().flatten() };
        cfg.initialized = true;
        S_OK
    })
}

unsafe extern "system" fn m_is_input_format_supported(this: *mut c_void, opp: *mut c_void, req: *mut c_void, out: *mut *mut c_void) -> HRESULT {
    // SAFETY: `this` is our interface 0.
    let a = unsafe { &*object::<0>(this) };
    guard(a, || {
        let hr = unsafe { format_supported(a, true, opp, req, out) };
        log(|| format!("IsInputFormatSupported {:?} -> {hr:?}", unsafe { IAudioMediaType::from_raw_borrowed(&req) }.and_then(media::read)));
        hr
    })
}

unsafe extern "system" fn m_is_output_format_supported(this: *mut c_void, opp: *mut c_void, req: *mut c_void, out: *mut *mut c_void) -> HRESULT {
    // SAFETY: `this` is our interface 0.
    let a = unsafe { &*object::<0>(this) };
    guard(a, || {
        let hr = unsafe { format_supported(a, false, opp, req, out) };
        log(|| format!("IsOutputFormatSupported {:?} -> {hr:?}", unsafe { IAudioMediaType::from_raw_borrowed(&req) }.and_then(media::read)));
        hr
    })
}

/// Both format questions. `S_OK` with the requested format when it is float32 (the chain agreeing first), `S_FALSE` with
/// the float32 format of the same rate and channels when it is not, an error when nothing would do.
unsafe fn format_supported(a: &Apo, input: bool, opp: *mut c_void, req: *mut c_void, out: *mut *mut c_void) -> HRESULT {
    if out.is_null() {
        return E_POINTER;
    }
    // SAFETY: `out` was checked; the interface pointers are the caller's, valid for the call.
    unsafe {
        *out = null_mut();
        let Some(requested) = IAudioMediaType::from_raw_borrowed(&req) else { return E_POINTER };
        let mut accepted = requested.clone();
        let mut hr = S_OK;
        if let Some(c) = (*a.rt()).chain.as_ref() {
            let vt = Interface::vtable(&c.apo);
            let ask = if input { vt.IsInputFormatSupported } else { vt.IsOutputFormatSupported };
            let mut sup: *mut c_void = null_mut();
            hr = ask(Interface::as_raw(&c.apo), opp, req, &mut sup);
            let suggested = (!sup.is_null()).then(|| IAudioMediaType::from_raw(sup));
            if hr.is_err() {
                return hr;
            }
            if let Some(s) = suggested {
                accepted = s;
            }
        }
        let Some(f) = media::read(&accepted) else { return APOERR_FORMAT_NOT_SUPPORTED };
        // What goes in comes out: a rate or number of channels unlike the other end's (if it is known yet) cannot be had. Said
        // here, Windows offers the program the other end's; found out when locking, the program would get no sound at all.
        let opposite = IAudioMediaType::from_raw_borrowed(&opp).and_then(media::read);
        if let Some(o) = opposite.filter(|o| o.rate > 0 && o.channels > 0 && (o.rate, o.channels) != (f.rate, f.channels)) {
            *out = media::media_type(o.as_float32()).into_raw();
            return S_FALSE;
        }
        if f.is_supported() {
            *out = accepted.into_raw();
            return hr;
        }
        if f.rate == 0 || f.channels == 0 {
            return APOERR_FORMAT_NOT_SUPPORTED;
        }
        *out = media::media_type(f.as_float32()).into_raw();
        S_FALSE
    }
}

unsafe extern "system" fn m_get_input_channel_count(this: *mut c_void, out: *mut u32) -> HRESULT {
    // SAFETY: `this` is our interface 0.
    let a = unsafe { &*object::<0>(this) };
    guard(a, || {
        if out.is_null() {
            return E_POINTER;
        }
        match a.config().format {
            Some(f) => {
                // SAFETY: `out` was checked.
                unsafe { *out = f.channels as u32 };
                S_OK
            }
            None => APOERR_NOT_INITIALIZED,
        }
    })
}

// ---- IAudioProcessingObjectConfiguration -------------------------------------------------------------------------

static CFG_VT: IAudioProcessingObjectConfiguration_Vtbl = IAudioProcessingObjectConfiguration_Vtbl {
    base__: unknown::<2>(),
    LockForProcess: m_lock,
    UnlockForProcess: m_unlock,
};

unsafe extern "system" fn m_lock(
    this: *mut c_void,
    nin: u32,
    pin: *const *const APO_CONNECTION_DESCRIPTOR,
    nout: u32,
    pout: *const *const APO_CONNECTION_DESCRIPTOR,
) -> HRESULT {
    // SAFETY: `this` is our interface 2.
    let a = unsafe { &*object::<2>(this) };
    guard(a, || {
        let hr = unsafe { lock(a, nin, pin, nout, pout) };
        log(|| format!("LockForProcess {:?} -> {hr:?}", a.config().format));
        hr
    })
}

unsafe fn lock(
    a: &Apo,
    nin: u32,
    pin: *const *const APO_CONNECTION_DESCRIPTOR,
    nout: u32,
    pout: *const *const APO_CONNECTION_DESCRIPTOR,
) -> HRESULT {
    if nin != 1 || nout != 1 {
        return APOERR_NUM_CONNECTIONS_INVALID;
    }
    if pin.is_null() || pout.is_null() {
        return E_POINTER;
    }
    // SAFETY: one descriptor each, valid for the call, as the audio engine's contract says; the lock/unlock/process
    // exclusion in the module comment makes the Rt access safe.
    unsafe {
        let (din, dout) = (*pin, *pout);
        if din.is_null() || dout.is_null() {
            return E_POINTER;
        }
        let (din, dout) = (&*din, &*dout);
        let fmt = |d: &APO_CONNECTION_DESCRIPTOR| (*d.pFormat).as_ref().and_then(media::read);
        let (Some(fin), Some(fout)) = (fmt(din), fmt(dout)) else { return APOERR_INVALID_CONNECTION_FORMAT };
        if !fin.same_sound(&fout) || !fout.is_supported() {
            return APOERR_FORMAT_NOT_SUPPORTED;
        }
        let rt = &mut *a.rt();
        if rt.locked {
            return APOERR_APO_LOCKED;
        }
        if let Some(c) = rt.chain.as_ref() {
            let hr = (Interface::vtable(&c.cfg).LockForProcess)(Interface::as_raw(&c.cfg), nin, pin, nout, pout);
            if hr.is_err() {
                return hr;
            }
        }
        let max_frames = din.u32MaxFrameCount.min(dout.u32MaxFrameCount).max(1) as usize;
        let channels = fout.channels as usize;
        let status = {
            let mut cfg = a.config();
            cfg.format = Some(fout);
            let status = place::Status {
                version: place::VERSION.into(),
                rate: fout.rate,
                channels: fout.channels as u32,
                lost_effect: cfg.lost_effect,
            };
            cfg.guid.clone().map(|g| (g, status))
        };
        rt.locked = true;
        rt.channels = channels;
        rt.max_frames = max_frames;
        let (stream, control) = stream::open(fout.rate, channels, max_frames).unzip();
        rt.stream = stream;
        // Without the thread there are no settings, and without settings the sound passes through.
        rt.follower = status.and_then(|(guid, status)| Follower::start(guid, status, control).ok());
    }
    S_OK
}

unsafe extern "system" fn m_unlock(this: *mut c_void) -> HRESULT {
    // SAFETY: `this` is our interface 2.
    let a = unsafe { &*object::<2>(this) };
    guard(a, || {
        // SAFETY: lock/unlock/process exclusion, see the module comment.
        unsafe {
            let rt = &mut *a.rt();
            rt.follower = None; // (waits for its thread)
            rt.stream = None;
            rt.locked = false;
            let mut hr = S_OK;
            if let Some(c) = rt.chain.as_ref() {
                hr = (Interface::vtable(&c.cfg).UnlockForProcess)(Interface::as_raw(&c.cfg));
            }
            hr
        }
    })
}

// ---- IAudioProcessingObjectRT ------------------------------------------------------------------------------------

static RT_VT: IAudioProcessingObjectRT_Vtbl = IAudioProcessingObjectRT_Vtbl {
    base__: unknown::<1>(),
    APOProcess: m_process,
    CalcInputFrames: m_calc_frames,
    CalcOutputFrames: m_calc_frames,
};

/// No rate change and no latency: as many frames in as out.
unsafe extern "system" fn m_calc_frames(_this: *mut c_void, frames: u32) -> u32 {
    frames
}

unsafe extern "system" fn m_process(
    this: *mut c_void,
    nin: u32,
    pin: *const *const APO_CONNECTION_PROPERTY,
    nout: u32,
    pout: *mut *mut APO_CONNECTION_PROPERTY,
) {
    // SAFETY: `this` is our interface 1; the properties and buffers are the audio engine's, valid for the call.
    unsafe {
        let a = &*object::<1>(this);
        if nin == 0 || nout == 0 || pin.is_null() || pout.is_null() || (*pin).is_null() || (*pout).is_null() {
            return;
        }
        let rt = &mut *a.rt();
        let _timed = crate::Timed::new();
        let filter = !a.broken.load(Ordering::Relaxed);
        if catch_unwind(AssertUnwindSafe(|| process(rt, filter, nin, pin, nout, pout))).is_err() {
            a.broken.store(true, Ordering::Relaxed);
            // with a chain it has run already, and its output is what we have; without, the input is the sound
            if rt.chain.is_none() {
                pass_through(rt, *pin, *pout);
            }
        }
    }
}

/// Makes the output property what the input one says and, when the buffers are two, copies the frames across.
unsafe fn pass_through(rt: &Rt, i: *const APO_CONNECTION_PROPERTY, o: *mut APO_CONNECTION_PROPERTY) {
    // SAFETY: the audio engine's properties and buffers, `max_frames` frames of `channels` samples at most.
    unsafe {
        let (inp, out) = (&*i, &mut *o);
        out.u32ValidFrameCount = inp.u32ValidFrameCount;
        out.u32BufferFlags = inp.u32BufferFlags;
        if inp.pBuffer != out.pBuffer && inp.u32BufferFlags != BUFFER_SILENT && inp.pBuffer != 0 && out.pBuffer != 0 {
            let n = (inp.u32ValidFrameCount as usize).min(rt.max_frames) * rt.channels;
            std::ptr::copy(inp.pBuffer as *const f32, out.pBuffer as *mut f32, n);
        }
    }
}

/// The real-time path. No allocation, no lock, no system call.
unsafe fn process(
    rt: &mut Rt,
    filter: bool,
    nin: u32,
    pin: *const *const APO_CONNECTION_PROPERTY,
    nout: u32,
    pout: *mut *mut APO_CONNECTION_PROPERTY,
) {
    // SAFETY: see `m_process`.
    unsafe {
        let o = *pout;
        match rt.chain.as_ref() {
            Some(c) => (Interface::vtable(&c.rt).APOProcess)(Interface::as_raw(&c.rt), nin, pin, nout, pout),
            None => pass_through(rt, *pin, o),
        }
        if !filter {
            return; // a broken instance only passes the sound on
        }
        #[cfg(test)]
        if FORCE_PANIC.load(Ordering::Relaxed) {
            panic!("forced panic (test)");
        }
        let Some(stream) = rt.stream.as_mut() else { return };
        let out = &mut *o;
        let frames = (out.u32ValidFrameCount as usize).min(rt.max_frames);
        if frames == 0 || out.pBuffer == 0 || !out.pBuffer.is_multiple_of(std::mem::align_of::<f32>()) {
            return;
        }
        let pcm = std::slice::from_raw_parts_mut(out.pBuffer as *mut f32, frames * rt.channels);
        let silent = out.u32BufferFlags == BUFFER_SILENT;
        if silent {
            // (what is in a silent buffer is undefined)
            pcm.fill(0.);
        } else if out.u32BufferFlags != BUFFER_VALID {
            return;
        }
        if stream.process(pcm, silent) {
            out.u32BufferFlags = BUFFER_VALID;
        }
    }
}

// ---- IAudioSystemEffects2 ----------------------------------------------------------------------------------------

static FX_VT: IAudioSystemEffects2_Vtbl =
    IAudioSystemEffects2_Vtbl { base__: IAudioSystemEffects_Vtbl { base__: unknown::<3>() }, GetEffectsList: m_effects_list };

/// We offer no named effects: an empty list.
unsafe extern "system" fn m_effects_list(this: *mut c_void, ids: *mut *mut GUID, count: *mut u32, _event: HANDLE) -> HRESULT {
    // SAFETY: `this` is our interface 3.
    let a = unsafe { &*object::<3>(this) };
    guard(a, || {
        if ids.is_null() || count.is_null() {
            return E_POINTER;
        }
        // SAFETY: both checked.
        unsafe {
            *ids = null_mut();
            *count = 0;
        }
        S_OK
    })
}

#[cfg(test)]
mod tests;
