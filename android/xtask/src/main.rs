mod apk;
mod registry;
mod toolchain;
mod upgrade;

use anyhow::{Context, Result, ensure};
use std::{env, ffi::OsString, path::Path, process::Command};
use toolchain::Tools;
const TARGETS: [&str; 2] = ["aarch64-linux-android", "x86_64-linux-android"];

fn checked(cmd: &mut Command) -> Result<()> {
    let status = cmd.status().with_context(|| format!("Run {cmd:?}"))?;
    ensure!(status.success(), "{cmd:?} returned {status}");
    Ok(())
}

fn output(cmd: &mut Command) -> Result<String> {
    let out = cmd.output().with_context(|| format!("Run {cmd:?}"))?;
    ensure!(
        out.status.success(),
        "{cmd:?} returned {}: {}",
        out.status,
        String::from_utf8_lossy(&out.stderr)
    );
    Ok(String::from_utf8(out.stdout)?)
}

fn native(root: &Path, tools: &Tools) -> Result<()> {
    for target in TARGETS {
        tools.cargo(root, target, &["build", "--release"], "shell/Cargo.toml")?;
    }
    Ok(())
}

const USAGE: &str = "Android GPUI — run in mcbtodo-desktop/android
  cargo xtask build [--lab-export] [--check | <output.apk>]
  cargo xtask registry-release [--check] <new staging directory>
  cargo xtask fixtures [--test-sign]
  cargo xtask device-tests
  cargo xtask test-upgrade [26|28|33|35]
  cargo xtask native";

fn build(root: &Path, tools: &Tools, args: &[OsString]) -> Result<()> {
    let lab = args.first().is_some_and(|v| v == "--lab-export");
    let args = &args[usize::from(lab)..];
    let dest = match args {
        [flag] if flag == "--check" => return Ok(()),
        [] => tools.target.join(if lab {
            "mcbtodo-lab-export-unsigned.apk"
        } else {
            "mcbtodo-unsigned.apk"
        }),
        [path] if !path.to_string_lossy().starts_with('-') => std::path::absolute(path)?,
        _ => anyhow::bail!("{USAGE}"),
    };
    ensure!(
        dest.extension().is_some_and(|s| s == "apk") && !dest.is_dir(),
        "Expected .apk output file"
    );
    native(root, tools)?;
    apk::package(root, tools, lab, &dest)
}

fn device_tests(root: &Path, tools: &Tools) -> Result<()> {
    for target in TARGETS {
        tools.cargo(
            root,
            target,
            &["test", "--test", "android_desk", "--no-run"],
            "../../mcbtodo/apps/android-owner/Cargo.toml",
        )?;
        tools.cargo(root, target, &["build"], "gpui-test/Cargo.toml")?;
    }
    Ok(())
}

fn main() -> Result<()> {
    let mut args = env::args_os();
    toolchain::compiler(&args.next().unwrap_or_default())?;
    let cmd = args.next().unwrap_or_default();
    let args: Vec<_> = args.collect();
    // A shared target directory can reuse a binary from another staged copy.
    // Resolve the live checkout at invocation, never at compile time.
    let cwd = env::current_dir()?.canonicalize()?;
    let root = cwd.as_path();
    ensure!(
        root.join("xtask/Cargo.toml").is_file() && root.join("shell/Cargo.toml").is_file(),
        "Run cargo xtask inside mcbtodo-desktop/android"
    );
    match cmd.to_str() {
        Some("" | "help" | "-h" | "--help") => {
            println!("{USAGE}");
            Ok(())
        }
        Some("registry-release") => registry::run(root, &args),
        Some("fixtures") if args.is_empty() || args == ["--test-sign"] => {
            apk::fixtures(root, &Tools::discover(root)?, !args.is_empty())
        }
        Some("test-upgrade") => upgrade::run(root, &args),
        Some(action @ ("build" | "device-tests" | "native")) => {
            let tools = Tools::discover(root)?;
            tools.check(root)?;
            match action {
                "build" => build(root, &tools, &args),
                "device-tests" if args.is_empty() => device_tests(root, &tools),
                "native" if args.is_empty() => native(root, &tools),
                _ => anyhow::bail!("{USAGE}"),
            }
        }
        _ => anyhow::bail!("{USAGE}"),
    }
}
