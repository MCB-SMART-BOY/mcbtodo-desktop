#[cfg(target_os = "linux")]
mod aur;
mod common;
mod local_sdk;
mod notices;
#[cfg(target_os = "linux")]
mod package;
mod portable;
#[cfg(target_os = "linux")]
mod release;
mod sdk;
#[cfg(target_os = "linux")]
mod sources;
#[cfg(target_os = "linux")]
mod system;
#[cfg(target_os = "linux")]
mod upgrade;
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
    ) {
        rustix::process::umask(rustix::fs::Mode::from_raw_mode(0o022));
    }
    let root = root();
    match cli.task {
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
