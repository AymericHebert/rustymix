fn main() {
    #[cfg(windows)]
    {
        println!("cargo:rerun-if-changed=icon.rc");
        println!("cargo:rerun-if-changed=docs/icon.ico");
        embed_resource::compile("icon.rc", embed_resource::NONE)
            .manifest_required()
            .expect("embed the RustyMix icon");
    }
}
