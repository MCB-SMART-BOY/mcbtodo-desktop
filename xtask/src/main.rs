mod aur;
mod common;
mod package;
mod release;
mod sdk;
mod system;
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
    /// Check the locked SDK graph and linked build information. Prints JSON.
    CheckSdk {
        #[arg(long)]
        binary: Option<PathBuf>,
    },
    /// Run the isolated GUI suite with the checksum-pinned core release.
    Gui {
        #[arg(long)]
        archive: Option<PathBuf>,
        /// Use a local copy of the pinned release instead of downloading it.
        #[arg(long)]
        core_archive: Option<PathBuf>,
    },
    /// Build a native distribution from the clean, exact desktop tag.
    Package { out: PathBuf },
    /// Build DEB and RPM from an already staged desktop tree.
    SystemPackages { stage: PathBuf, out: PathBuf },
    /// Exercise DEB and RPM upgrades in private databases under an isolated user namespace.
    TestUpgrade {
        core_dir: PathBuf,
        desktop_dir: PathBuf,
        next_binary: PathBuf,
    },
    /// Generate both Arch recipes from validated x86_64 and aarch64 assets.
    Aur { dist: PathBuf, out: PathBuf },
    /// Check the source and prebuilt recipes against a local desktop binary.
    AurTest { binary: PathBuf },
    /// Exercise upgrading Arch packages in an isolated pacman root.
    AurUpgrade {
        old_core: PathBuf,
        core: PathBuf,
        first: PathBuf,
        next: PathBuf,
    },
    /// Verify and combine the two native builds. Upload only with --publish.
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
    if !matches!(cli.task, Task::CheckSdk { .. }) {
        rustix::process::umask(rustix::fs::Mode::from_raw_mode(0o022));
    }
    let root = root();
    match cli.task {
        Task::CheckSdk { binary } => {
            let bin = match binary {
                Some(bin) => bin,
                None => package::build_debug(&root)?,
            };
            println!("{}", serde_json::to_string(&sdk::check(&root, &bin)?)?);
            Ok(())
        }
        Task::Gui {
            archive,
            core_archive,
        } => package::gui(&root, archive.as_deref(), core_archive.as_deref()),
        Task::Package { out } => package::build(&root, &out),
        Task::SystemPackages { stage, out } => system::package(&stage, &out, None),
        Task::TestUpgrade {
            core_dir,
            desktop_dir,
            next_binary,
        } => upgrade::test(&core_dir, &desktop_dir, &next_binary),
        Task::Aur { dist, out } => aur::render(&dist, &out),
        Task::AurTest { binary } => aur::test(&binary),
        Task::AurUpgrade {
            old_core,
            core,
            first,
            next,
        } => aur::upgrade(&old_core, &core, &first, &next),
        Task::Release {
            builds,
            out,
            publish,
        } => release::assemble(&root, &builds, &out, publish),
    }
}
