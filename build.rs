fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        println!("cargo::rerun-if-changed=distro/windows/icon.rc");
        println!("cargo::rerun-if-changed=distro/windows/mcbtodo-desktop.ico");
        embed_resource::compile_for(
            "distro/windows/icon.rc",
            ["mcbtodo-desktop"],
            embed_resource::ParamsIncludeDirs(["distro/windows"]),
        )
        .manifest_required()
        .expect("compile the Desktop application icon");
    }
}
