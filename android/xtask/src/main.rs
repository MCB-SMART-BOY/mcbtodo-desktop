mod apk;
mod manifest;
mod registry;
mod toolchain;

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
  cargo xtask build [--lab-export | --probe] [--check | <output.apk>]
  cargo xtask registry-release [--check] <new staging directory>
  cargo xtask verify
  cargo xtask test-upgrade
  cargo xtask test-accessibility
  cargo xtask device-tests
  cargo xtask native";

fn build(root: &Path, tools: &Tools, args: &[OsString]) -> Result<()> {
    let probe = args.first().is_some_and(|v| v == "--probe");
    let lab = args.first().is_some_and(|v| v == "--lab-export");
    let args = &args[usize::from(lab || probe)..];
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
    if probe {
        ensure!(args.len() == 1, "supply explicit probe destination");
        for target in TARGETS {
            tools.cargo(
                root,
                target,
                &["build", "--release", "--features", "probe"],
                "shell/Cargo.toml",
            )?;
        }
    } else {
        native(root, tools)?;
    }
    apk::package(root, tools, lab, probe, &dest)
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

fn history(samples: bool) -> Result<()> {
    let mut cmd = Command::new("cargo");
    cmd.env_remove("MCB_SESSION").args([
        "test",
        "--locked",
        "--manifest-path",
        "history-tests/Cargo.toml",
        "--test",
        "history",
        "--",
    ]);
    if samples {
        cmd.args(["--ignored", "--test-threads=1", "--show-output"]);
    }
    checked(&mut cmd)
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
        Some("test-accessibility") if args.is_empty() => checked(Command::new("cargo").args([
            "test",
            "--locked",
            "-p",
            "gpui-platform-accessibility-regression",
            "--",
            "--ignored",
            "--test-threads=1",
        ])),
        Some("test-upgrade") if args.is_empty() => {
            for name in ["MCB_ANDROID_DEVICE_SAMPLES", "MCB_PREVIEW_SAMPLES"] {
                let value = env::var_os(name).with_context(|| format!("Provide {name}"))?;
                let root = Path::new(&value);
                ensure!(
                    root.is_absolute() && root.is_dir(),
                    "{name} must be an absolute directory"
                );
            }
            history(true)
        }
        Some("verify") if args.is_empty() => {
            history(false)?;
            checked(Command::new("cargo").args(["test", "--locked", "--workspace"]))?;
            checked(Command::new("cargo").args(["fmt", "--all", "--check"]))
        }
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
