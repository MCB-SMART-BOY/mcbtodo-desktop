//! A side-by-side Linux preview. No system services or shared device state.
//! Run mcbtodo serve only for the lifetime of the test windows.
#![forbid(unsafe_code)]
use std::{
    env, fs, io,
    os::unix::{
        fs::{DirBuilderExt, MetadataExt},
        net::UnixStream,
        process::CommandExt,
    },
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
struct Attached(Child);
impl Drop for Attached {
    fn drop(&mut self) {
        drop(self.0.stdin.take());
        // The daemon respects other windows' active leases.
        let _ = self.0.wait();
    }
}
fn launch() -> Result<i32> {
    let program = env::current_exe()?;
    let gui = program
        .file_name()
        .is_some_and(|s| s == "mcbtodo-desktop-p1");
    let bin = program
        .parent()
        .and_then(Path::parent)
        .ok_or("缺少程序目录")?
        .join("lib/mcbtodo-p1")
        .canonicalize()?;
    let original = PathBuf::from(env::var_os("HOME").ok_or("缺少 HOME")?);
    if !original.is_absolute() {
        return Err("HOME 需为绝对路径".into());
    }
    let home = original.join(".local/share/mcbtodo-p1");
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&home)?;
    let attr = home.symlink_metadata()?;
    if !attr.is_dir() || attr.mode() & 0o077 != 0 || attr.uid() != fs::metadata("/proc/self")?.uid()
    {
        return Err("测试数据目录必须是当前用户所有的独立私有目录，权限 0700".into());
    }
    let vault = home.join("workspace");
    let mut args = env::args_os().skip(1).peekable();
    let exec = |name: &str| {
        let mut cmd = Command::new(bin.join(name));
        for (key, _) in env::vars_os() {
            if key.as_encoded_bytes().starts_with(b"MCB_") {
                cmd.env_remove(key);
            }
        }
        cmd.env("HOME", &home)
            .env("MCB_RUNTIME_DIR", &bin)
            .env("XDG_CONFIG_HOME", home.join(".config"))
            .env("XDG_DATA_HOME", home.join(".local/share"))
            .env("XDG_STATE_HOME", home.join(".local/state"))
            .env("XDG_CACHE_HOME", home.join(".cache"));
        if env::var_os("XAUTHORITY").is_none() && original.join(".Xauthority").is_file() {
            cmd.env("XAUTHORITY", original.join(".Xauthority"));
        }
        cmd
    };
    let name = if gui { "mcbtodo-desktop" } else { "mcbtodo" };
    if args.peek().is_some_and(|a| {
        matches!(
            a.to_str(),
            Some("--help" | "-h" | "--version" | "-V" | "--build-info")
        )
    }) {
        return Err(exec(name).args(args).exec().into());
    }
    let core = || {
        let mut cmd = exec("mcbtodo");
        cmd.arg("--vault").arg(&vault);
        cmd
    };
    let lock = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(home.join("preview.lock"))?;
    lock.lock()?;
    if !vault.try_exists()?
        && !core()
            .args(["workspace", "init", "测试工作室"])
            .stdout(Stdio::null())
            .status()?
            .success()
    {
        return Err("创建独立测试工作区失败".into());
    }
    if !vault.symlink_metadata()?.is_dir() {
        return Err("无效测试工作区".into());
    }
    if !gui {
        drop(lock);
        return Err(core().args(args).exec().into());
    }
    let socket = home.join(".mcbtodo/state/mcbtodo-daemon.sock");
    let connected = || UnixStream::connect(&socket).is_ok();
    let _service = if connected() {
        None
    } else {
        let mut guard = Attached(
            core()
                .args(["serve", "--attached"])
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .spawn()?,
        );
        let end = Instant::now() + Duration::from_secs(12);
        while !connected() {
            if guard.0.try_wait()?.is_some() {
                return Err("测试核心提前退出".into());
            }
            if Instant::now() >= end {
                return Err(io::Error::new(io::ErrorKind::TimedOut, "等待测试核心超时").into());
            }
            thread::sleep(Duration::from_millis(35));
        }
        Some(guard)
    };
    drop(lock);
    Ok(exec(name)
        .arg("--vault")
        .arg(&vault)
        .args(args)
        .status()?
        .code()
        .unwrap_or(1))
}
fn main() {
    let code = launch().unwrap_or_else(|e| {
        eprintln!("mcbtodo P1 — {e}");
        1
    });
    std::process::exit(code)
}
