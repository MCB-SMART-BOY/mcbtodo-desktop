#[cfg(target_os = "linux")]
mod aur;
mod common;
mod core_fixture;
mod guide;
mod local_sdk;
mod msi_test;
mod notices;
#[cfg(target_os = "linux")]
mod package;
mod portable;
#[cfg(target_os = "linux")]
mod release;
mod release_upgrade;
#[cfg(target_os = "linux")]
mod runner;
mod sdk;
#[cfg(target_os = "linux")]
mod sources;
#[cfg(target_os = "linux")]
mod system;
#[cfg(target_os = "linux")]
mod upgrade;
mod windows;
mod winget;
pub(crate) use common::*;

use anyhow::Result;
use clap::{Parser, Subcommand};
use std::path::PathBuf;

#[derive(Parser)]
#[command(
    about = "Build, check and distribute mcbtodo-desktop independently",
    bin_name = "cargo xtask"
)]
struct Cli {
    #[command(subcommand)]
    task: Task,
}

#[derive(Subcommand)]
enum Task {
    /// Check Desktop Agent isolation without changing system configuration.
    #[cfg(target_os = "linux")]
    CheckSandbox,
    /// Provision Bubblewrap for disposable GitHub-hosted Linux runners only.
    #[cfg(target_os = "linux")]
    SetupRunner,
    /// Rehearse an upgrade from the last IPC 9 pair with verified, public installers.
    ReleaseUpgrade(release_upgrade::Options),
    /// Upgrade two existing Arch packages together in a private pacman database.
    #[cfg(target_os = "linux")]
    AurPairUpgrade {
        old_core: PathBuf,
        old_desktop: PathBuf,
        core: PathBuf,
        desktop: PathBuf,
    },
    /// Run an Android host task in the isolated Android tool workspace.
    #[cfg(target_os = "linux")]
    #[command(disable_help_flag = true)]
    Android {
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<std::ffi::OsString>,
    },
    /// Verify all six core archives against a trusted commit and print the CI fixture JSON.
    CoreFixture {
        dist: PathBuf,
        #[arg(long)]
        version: String,
        #[arg(long)]
        commit: String,
        #[arg(long)]
        binary: PathBuf,
    },
    /// Create Windows MSI packages from verified Desktop and core release assets.
    WindowsBuild {
        #[arg(long, value_parser = ["x86_64", "aarch64"])]
        arch: String,
        #[arg(long)]
        desktop_tag: String,
        #[arg(long)]
        core_tag: String,
        #[arg(long)]
        desktop_run_id: Option<String>,
    },
    /// Exercise MSI install, repair, SDK use and removal on a clean hosted Windows CI runner.
    WindowsTest {
        #[arg(long, value_parser = ["x86_64", "aarch64"])]
        arch: String,
    },
    /// Generate local WinGet manifests from verified standalone core installers.
    Winget { dist: PathBuf },
    /// Build Desktop with a local core checkout and optionally test the Vault source windows.
    #[cfg(target_os = "linux")]
    Sources {
        core: PathBuf,
        #[arg(long)]
        test: bool,
    },
    /// Build against a local client SDK in a temporary copy of the Desktop sources.
    LocalSdk {
        /// Path to the mcbtodo/crates/client directory. Must match the Desktop version pin.
        client: PathBuf,
        /// Build the optimized binary instead of a debug build.
        #[arg(long)]
        release: bool,
        /// Also run the regular Desktop test suite with the same SDK.
        #[arg(long)]
        test: bool,
    },
    #[cfg(any(target_os = "macos", windows))]
    /// Build and exercise the desktop distribution from the native release binary.
    Portable { out: PathBuf },
    /// Validate a local release candidate using the supplied SDK sources and binary pair.
    #[cfg(target_os = "linux")]
    CheckPair {
        sdk: PathBuf,
        binary: PathBuf,
        core: PathBuf,
    },
    /// Check that the Android APK and GPUI tests depend on this exact Desktop checkout.
    #[cfg(target_os = "linux")]
    CheckSharedDesktop {
        /// Check a development graph against this local mcbtodo/crates/client directory.
        #[arg(long)]
        sdk: Option<PathBuf>,
    },
    /// Check third-party notices, the locked SDK graph and linked build information. Prints JSON.
    #[cfg(target_os = "linux")]
    CheckSdk {
        #[arg(long)]
        binary: Option<PathBuf>,
    },
    /// Run the isolated GUI suite with the pinned fixture or a local IPC-compatible core.
    #[cfg(target_os = "linux")]
    Gui {
        #[arg(long)]
        archive: Option<PathBuf>,
        /// Use a local copy of the pinned release instead of downloading it.
        #[arg(long)]
        core_archive: Option<PathBuf>,
        /// Use a local copy of the previous IPC release for the upgrade journey.
        #[arg(long)]
        previous_core_archive: Option<PathBuf>,
        /// Test a local core with the same workspace IPC instead of the CI fixture.
        #[arg(long, conflicts_with = "core_archive")]
        runtime_dir: Option<PathBuf>,
    },
    /// Build a native distribution from the clean, exact desktop tag.
    #[cfg(target_os = "linux")]
    Package { out: PathBuf },
    /// Build DEB and RPM from an already staged desktop tree.
    #[cfg(target_os = "linux")]
    SystemPackages { stage: PathBuf, out: PathBuf },
    /// Exercise DEB and RPM upgrades in private databases under an isolated user namespace.
    #[cfg(target_os = "linux")]
    TestUpgrade {
        core_dir: PathBuf,
        desktop_dir: PathBuf,
        next_binary: PathBuf,
        next_core_dir: PathBuf,
    },
    /// Generate both Arch recipes from validated x86_64 and aarch64 assets.
    #[cfg(target_os = "linux")]
    Aur { dist: PathBuf, out: PathBuf },
    /// Check the source and prebuilt recipes against a local desktop binary.
    #[cfg(target_os = "linux")]
    AurTest { binary: PathBuf },
    /// Exercise upgrading Arch packages in an isolated pacman root.
    #[cfg(target_os = "linux")]
    AurUpgrade {
        old_core: PathBuf,
        core: PathBuf,
        first: PathBuf,
        next: PathBuf,
        next_core: PathBuf,
    },
    /// Verify and combine all six native builds. Upload only with --publish.
    #[cfg(target_os = "linux")]
    Release {
        builds: PathBuf,
        out: PathBuf,
        #[arg(long)]
        publish: bool,
    },
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    // makepkg, dpkg-deb and our tar checks agree on 0755 directories and 0644 data.
    // Set the child process mask once before starting any build or extraction.
    #[cfg(target_os = "linux")]
    if !matches!(
        cli.task,
        Task::CheckSdk { .. }
            | Task::CheckPair { .. }
            | Task::CheckSharedDesktop { .. }
            | Task::LocalSdk { .. }
            | Task::Sources { .. }
            | Task::Android { .. }
    ) {
        rustix::process::umask(rustix::fs::Mode::from_raw_mode(0o022));
    }
    let root = root();
    match cli.task {
        #[cfg(target_os = "linux")]
        Task::CheckSandbox => runner::check(),
        #[cfg(target_os = "linux")]
        Task::SetupRunner => runner::setup(),
        Task::ReleaseUpgrade(options) => options.run(),
        #[cfg(target_os = "linux")]
        Task::AurPairUpgrade {
            old_core,
            old_desktop,
            core,
            desktop,
        } => aur::pair_upgrade(&old_core, &old_desktop, &core, &desktop),
        #[cfg(target_os = "linux")]
        Task::Android { args } => {
            let dir = root.join("android");
            // Without the local alias, Cargo would resolve this checkout's xtask.
            anyhow::ensure!(
                dir.join(".cargo/config.toml").is_file(),
                "missing Android tool configuration"
            );
            run(std::process::Command::new("cargo")
                .current_dir(dir)
                .arg("xtask")
                .args(args))
        }
        Task::CoreFixture {
            dist,
            version,
            commit,
            binary,
        } => {
            let info = build_info(&binary)?;
            let pin = core_fixture::generate(&dist, &version, &commit, &info)?;
            println!("{}", serde_json::to_string_pretty(&pin)?);
            Ok(())
        }
        Task::WindowsBuild {
            arch,
            desktop_tag,
            core_tag,
            desktop_run_id,
        } => windows::build(&arch, &desktop_tag, &core_tag, desktop_run_id.as_deref()),
        Task::WindowsTest { arch } => msi_test::verify(&arch),
        Task::Winget { dist } => winget::emit(&dist),
        #[cfg(target_os = "linux")]
        Task::Sources { core, test } => sources::paired(&root, &core, test),
        Task::LocalSdk {
            client,
            release,
            test,
        } => {
            let stage = local_sdk::Stage::new(&root, &client)?;
            let (binary, _) = stage.build(release, test)?;
            println!("{}", binary.display());
            Ok(())
        }
        #[cfg(any(target_os = "macos", windows))]
        Task::Portable { out } => portable::build(&root, &out),
        #[cfg(target_os = "linux")]
        Task::CheckPair { sdk, binary, core } => {
            let info = sdk::check_pair(&root, &sdk, &binary, &core)?;
            println!("{}", serde_json::to_string(&info)?);
            Ok(())
        }
        #[cfg(target_os = "linux")]
        Task::CheckSharedDesktop { sdk } => {
            let expected = sdk::check_shared(&root, sdk.as_deref())?;
            println!("{}", serde_json::to_string(&expected)?);
            Ok(())
        }
        #[cfg(target_os = "linux")]
        Task::CheckSdk { binary } => {
            let bin = match binary {
                Some(bin) => bin,
                None => package::build_debug(&root)?,
            };
            println!("{}", serde_json::to_string(&sdk::check(&root, &bin)?)?);
            Ok(())
        }
        #[cfg(target_os = "linux")]
        Task::Gui {
            archive,
            core_archive,
            previous_core_archive,
            runtime_dir,
        } => package::gui(
            &root,
            archive.as_deref(),
            core_archive.as_deref(),
            previous_core_archive.as_deref(),
            runtime_dir.as_deref(),
        ),
        #[cfg(target_os = "linux")]
        Task::Package { out } => package::build(&root, &out),
        #[cfg(target_os = "linux")]
        Task::SystemPackages { stage, out } => system::package(&stage, &out, None),
        #[cfg(target_os = "linux")]
        Task::TestUpgrade {
            core_dir,
            desktop_dir,
            next_binary,
            next_core_dir,
        } => upgrade::test(&core_dir, &desktop_dir, &next_binary, &next_core_dir),
        #[cfg(target_os = "linux")]
        Task::Aur { dist, out } => aur::render(&dist, &out),
        #[cfg(target_os = "linux")]
        Task::AurTest { binary } => aur::test(&binary),
        #[cfg(target_os = "linux")]
        Task::AurUpgrade {
            old_core,
            core,
            first,
            next,
            next_core,
        } => aur::upgrade(&old_core, &core, &first, &next, &next_core),
        #[cfg(target_os = "linux")]
        Task::Release {
            builds,
            out,
            publish,
        } => release::assemble(&root, &builds, &out, publish),
    }
}
