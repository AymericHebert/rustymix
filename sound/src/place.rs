//! Where the engine inside Windows lives: its COM class, folders and registry keys. The engine reads them inside Windows'
//! audio process, the installer writes them as administrator and the app looks at them.
use std::path::PathBuf;

/// Raise this whenever `engine` or `sound` changes what the engine does. An installed engine with another number is offered
/// for an update, which needs the administrator once more, so leave it alone otherwise.
pub const VERSION: &str = "1";

pub const CLSID: u128 = 0x2a6e2bc9_93fd_4334_ae31_7bd13d26a7f7;
pub const NAME: &str = "RustyMix engine";
pub const DLL: &str = "rustymix_engine.dll";

/// Under HKLM. One subkey per device the engine is on, named by the device's GUID, with what is needed to undo it.
pub const DEVICES: &str = r"SOFTWARE\RustyMix\Engine\Devices";
/// The class that was in the effect slot, which the engine runs first and which is put back at the end. Empty for none.
pub const ORIGINAL: &str = "Original";

/// `{2A6E2BC9-…}`, as the registry writes classes.
pub fn clsid() -> String {
    braced(CLSID)
}
pub fn braced(id: u128) -> String {
    let h = format!("{id:032X}");
    format!("{{{}-{}-{}-{}-{}}}", &h[..8], &h[8..12], &h[12..16], &h[16..20], &h[20..])
}

fn folder(var: &str, fallback: &str) -> PathBuf {
    std::env::var_os(var).map_or_else(|| fallback.into(), PathBuf::from).join("RustyMix").join("engine")
}
/// Both the user and Windows' audio process may write here.
pub fn data() -> PathBuf {
    folder("ProgramData", r"C:\ProgramData")
}
pub fn program() -> PathBuf {
    folder("ProgramFiles", r"C:\Program Files")
}
/// What the app wants done to a device's sound: [`crate::Settings`] as JSON. Without the file the sound is left alone.
pub fn settings(guid: &str) -> PathBuf {
    data().join(format!("{guid}.json"))
}
/// What the engine last said about itself on a device: [`Status`] as JSON.
pub fn status(guid: &str) -> PathBuf {
    data().join("status").join(format!("{guid}.json"))
}

/// The GUID at the end of an endpoint's id, `{0.0.0.00000000}.{guid}`, in lower case. `None` for anything else, so that it is
/// safe to use in a path.
pub fn guid(endpoint: &str) -> Option<String> {
    let guid = endpoint.rsplit('.').next()?.to_ascii_lowercase();
    let form = |(i, c): (usize, char)| match i {
        0 => c == '{',
        37 => c == '}',
        9 | 14 | 19 | 24 => c == '-',
        _ => c.is_ascii_hexdigit(),
    };
    (guid.len() == 38 && guid.chars().enumerate().all(form)).then_some(guid)
}

#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Status {
    pub version: String,
    pub rate: u32,
    pub channels: u32,
    /// The device's own effect could not be started, and is missing from the sound.
    pub lost_effect: bool,
}

/// Writes beside and renames over, so nobody reads half a file.
pub fn write(path: &std::path::Path, value: &impl serde::Serialize) -> std::io::Result<()> {
    let part = path.with_extension("part");
    std::fs::write(&part, serde_json::to_vec(value)?)?;
    std::fs::rename(&part, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_real_guid_becomes_a_path() {
        let id = "{0.0.1.00000000}.{5A59A6B4-56F0-480E-B0B0-5E122F973FAE}";
        assert_eq!(guid(id).as_deref(), Some("{5a59a6b4-56f0-480e-b0b0-5e122f973fae}"));
        assert_eq!(guid(&guid(id).unwrap()), guid(id));
        for bad in ["", "@default", r"{0.0.0}.{..\..\..\windows-system32-aaaaaaaaaaaa}", "{0.0.0.00000000}.{5A59A6B4}"] {
            assert_eq!(guid(bad), None, "{bad}");
        }
        assert_eq!(clsid(), "{2A6E2BC9-93FD-4334-AE31-7BD13D26A7F7}");
    }
}
