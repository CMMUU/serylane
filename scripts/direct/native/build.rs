fn main() {
    #[cfg(target_os = "windows")]
    {
        println!("cargo:rerun-if-changed=../../../src-tauri/icons/icon.ico");
        println!("cargo:rerun-if-changed=installer.rc");
        embed_resource::compile("installer.rc", embed_resource::NONE)
            .manifest_required()
            .expect("embed Serylane installer icon");
    }
}
