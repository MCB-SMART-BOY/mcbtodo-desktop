//! Execute the production Activity and native migration entry against an
//! offline historical fixture. No Android device or signing setup is needed.
use crate::{Tools, apk::java_sources, checked, toolchain::var};
use anyhow::{Context, Result, ensure};
use std::{env, ffi::OsString, fs, path::Path, process::Command};

pub fn run(root: &Path, args: &[OsString]) -> Result<()> {
    let api = match args {
        [] => "28",
        [value] => value.to_str().unwrap_or_default(),
        _ => "",
    };
    ensure!(
        matches!(api, "26" | "28" | "33" | "35"),
        "Expected API 26, 28, 33 or 35"
    );
    let robo = var("ROBOLECTRIC_HOME")
        .context("Set ROBOLECTRIC_HOME to the offline Robolectric directory")?
        .canonicalize()?;
    let fixture = var("MCB_LEGACY_FIXTURE")
        .context("Set MCB_LEGACY_FIXTURE to a historical fixture executable")?
        .canonicalize()?;
    ensure!(
        fixture.is_file(),
        "Missing legacy fixture {}",
        fixture.display()
    );
    let tools = Tools::discover(root)?;
    fs::create_dir_all(&tools.target)?;
    let work = tempfile::Builder::new()
        .prefix("test-upgrade-")
        .tempdir_in(&tools.target)?;
    let dir = work.path();
    let home = dir.join("home");
    let classes = dir.join("classes");
    for path in [dir.join("src"), home.clone(), classes.clone()] {
        fs::create_dir(path)?;
    }
    fs::copy(root.join("shell/src/upgrade.rs"), dir.join("src/lib.rs"))?;
    // Derive a smaller, host-only graph in a disposable directory. Never
    // update any product manifest or lockfile while running this test.
    let owner = root
        .join("../../mcbtodo/apps/android-owner")
        .canonicalize()?;
    fs::write(
        dir.join("Cargo.toml"),
        format!(
            r#"[workspace]
resolver = "3"
[package]
name = "android-handoff-test"
version = "0.1.0"
edition = "2024"
[lib]
name = "mcbtodo_desktop"
crate-type = ["cdylib"]
[dependencies]
jni = "0.22"
mcbtodo-android-owner = {{ path = {} }}
"#,
            serde_json::to_string(&owner)?
        ),
    )?;
    fs::copy(root.join("shell/Cargo.lock"), dir.join("Cargo.lock"))?;
    checked(
        Command::new("cargo")
            .current_dir(dir)
            .env("TMPDIR", dir)
            .env("CARGO_TARGET_DIR", &tools.target)
            .args(["build", "--offline"]),
    )?;

    let java = fs::read_to_string(root.join("tests/UpgradeTest.java"))?;
    ensure!(
        java.matches("sdk = 28").count() == 1,
        "Missing default Robolectric API"
    );
    let source = dir.join("UpgradeTest.java");
    fs::write(&source, java.replace("sdk = 28", &format!("sdk = {api}")))?;
    let cp = [
        robo.join("jars/*"),
        robo.join("instrumentation"),
        robo.join("instrumentation.jar"),
        tools.jar,
    ];
    checked(
        Command::new("javac")
            .current_dir(dir)
            .args(["-encoding", "UTF-8", "--release", "17", "-cp"])
            .arg(env::join_paths(&cp)?)
            .arg("-d")
            .arg(&classes)
            .args(java_sources(root)?)
            .arg(root.join("tests/Load.java"))
            .arg(source),
    )?;
    let mut jvm = Command::new("timeout");
    jvm.current_dir(dir)
        .env("HOME", &home)
        .env("TMPDIR", dir)
        .env("MCB_LEGACY_FIXTURE", fixture)
        .args(["150", "java", "-Xmx1200m"])
        .arg(format!("-Djava.io.tmpdir={}", dir.display()))
        .arg(format!("-Duser.home={}", home.display()))
        .arg(format!(
            "-Djava.library.path={}",
            tools.target.join("debug").display()
        ))
        .arg("-Drobolectric.offline=true")
        .arg(format!("-Drobolectric.dependency.dir={}", robo.display()))
        .arg("-cp")
        .arg(env::join_paths([classes].iter().chain(&cp))?)
        .args(["org.junit.runner.JUnitCore", "dev.gpui.mobile.UpgradeTest"]);
    if let Some(samples) = var("MCB_PREVIEW_SAMPLES") {
        jvm.env("MCB_PREVIEW_SAMPLES", samples.canonicalize()?);
    } else {
        eprintln!("No MCB_PREVIEW_SAMPLES. Two preview cases will be skipped.");
    }
    checked(&mut jvm)
}
