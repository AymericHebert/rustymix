use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    engine();
    #[cfg(windows)]
    {
        println!("cargo:rerun-if-changed=icon.rc");
        for icon in ["icon", "tray-dark", "tray-light"] {
            println!("cargo:rerun-if-changed=docs/{icon}.ico");
        }
        embed_resource::compile("icon.rc", embed_resource::NONE)
            .manifest_required()
            .expect("embed the RustyMix icon");
    }
}

/// Builds the DLL that runs inside Windows' audio engine, for `setup.rs` to carry in the executable. Cargo cannot do this as a
/// dependency: the DLL needs a profile of its own, see `Cargo.toml`.
fn engine() {
    for part in ["engine", "sound", "Cargo.toml", "Cargo.lock"] {
        println!("cargo:rerun-if-changed={part}");
    }
    let var = |name: &str| std::env::var(name).unwrap_or_default();
    let root = PathBuf::from(var("CARGO_MANIFEST_DIR"));
    let (target, folder) = (var("TARGET"), root.join("target").join("engine-dll"));
    let mut cargo = Command::new(var("CARGO"));
    cargo
        .args(["build", "--package", "rustymix-engine", "--profile", "engine", "--target", &target, "--target-dir"])
        .arg(&folder)
        .current_dir(&root)
        // (set when this runs for `cargo clippy`)
        .env_remove("RUSTC_WORKSPACE_WRAPPER");
    if var("CARGO_CFG_TARGET_ENV") == "msvc" {
        // Windows' audio process finds no C runtime beside the DLL, so it must carry its own.
        let flags = [var("CARGO_ENCODED_RUSTFLAGS"), "-Ctarget-feature=+crt-static".into()];
        cargo.env("CARGO_ENCODED_RUSTFLAGS", flags.into_iter().filter(|f| !f.is_empty()).collect::<Vec<_>>().join("\x1f"));
    }
    assert!(cargo.status().expect("run cargo").success(), "building the engine failed");
    let dll = folder.join(&target).join("engine").join("rustymix_engine.dll");
    // A copy, so that a later build for another purpose cannot change what this one refers to.
    let copy = Path::new(&var("OUT_DIR")).join("engine.dll");
    std::fs::copy(&dll, &copy).expect("copy the engine");
    println!("cargo:rustc-env=RUSTYMIX_ENGINE={}", copy.display());
}
