//! RustyMix inside Windows' audio engine: a COM DLL that Windows loads for a device and runs on everything it plays or records.
//! The sound itself is `rustymix_sound::stream`. This crate is the COM class ([`apo`]), the formats it speaks ([`media`]) and
//! the thread that follows the settings file ([`follow`]).
//!
//! The COM part is adapted from rustyeq by Özer Güzel (gelenmedya), <https://github.com/gelenmedya/rustyeq>, MIT license.
//!
//! A panic must not reach Windows' audio process, so everything it calls is wrapped in `catch_unwind`. That needs a build that
//! unwinds: the `engine` profile, not `release`.
#![cfg(windows)]
#![allow(linker_messages)] // LNK4104: the Dll* functions are exported by name, which is what COM needs

mod apo;
mod follow;
mod media;

use rustymix_sound::place;
use std::ffi::c_void;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::ptr::null_mut;
use windows::Win32::Foundation::{CLASS_E_CLASSNOTAVAILABLE, CLASS_E_NOAGGREGATION, E_FAIL, E_POINTER, S_FALSE, S_OK};
use windows::Win32::System::Com::{IClassFactory, IClassFactory_Impl};
use windows::core::{BOOL, GUID, HRESULT, IUnknown, Interface, Ref, Result, implement};

const CLSID: GUID = GUID::from_u128(place::CLSID);

#[implement(IClassFactory)]
struct Factory;

impl IClassFactory_Impl for Factory_Impl {
    fn CreateInstance(&self, outer: Ref<IUnknown>, riid: *const GUID, ppv: *mut *mut c_void) -> Result<()> {
        if riid.is_null() || ppv.is_null() {
            return Err(E_POINTER.into());
        }
        // SAFETY: both pointers were checked.
        let iid = unsafe {
            *ppv = null_mut();
            *riid
        };
        // Windows creates every effect inside an object of its own, and drops one that refuses without a word. Then only
        // IUnknown may be asked for, and the non-delegating one is handed back.
        let outer = outer.as_ref().map_or(null_mut(), |o| o.as_raw());
        if !outer.is_null() && iid != IUnknown::IID {
            return Err(CLASS_E_NOAGGREGATION.into());
        }
        catch_unwind(AssertUnwindSafe(|| {
            let new = apo::Apo::create(outer);
            // SAFETY: `new` is live and held once by us. That reference goes to the caller, or is dropped after the query took
            // one of its own.
            unsafe {
                if !outer.is_null() {
                    *ppv = apo::inner_unknown(new);
                    return S_OK;
                }
                let hr = apo::query_interface(new, riid, ppv);
                apo::release(new);
                hr
            }
        }))
        .unwrap_or(E_FAIL)
        .ok()
    }
    fn LockServer(&self, _lock: BOOL) -> Result<()> {
        Ok(()) // never unloaded, see DllCanUnloadNow
    }
}

/// # Safety
/// Called by COM with valid pointers, or null.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DllGetClassObject(rclsid: *const GUID, riid: *const GUID, ppv: *mut *mut c_void) -> HRESULT {
    if rclsid.is_null() || riid.is_null() || ppv.is_null() {
        return E_POINTER;
    }
    catch_unwind(AssertUnwindSafe(|| unsafe {
        *ppv = null_mut();
        log(|| format!("asked for {:?}", *rclsid));
        if *rclsid != CLSID {
            return CLASS_E_CLASSNOTAVAILABLE;
        }
        IClassFactory::from(Factory).query(riid, ppv)
    }))
    .unwrap_or(E_FAIL)
}

/// Stays until the process ends: Windows' audio threads keep small things of ours (such as Fourier transform plans).
#[unsafe(no_mangle)]
pub extern "system" fn DllCanUnloadNow() -> HRESULT {
    S_FALSE
}

/// A few lines about what Windows asked, only if someone made the file to collect them. Never called on the audio thread.
fn log(message: impl FnOnce() -> String) {
    use std::io::Write;
    if let Ok(mut file) = std::fs::OpenOptions::new().append(true).open(place::data().join("engine.log"))
        && file.metadata().is_ok_and(|m| m.len() < 1 << 20)
    {
        let _ = writeln!(file, "{} {}", std::process::id(), message());
    }
}

/// (temporary) How long the work takes and how far apart the calls are, in microseconds.
struct Timed(std::time::Instant);
static LONGEST: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static APART: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static LAST: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static CALLS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static START: std::sync::LazyLock<std::time::Instant> = std::sync::LazyLock::new(std::time::Instant::now);
impl Timed {
    fn new() -> Self {
        use std::sync::atomic::Ordering::Relaxed;
        let now = START.elapsed().as_micros() as u64;
        let last = LAST.swap(now, Relaxed);
        if last > 0 {
            APART.fetch_max(now - last, Relaxed);
        }
        CALLS.fetch_add(1, Relaxed);
        Self(std::time::Instant::now())
    }
}
impl Drop for Timed {
    fn drop(&mut self) {
        LONGEST.fetch_max(self.0.elapsed().as_micros() as u64, std::sync::atomic::Ordering::Relaxed);
    }
}
fn timing() {
    use std::sync::atomic::Ordering::Relaxed;
    log(|| format!("timing: {} calls, longest work {} us, furthest apart {} us", CALLS.swap(0, Relaxed), LONGEST.swap(0, Relaxed), APART.swap(0, Relaxed)));
}
