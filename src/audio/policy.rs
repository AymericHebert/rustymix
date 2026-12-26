//! Windows per-app output preferences (the same private WinRT contract as EarTrumpet).
//! Never change the machine-wide default, or clear another application's preference.
use std::collections::HashMap;
use std::ffi::c_void;
use windows::Win32::Media::Audio::{EDataFlow, ERole, eCommunications, eConsole, eMultimedia, eRender};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::WinRT::RoGetActivationFactory;
use windows::core::{GUID, HRESULT, HSTRING, IInspectable_Vtbl, IUnknown, Interface, Owned, Result};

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
    /// By path, the last process of each program that was sent somewhere. Windows takes its output back only through a process,
    /// and as long as the handle is held that also works after the app has closed.
    held: HashMap<String, (u32, String, Owned<HANDLE>)>,
}
const ROLES: [ERole; 3] = [eConsole, eMultimedia, eCommunications];
impl Router {
    pub fn open(original: Preferences) -> Result<Self> {
        let class = HSTRING::from("Windows.Media.Internal.AudioPolicyConfig");
        unsafe {
            let factory = RoGetActivationFactory::<Policy<CURRENT>>(&class)
                .map(|p| p.0)
                .or_else(|_| RoGetActivationFactory::<Policy<LEGACY>>(&class).map(|p| p.0))?;
            Ok(Self { factory, original, changed: false, held: HashMap::new() })
        }
    }
    /// Quit: every app gets its own output back, whether it is still open (`open`, by process) or not.
    pub fn give_back(&mut self, open: impl IntoIterator<Item = (u32, String)>) {
        open.into_iter().for_each(|(pid, key)| self.hold(pid, &key));
        for key in self.original.keys().cloned().collect::<Vec<_>>() {
            if let Err(e) = self.release(&key) {
                log::warn!("the output of {key}: {e}");
            }
        }
    }
    fn hold(&mut self, pid: u32, key: &str) {
        if !self.held.values().any(|h| h.0 == pid)
            && let Some((process, path)) = super::program(pid)
            && super::file_name(&path) == key
        {
            self.held.insert(path, (pid, key.to_string(), process));
        }
    }
    /// Gives every program called `key` the output back that it had before.
    fn release(&mut self, key: &str) -> Result<()> {
        let Some(outputs) = self.original.get(key) else { return Ok(()) };
        let values = outputs.each_ref().map(|o| HSTRING::from(o.as_str()));
        for (pid, ..) in self.held.values().filter(|h| h.1 == key) {
            let before = self.chosen(*pid)?;
            self.choose(*pid, &before, &values)?;
        }
        // (one that has not run since RustyMix started)
        forget(key, outputs)?;
        self.original.remove(key);
        self.changed = true;
        Ok(())
    }
    /// The output chosen in Windows for a process's program, by role. Empty means none, so that it follows Windows' own.
    fn chosen(&self, pid: u32) -> Result<[HSTRING; 3]> {
        let mut result: [HSTRING; 3] = Default::default();
        for (role, current) in ROLES.into_iter().zip(&mut result) {
            // SAFETY: open retains the original interface pointer. Get returns an owned HSTRING.
            let hr = unsafe {
                let this = self.factory.as_raw();
                ((**(this as *const *const PolicyTable)).get)(this, pid, eRender, role, (current as *mut HSTRING).cast())
            };
            // ERROR_NOT_FOUND is returned on some versions when no override exists.
            if hr.0 as u32 != 0x80070490 {
                hr.ok()?
            }
        }
        Ok(result)
    }
    fn choose(&self, pid: u32, before: &[HSTRING; 3], values: &[HSTRING; 3]) -> Result<()> {
        for ((role, now), value) in ROLES.into_iter().zip(before).zip(values) {
            if now != value {
                // SAFETY: as above. An empty HSTRING is null, which removes just this app's override.
                unsafe {
                    let this = self.factory.as_raw();
                    ((**(this as *const *const PolicyTable)).set)(this, pid, eRender, role, std::mem::transmute_copy(value)).ok()?
                }
            }
        }
        Ok(())
    }
    /// What could not be given back is kept for the next time the app plays.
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
        self.hold(pid, key);
        if id.is_empty() {
            return self.release(key);
        }
        let value = if id == crate::studio::DEFAULT {
            HSTRING::new()
        } else {
            HSTRING::from(format!(r"\\?\SWD#MMDEVAPI#{id}#{{e6327cad-dcec-4949-ae8a-991e976a79d2}}"))
        };
        let before = self.chosen(pid)?;
        if !self.original.contains_key(key) {
            if before.iter().all(|v| v == &value) {
                return Ok(());
            }
            self.original.insert(key.to_string(), before.each_ref().map(|v| v.to_string_lossy()));
            self.changed = true;
        }
        self.choose(pid, &before, &[value.clone(), value.clone(), value])
    }
}

/// Where Windows keeps the outputs chosen for apps: a key for each program, with its path and a value for each role.
const CHOSEN: &str = r"Software\Microsoft\Multimedia\Audio\DefaultEndpoint";

/// Puts `outputs` back in Windows' own notes on the program `key`. An empty one means that none was chosen.
fn forget(key: &str, outputs: &[String; 3]) -> Result<()> {
    let user = windows_registry::CURRENT_USER;
    let Ok(all) = user.open(CHOSEN) else { return Ok(()) };
    for name in all.keys()? {
        let path = format!(r"{CHOSEN}\{name}");
        let is_it = |path: String| super::file_name(&path) == key;
        if !user.open(&path).and_then(|k| k.get_string("")).is_ok_and(is_it) {
            continue;
        }
        let app = user.options().read().write().open(&path)?;
        for (role, output) in outputs.iter().enumerate() {
            let value = format!("{role:03}_{:03}", eRender.0);
            match app.get_string(&value) {
                Ok(now) if now != *output => {}
                _ => continue,
            }
            if output.is_empty() {
                app.remove_value(&value)?;
                let _ = app.remove_value(format!("{value}_p"));
            } else {
                app.set_string(&value, output)?;
            }
        }
    }
    Ok(())
}
