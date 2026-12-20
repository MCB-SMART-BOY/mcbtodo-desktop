use std::{env, fs, io};

fn main() -> io::Result<()> {
    for key in ["HOME", "PATH", "XDG_CONFIG_HOME", "MCB_SESSION"] {
        assert!(env::var_os(key).is_none(), "inherited {key}");
    }
    let payload = io::read_to_string(io::stdin())?;
    fs::write(env::current_exe()?.with_file_name("focus.json"), payload)?;
    println!(
        "{}",
        r#"{"message":"建议改名","edits":[{"action":"edit","title":"校对月报"}]}"#
    );
    Ok(())
}
