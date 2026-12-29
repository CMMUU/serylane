fn main() {
    #[cfg(target_os = "windows")]
    {
        println!("cargo:rerun-if-changed=assets/atlas/atlas.ico");
        println!("cargo:rerun-if-changed=atlas.rc");
        embed_resource::compile("atlas.rc", embed_resource::NONE)
            .manifest_required()
            .expect("embed Atlas preview icon");
    }
}
