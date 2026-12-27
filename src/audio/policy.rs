//! Windows per-app output preferences (the same private WinRT contract as EarTrumpet).
//! Never change the machine-wide default, or lose another application's preference.
use std::collections::HashSet;
use std::ffi::c_void;
use windows::Win32::Media::Audio::{EDataFlow, ERole, eCapture, eCommunications, eConsole, eMultimedia, eRender};
use windows::Win32::System::WinRT::RoGetActivationFactory;
use windows::core::{GUID, HRESULT, HSTRING, IInspectable_Vtbl, IUnknown, Interface, Result};

#[repr(C)]
struct PolicyTable {
    inspectable: IInspectable_Vtbl,
    // Context, ringer, volume groups and chat APIs precede SetPersistedDefaultAudioEndpoint.
    reserved: [usize; 19],
    set: unsafe extern "system" fn(*mut c_void, u32, EDataFlow, ERole, *mut c_void) -> HRESULT,
    get: unsafe extern "system" fn(*mut c_void, u32, EDataFlow, ERole, *mut *mut c_void) -> HRESULT,
    // What Reset in Windows' Volume mixer does.
    clear: unsafe extern "system" fn(*mut c_void) -> HRESULT,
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
const ROLES: [ERole; 3] = [eConsole, eMultimedia, eCommunications];

pub struct Router {
    factory: IUnknown,
    /// By program, what was chosen for it in Windows before RustyMix sent it somewhere (an empty one: nothing).
    original: Preferences,
    pub changed: bool,
    /// Processes that have their own output back while another program of the same name does not yet.
    done: HashSet<u32>,
}
impl Router {
    pub fn open(original: Preferences) -> Result<Self> {
        let class = HSTRING::from("Windows.Media.Internal.AudioPolicyConfig");
        unsafe {
            let factory = RoGetActivationFactory::<Policy<CURRENT>>(&class)
                .map(|p| p.0)
                .or_else(|_| RoGetActivationFactory::<Policy<LEGACY>>(&class).map(|p| p.0))?;
            Ok(Self { factory, original, changed: false, done: HashSet::new() })
        }
    }
    pub fn save(&mut self, shared: &crate::shared::Shared) {
        if self.changed {
            let mut s = shared.lock();
            s.config.studio.previous_outputs.clone_from(&self.original);
            s.dirty = true;
            self.changed = false;
        }
    }
    /// Sends the program `key`, running as `pid`, to the output `id`, or gives it its own back if that is empty.
    pub fn apply(&mut self, pid: u32, key: &str, id: &str) -> Result<()> {
        if id.is_empty() {
            let Some(outputs) = self.original.get(key) else { return Ok(()) };
            if !self.done.contains(&pid) {
                self.give(pid, outputs)?;
                self.done.insert(pid);
            }
            // (one that is closed, and has the same name, gets its own when it opens, or on Quit)
            if !chosen().iter().any(|c| c.differs(key, outputs)) {
                self.original.remove(key);
                self.changed = true;
            }
            return Ok(());
        }
        self.done.remove(&pid);
        let value = if id == crate::studio::DEFAULT {
            String::new()
        } else {
            format!(r"\\?\SWD#MMDEVAPI#{id}#{{e6327cad-dcec-4949-ae8a-991e976a79d2}}")
        };
        if !self.original.contains_key(key) {
            let mut before: [String; 3] = Default::default();
            for (role, output) in ROLES.into_iter().zip(&mut before) {
                *output = self.get(pid, eRender, role)?.to_string_lossy();
            }
            if before.iter().all(|v| v == &value) {
                return Ok(());
            }
            self.original.insert(key.to_string(), before);
            self.changed = true;
        }
        // Whoever has an app follow Windows' output wants that for good: a device it was tied to, perhaps by an earlier
        // RustyMix whose settings are gone, does not come back on Quit.
        if value.is_empty()
            && let Some(own) = self.original.get_mut(key).filter(|own| own.iter().any(|o| !o.is_empty()))
        {
            *own = Default::default();
            self.changed = true;
        }
        self.give(pid, &[value.clone(), value.clone(), value])
    }
    /// Quit: every program gets its own output back, open (`open`, by process) or not.
    pub fn give_back(&mut self, open: &[(u32, String)]) {
        let all = std::mem::take(&mut self.original);
        self.changed |= !all.is_empty();
        for (pid, key) in open {
            if let Some(outputs) = all.get(key)
                && let Err(e) = self.give(*pid, outputs)
            {
                log::warn!("the output of {key}: {e}");
            }
        }
        let mut chosen = chosen();
        let mut closed = false;
        for c in &mut chosen {
            if let Some((_, outputs)) = all.iter().find(|(key, outputs)| c.differs(key, outputs)) {
                closed = true;
                c.outputs[0] = outputs.clone();
            }
        }
        if closed && let Err(e) = self.choose_again(&chosen, open) {
            log::warn!("the outputs of closed apps: {e}");
            self.original = all;
        }
    }
    /// Windows takes a program's output back only through a process, which one that has closed no longer is. It would then stay
    /// where RustyMix sent it for good, whatever output is chosen in Windows. So all are cleared and then chosen again.
    fn choose_again(&self, chosen: &[Chosen], open: &[(u32, String)]) -> Result<()> {
        log::info!("giving closed apps their outputs back");
        // SAFETY: as in `get`.
        unsafe {
            let this = self.factory.as_raw();
            ((**(this as *const *const PolicyTable)).clear)(this).ok()?;
        }
        // (every one of them has to be tried)
        let mut result = Ok(());
        for c in chosen.iter().filter(|c| c.outputs.iter().flatten().any(|o| !o.is_empty())) {
            result = result.and(c.write());
            for (pid, _) in open.iter().filter(|(pid, _)| super::program(*pid, true).is_some_and(|path| path == c.path)) {
                for (flow, outputs) in [eRender, eCapture].into_iter().zip(&c.outputs) {
                    for (role, output) in ROLES.into_iter().zip(outputs).filter(|(_, output)| !output.is_empty()) {
                        result = result.and(self.set(*pid, flow, role, output));
                    }
                }
            }
        }
        result
    }
    fn give(&self, pid: u32, outputs: &[String; 3]) -> Result<()> {
        for (role, output) in ROLES.into_iter().zip(outputs) {
            if self.get(pid, eRender, role)? != *output {
                self.set(pid, eRender, role, output)?;
            }
        }
        Ok(())
    }
    fn get(&self, pid: u32, flow: EDataFlow, role: ERole) -> Result<HSTRING> {
        let mut current = HSTRING::new();
        // SAFETY: open retains the original interface pointer. Get returns an owned HSTRING.
        let hr = unsafe {
            let this = self.factory.as_raw();
            ((**(this as *const *const PolicyTable)).get)(this, pid, flow, role, (&raw mut current).cast())
        };
        // ERROR_NOT_FOUND is returned on some versions when no override exists.
        if hr.0 as u32 != 0x80070490 {
            hr.ok()?
        }
        Ok(current)
    }
    fn set(&self, pid: u32, flow: EDataFlow, role: ERole, output: &str) -> Result<()> {
        let output = HSTRING::from(output);
        // SAFETY: as in `get`. An empty HSTRING is null, which removes just this app's override.
        unsafe {
            let this = self.factory.as_raw();
            ((**(this as *const *const PolicyTable)).set)(this, pid, flow, role, std::mem::transmute_copy(&output)).ok()
        }
    }
}

/// Where Windows notes the devices chosen for programs: a key for each, with its path and a value for each role.
const CHOSEN: &str = r"Software\Microsoft\Multimedia\Audio\DefaultEndpoint";

/// The devices chosen for a program in Windows, or by RustyMix.
struct Chosen {
    name: String,
    path: String,
    /// To play and to record, by role.
    outputs: [[String; 3]; 2],
    /// What else Windows notes with each.
    kinds: [[String; 3]; 2],
}
fn value(flow: usize, role: usize) -> String {
    format!("{role:03}_{flow:03}")
}
fn chosen() -> Vec<Chosen> {
    let user = windows_registry::CURRENT_USER;
    let Ok(all) = user.open(CHOSEN) else { return Vec::new() };
    let read = |name: String| {
        let app = all.open(&name).ok()?;
        let each = |end: &str| {
            std::array::from_fn(|flow| {
                std::array::from_fn(|role| app.get_string(value(flow, role) + end).unwrap_or_default())
            })
        };
        Some(Chosen { path: app.get_string("").ok()?, outputs: each(""), kinds: each("_p"), name })
    };
    all.keys().into_iter().flatten().filter_map(read).collect()
}
impl Chosen {
    /// Whether this is the program `key`, and has another output than `outputs`.
    fn differs(&self, key: &str, outputs: &[String; 3]) -> bool {
        super::file_name(&self.path) == key && self.outputs[0] != *outputs
    }
    fn write(&self) -> Result<()> {
        let app = windows_registry::CURRENT_USER.create(format!(r"{CHOSEN}\{}", self.name))?;
        app.set_string("", &self.path)?;
        for flow in 0..2 {
            for role in 0..3 {
                let (output, kind) = (&self.outputs[flow][role], &self.kinds[flow][role]);
                if !output.is_empty() {
                    app.set_string(value(flow, role), output)?;
                }
                if !output.is_empty() && !kind.is_empty() {
                    app.set_string(value(flow, role) + "_p", kind)?;
                }
            }
        }
        Ok(())
    }
}
