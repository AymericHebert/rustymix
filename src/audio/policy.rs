//! Windows per-app output preferences (the same private WinRT contract as EarTrumpet).
//! Never change the machine-wide default, or clear another application's preference.
use std::ffi::c_void;
use windows::Win32::Media::Audio::{EDataFlow, ERole, eCommunications, eConsole, eMultimedia, eRender};
use windows::Win32::System::WinRT::RoGetActivationFactory;
use windows::core::{GUID, HRESULT, HSTRING, IInspectable_Vtbl, IUnknown, Interface, Result};

#[repr(C)]
struct PolicyTable {
    inspectable: IInspectable_Vtbl,
    // Context, ringer, volume groups and chat APIs precede SetPersistedDefaultAudioEndpoint.
    reserved: [usize; 19],
    set: unsafe extern "system" fn(*mut c_void, u32, EDataFlow, ERole, *mut c_void) -> HRESULT,
    get: unsafe extern "system" fn(*mut c_void, u32, EDataFlow, ERole, *mut *mut c_void) -> HRESULT,
}
#[repr(transparent)]
#[derive(Clone)]
struct Policy<const IID: u128>(IUnknown);
// SAFETY: both Windows revisions expose the same vtable prefix through GetPersistedDefaultAudioEndpoint.
unsafe impl<const ID: u128> Interface for Policy<ID> {
    type Vtable = PolicyTable;
    const IID: GUID = GUID::from_u128(ID);
}
const CURRENT: u128 = 0xab3d4648_e242_459f_b02f_541c70306324;
const LEGACY: u128 = 0x2a59116d_6c4f_45e0_a74f_707e3fef9258;
type Preferences = std::collections::BTreeMap<String, [String; 3]>;
pub struct Router {
    factory: IUnknown,
    original: Preferences,
    pub changed: bool,
}
impl Router {
    pub fn open(original: Preferences) -> Result<Self> {
        let class = HSTRING::from("Windows.Media.Internal.AudioPolicyConfig");
        unsafe {
            let factory = RoGetActivationFactory::<Policy<CURRENT>>(&class)
                .map(|p| p.0)
                .or_else(|_| RoGetActivationFactory::<Policy<LEGACY>>(&class).map(|p| p.0))?;
            Ok(Self { factory, original, changed: false })
        }
    }
    // A process that closed before Quit no longer has a PID we can use to restore it.
    // Keep its old preferences until it opens an audio session on a later run.
    pub fn save(&mut self, shared: &crate::shared::Shared) {
        if self.changed {
            let mut s = shared.lock();
            s.config.studio.previous_outputs.clone_from(&self.original);
            s.dirty = true;
            self.changed = false;
        }
    }
    pub fn apply(&mut self, pid: u32, key: &str, id: &str) -> Result<()> {
        if id.is_empty() && !self.original.contains_key(key) {
            return Ok(());
        }
        let value = if id == crate::studio::DEFAULT {
            HSTRING::new()
        } else {
            HSTRING::from(format!(r"\\?\SWD#MMDEVAPI#{id}#{{e6327cad-dcec-4949-ae8a-991e976a79d2}}"))
        };
        // SAFETY: open retains the original interface pointer. An empty HSTRING is null,
        // which removes just this app's override. Get returns an owned HSTRING.
        unsafe {
            let this = self.factory.as_raw();
            let table = &**(this as *const *const PolicyTable);
            let roles = [eConsole, eMultimedia, eCommunications];
            let mut before: [HSTRING; 3] = Default::default();
            for (role, current) in roles.into_iter().zip(&mut before) {
                let hr = (table.get)(this, pid, eRender, role, (current as *mut HSTRING).cast());
                // ERROR_NOT_FOUND is returned on some versions when no override exists.
                if hr.0 as u32 != 0x80070490 {
                    hr.ok()?
                }
            }
            if !self.original.contains_key(key) {
                if before.iter().all(|v| v == &value) {
                    return Ok(());
                }
                self.original.insert(key.to_string(), before.clone().map(|v| v.to_string_lossy()));
                self.changed = true;
            }
            let originals = &self.original[key];
            for (i, role) in roles.into_iter().enumerate() {
                let saved = HSTRING::from(originals[i].as_str());
                let desired = if id.is_empty() { &saved } else { &value };
                if &before[i] != desired {
                    (table.set)(this, pid, eRender, role, std::mem::transmute_copy(desired)).ok()?;
                }
            }
            if id.is_empty() {
                self.original.remove(key);
                self.changed = true;
            }
        }
        Ok(())
    }
}
