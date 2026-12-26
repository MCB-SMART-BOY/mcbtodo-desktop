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
        .is_some_and(|s| s == "mcbtodo-desktop-p3");
    let bin = program
        .parent()
        .and_then(Path::parent)
        .ok_or("缺少程序目录")?
        .join("lib/mcbtodo-p3")
        .canonicalize()?;
    // Both binaries are pinned in this self-contained preview. Check the exact
    // build records before creating a workspace or contacting a local service.
    for (name, expected) in [
        (
            "mcbtodo",
            r#"{"program":"mcbtodo","version":"0.11.0","workspace_contract":"segments-v2.plan-set-v1.vault-v1","workspace_ipc":12}"#,
        ),
        (
            "mcbtodo-desktop",
            r#"{"version":"0.12.0","sdk":"0.12.0","workspace_ipc":12,"workspace_contract":"segments-v2.plan-set-v1.vault-v1"}"#,
        ),
    ] {
        let probe = Command::new(bin.join(name))
            .env_clear()
            .arg("--build-info")
            .output()?;
        if !probe.status.success() || std::str::from_utf8(&probe.stdout)?.trim() != expected {
            return Err(format!(
                "预览包组件不匹配，请重新安装整套 0.12.0（{name}，IPC 12，segments-v2.plan-set-v1.vault-v1）"
            )
            .into());
        }
    }
    let original = PathBuf::from(env::var_os("HOME").ok_or("缺少 HOME")?);
    if !original.is_absolute() {
        return Err("HOME 需为绝对路径".into());
    }
    let home = original.join(".local/share/mcbtodo-p3");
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
    let args: Vec<_> = env::args_os().skip(1).collect();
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
    if (gui
        && args
            .iter()
            .any(|a| a == "--remote" || a.as_encoded_bytes().starts_with(b"--remote=")))
        || args.first().is_some_and(|a| {
            matches!(
                a.to_str(),
                Some("--help" | "-h" | "--version" | "-V" | "--build-info")
            )
        })
    {
        return Err(exec(name).args(args).exec().into());
    }
    if env::var_os("MCB_SESSION").is_some() {
        return Err("测试启动器已阻止隐式切换工作区。远程请显式使用 mcbtodo-desktop-p3 --remote 文件，本地请先取消 MCB_SESSION。".into());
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
        eprintln!("mcbtodo P3 — {e}");
        1
    });
    std::process::exit(code)
}
