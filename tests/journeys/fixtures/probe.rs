fn main() {
    let exe = std::env::current_exe().unwrap();
    let invocation = std::env::args().skip(1).collect::<Vec<_>>();
    if invocation == ["--build-info"] {
        std::fs::write(exe.with_file_name("probed"), "").unwrap();
        println!(
            "{}",
            r#"{"program":"mcbtodo","version":"1.0.0","workspace_ipc":1}"#
        );
    } else {
        std::fs::write(exe.with_file_name("unexpected"), invocation.join(" ")).unwrap();
    }
}
