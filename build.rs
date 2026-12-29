fn main() {
    // Only the verified sibling SDK currently advertises this API. Keep
    // builds against the published registry lock working without it.
    println!("cargo::rustc-check-cfg=cfg(mcb_chat_history)");
    println!("cargo::rerun-if-env-changed=MCB_LOCAL_CHAT_API");
    if cfg!(feature = "local-conversations")
        && std::env::var("MCB_LOCAL_CHAT_API").as_deref() == Ok("1")
    {
        println!("cargo::rustc-cfg=mcb_chat_history");
    }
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
