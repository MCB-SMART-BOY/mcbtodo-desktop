use crate::{TARGETS, checked, output};
use anyhow::{Context, Result, ensure};
use std::{
    env,
    ffi::OsStr,
    fs,
    os::unix::{
        fs::{PermissionsExt, symlink},
        process::CommandExt,
    },
    path::{Path, PathBuf},
    process::Command,
};

pub fn var(name: &str) -> Option<PathBuf> {
    env::var_os(name)
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
}

fn executable(program: &Path) -> Result<PathBuf> {
    let found = |p: &Path| {
        p.metadata()
            .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    };
    if program.components().count() > 1 && found(program) {
        return Ok(std::path::absolute(program)?);
    }
    env::split_paths(&env::var_os("PATH").unwrap_or_default())
        .map(|dir| dir.join(program))
        .find(|p| found(p))
        .with_context(|| format!("Missing executable {}", program.display()))
}

pub struct Tools {
    pub target: PathBuf,
    pub jar: PathBuf,
    pub bt: PathBuf,
    pub strip: PathBuf,
    pub readelf: PathBuf,
    ndk: PathBuf,
    // Linux ARM64 needs a host compiler and an x86-64 loader for SDK tools.
    host: Option<PathBuf>,
}

impl Tools {
    pub fn discover(root: &Path) -> Result<Self> {
        ensure!(cfg!(target_os = "linux"), "Android builds require Linux");
        let target =
            std::path::absolute(var("CARGO_TARGET_DIR").unwrap_or_else(|| root.join("target")))?;
        let sdk = var("ANDROID_HOME")
            .or_else(|| var("ANDROID_SDK_ROOT"))
            .or_else(|| var("HOME").map(|p| p.join("Android/Sdk")))
            .context("Set ANDROID_HOME")?;
        let host = match env::consts::ARCH {
            "x86_64" => None,
            "aarch64" => Some(
                var("MCB_ANDROID_TOOLS")
                    .context("Set MCB_ANDROID_TOOLS for the ARM64 host (see BUILD.md)")?
                    .canonicalize()?,
            ),
            arch => anyhow::bail!("Unsupported Linux host {arch}"),
        };
        let ndk = std::path::absolute(
            var("ANDROID_NDK_HOME")
                .or_else(|| var("ANDROID_NDK_ROOT"))
                .unwrap_or_else(|| {
                    host.as_ref().map_or_else(
                        || sdk.join("ndk/30.0.16248370"),
                        |h| h.join("android-ndk-r30"),
                    )
                })
                .join("toolchains/llvm/prebuilt/linux-x86_64"),
        )?;
        let bt = var("BT").unwrap_or_else(|| {
            host.as_ref().map_or_else(
                || sdk.join("build-tools/37.0.0"),
                |h| h.join("tools/android-37.0"),
            )
        });
        let jar = var("ANDROID_JAR")
            .or_else(|| {
                [
                    bt.join("android.jar"),
                    sdk.join("platforms/android-37.0/android.jar"),
                    sdk.join("platforms/android-37/android.jar"),
                ]
                .into_iter()
                .find(|p| p.is_file())
            })
            .context("Missing Android SDK 37 android.jar")?;
        ensure!(jar.is_file(), "Missing SDK jar at {}", jar.display());
        let native = |tool: &str, system: &str| {
            if host.is_none() {
                ndk.join("bin").join(tool)
            } else {
                PathBuf::from(system)
            }
        };
        let bt = std::path::absolute(bt)?;
        if let Some(host) = &host {
            env::join_paths([host.join("x64/usr/lib"), bt.join("lib64")])
                .context("Android SDK and emulator paths cannot contain a colon")?;
        }
        Ok(Self {
            target,
            jar: jar.canonicalize()?,
            bt,
            strip: native("llvm-strip", "llvm-strip"),
            readelf: native("llvm-readelf", "readelf"),
            ndk,
            host,
        })
    }

    pub fn platform(&self, target: &str) -> PathBuf {
        self.ndk.join("sysroot/usr/lib").join(target).join("26")
    }

    fn bin(&self, tool: &str) -> PathBuf {
        self.ndk.join("bin").join(tool)
    }

    pub fn check(&self, root: &Path) -> Result<()> {
        for exe in ["cargo", "rustc", "java", "javac", "jar"] {
            executable(Path::new(exe))?;
        }
        for tool in ["aapt2", "d8", "zipalign"] {
            executable(&self.bt.join(tool))?;
        }
        executable(&self.strip)?;
        executable(&self.readelf)?;
        for path in [
            "shell/Cargo.toml",
            "shell/Cargo.lock",
            "shell/src/lib.rs",
            "../distro/mcbtodo.png",
            "../../mcbtodo/apps/android-owner/Cargo.toml",
            "../../mcbtodo/apps/android/native/Cargo.toml",
            "../../mcbtodo/docs/third-party-notices.md",
            "../LICENSE",
            "../THIRD-PARTY-NOTICES.md",
            "gpui-mobile/LICENSE-APACHE",
            "gpui-mobile/src/android/jni.rs",
            "android/GpuiActivity.java",
            "android/WorkNotifications.java",
            "android/UpgradeActivity.java",
            "android/ExportActivity.java",
            "android/BackupActivity.java",
            "android/TransferActivity.java",
            "android/Archive.java",
            "android/NOTICE.txt",
            "android/AndroidManifest.xml",
            "android/LabManifest.xml",
        ] {
            ensure!(root.join(path).is_file(), "Missing source {path}");
        }
        for target in TARGETS {
            let lib = self.platform(target).join("libc.so");
            ensure!(lib.is_file(), "Missing NDK platform {}", lib.display());
            let stdlib = if let Some(host) = &self.host {
                for tool in ["qemu-x86_64-static", "clang", "llvm-ar"] {
                    executable(Path::new(tool))?;
                }
                executable(&host.join("ld.lld"))?;
                executable(&host.join("x64/usr/lib/ld-linux-x86-64.so.2"))?;
                ensure!(
                    self.ndk.join("lib/clang/21").is_dir(),
                    "Missing NDK r30 compiler runtime"
                );
                host.join("sysroot/lib/rustlib").join(target).join("lib")
            } else {
                for suffix in ["clang", "clang++"] {
                    executable(&self.bin(&format!("{target}26-{suffix}")))?;
                }
                executable(&self.bin("llvm-ar"))?;
                PathBuf::from(
                    output(Command::new("rustc").args([
                        "--print",
                        "target-libdir",
                        "--target",
                        target,
                    ]))?
                    .trim(),
                )
            };
            let libs = fs::read_dir(&stdlib).with_context(|| {
                format!("Missing {target} standard library at {}", stdlib.display())
            })?;
            ensure!(
                libs.flatten().any(|entry| {
                    let name = entry.file_name();
                    let name = name.to_string_lossy();
                    name.starts_with("libstd-") && name.ends_with(".rlib")
                }),
                "Missing libstd for {target}"
            );
        }
        println!(
            "Targets {}\nSDK {}\nBuild Tools {}\nCargo output {}",
            TARGETS.join(", "),
            self.jar.display(),
            self.bt.display(),
            self.target.display()
        );
        Ok(())
    }

    pub fn build_tool(&self, name: &str) -> Command {
        let tool = self.bt.join(name);
        if let Some(host) = &self.host {
            let lib = host.join("x64/usr/lib");
            let mut command = Command::new("qemu-x86_64-static");
            command
                .arg(lib.join("ld-linux-x86-64.so.2"))
                .arg("--library-path")
                .arg(
                    env::join_paths([lib, self.bt.join("lib64")])
                        .expect("Android SDK path cannot contain ':'"),
                )
                .arg(tool);
            command
        } else {
            Command::new(tool)
        }
    }

    pub fn cargo(&self, root: &Path, target: &str, args: &[&str], manifest: &str) -> Result<()> {
        let mut cmd = Command::new("cargo");
        let tmp = self.target.join("tmp");
        fs::create_dir_all(&tmp)?;
        cmd.current_dir(root)
            .args(args)
            .args(["--target", target, "--locked", "--manifest-path", manifest])
            .env("CARGO_TARGET_DIR", &self.target)
            .env("TMPDIR", tmp);
        let mut flags: Vec<String> = match env::var("CARGO_ENCODED_RUSTFLAGS") {
            Ok(encoded) => encoded
                .split('\x1f')
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect(),
            Err(_) => env::var("RUSTFLAGS")
                .unwrap_or_default()
                .split_whitespace()
                .map(str::to_owned)
                .collect(),
        };
        let (cc, cxx, ar) = if let Some(host) = &self.host {
            let compiler = self
                .target
                .join("android-llvm")
                .join(format!("{target}-clang"));
            fs::create_dir_all(compiler.parent().unwrap())?;
            let this = env::current_exe()?;
            if fs::read_link(&compiler).ok().as_deref() != Some(&this) {
                if compiler.is_symlink() {
                    fs::remove_file(&compiler)?;
                }
                symlink(&this, &compiler)?;
            }
            let sysroot = host.join("sysroot");
            flags.push(format!("--sysroot={}", sysroot.display()));
            let resource = output(Command::new("clang").arg("-print-resource-dir"))?;
            cmd.env("MCB_NDK_LLVM", &self.ndk)
                .env("MCB_HOST_LLD", host.join("ld.lld"))
                .env(
                    "MCB_CLANG_HEADERS",
                    Path::new(resource.trim()).join("include"),
                );
            (compiler.clone(), compiler, PathBuf::from("llvm-ar"))
        } else {
            (
                self.bin(&format!("{target}26-clang")),
                self.bin(&format!("{target}26-clang++")),
                self.bin("llvm-ar"),
            )
        };
        flags.extend([
            "-C".to_owned(),
            "link-arg=-Wl,-z,max-page-size=16384".to_owned(),
        ]);
        let key = target.replace('-', "_");
        cmd.env_remove("RUSTFLAGS")
            .env("CARGO_ENCODED_RUSTFLAGS", flags.join("\x1f"))
            .env(format!("CC_{key}"), &cc)
            .env(format!("CXX_{key}"), cxx)
            .env(format!("AR_{key}"), ar)
            .env(format!("CARGO_TARGET_{}_LINKER", key.to_uppercase()), cc);
        checked(&mut cmd)
    }
}

// cc-rs and rustc need a single executable as the linker. The target-named
// symlink points back to this xtask, so argument boundaries survive intact.
pub fn compiler(program: &OsStr) -> Result<()> {
    let Some(name) = Path::new(program)
        .file_name()
        .and_then(OsStr::to_str)
        .and_then(|n| n.strip_suffix("-clang"))
    else {
        return Ok(());
    };
    ensure!(
        TARGETS.contains(&name),
        "Unsupported compiler target {name}"
    );
    let ndk = var("MCB_NDK_LLVM").context("Missing NDK")?;
    let lld = var("MCB_HOST_LLD").context("Missing lld")?;
    let mut cmd = Command::new("clang");
    cmd.arg(format!("--target={name}26"))
        .arg(format!("--sysroot={}", ndk.join("sysroot").display()))
        .arg(format!(
            "-resource-dir={}",
            ndk.join("lib/clang/21").display()
        ))
        .arg(format!("-fuse-ld={}", lld.display()))
        .arg("-Wno-unused-command-line-argument");
    // Clang intrinsics must match the host compiler while compiler-rt stays
    // the NDK's Android runtime. Avoid a second builtin include_next chain.
    if name == "x86_64-linux-android" {
        cmd.args(["-nobuiltininc", "-isystem"])
            .arg(var("MCB_CLANG_HEADERS").context("Missing clang headers")?);
    }
    Err(cmd.args(env::args_os().skip(1)).exec().into())
}
