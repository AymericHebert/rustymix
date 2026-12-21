use std::{env, fs, path::PathBuf, process::Command};

const ICON_PNG: &str = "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";

fn decode_base64(input: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(input.len() * 3 / 4);
    let mut acc = 0u32;
    let mut bits = 0u8;
    for byte in input.bytes() {
        let value = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => break,
            _ => continue,
        };
        acc = (acc << 6) | value as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    out
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    // Windows executable icons are Win32 resources. Wrap the PNG in a one-image
    // ICO container, then compile it into the executable with the Windows SDK.
    let png = decode_base64(ICON_PNG);
    let mut ico = Vec::with_capacity(22 + png.len());
    ico.extend_from_slice(&[0, 0, 1, 0, 1, 0]); // ICONDIR
    ico.extend_from_slice(&[32, 32, 0, 0, 1, 0, 32, 0]); // 32x32, 1 plane, 32 bpp
    ico.extend_from_slice(&(png.len() as u32).to_le_bytes());
    ico.extend_from_slice(&22u32.to_le_bytes());
    ico.extend_from_slice(&png);

    let out = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR is set"));
    let icon = out.join("rustymix.ico");
    fs::write(&icon, ico).expect("write application icon");
    let resource = out.join("rustymix.rc");
    let compiled = out.join("rustymix.res");
    let icon_path = icon.display().to_string().replace('\\', "/");
    fs::write(&resource, format!("1 ICON \"{icon_path}\"\\n")).expect("write Windows resource script");

    let status = Command::new("rc.exe")
        .arg("/nologo")
        .arg("/fo")
        .arg(&compiled)
        .arg(&resource)
        .status()
        .expect("Windows SDK resource compiler (rc.exe) is required");
    assert!(status.success(), "failed to compile rustymix application icon");
    println!("cargo:rustc-link-arg={}", compiled.display());
}
