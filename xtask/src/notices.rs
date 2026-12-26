//! Check the crates explicitly attributed in the distributed notices.
//! The host-filtered SDK graph omits dependencies of other platforms.
use std::{fs, path::Path};

use anyhow::{Context, Result, ensure};
use serde::Deserialize;

const FILE: &str = "THIRD-PARTY-NOTICES.md";
const CRATES: &[&str] = &[
    "gpui-kit",
    "gpui-kit-assets",
    "gpui_renderer_wgpu",
    "option-ext",
    "ureq",
    "ureq-proto",
    "utf8-zero",
    "percent-encoding",
    "http",
    "httparse",
    "bytes",
    "meros-dag",
    "winapi-util",
    "windows-permissions",
    "winsafe",
    "unicode-normalization",
    "rustls",
    "rustls-pki-types",
    "zeroize",
    "rustls-webpki",
    "untrusted",
    "subtle",
    "aws-lc-rs",
    "aws-lc-sys",
    "cmake",
    "dunce",
    "jobserver",
];

#[derive(Deserialize)]
struct Lockfile {
    package: Vec<Package>,
}

#[derive(Deserialize)]
struct Package {
    name: String,
    version: String,
}

pub fn check(root: &Path) -> Result<()> {
    let lock = fs::read_to_string(root.join("Cargo.lock")).context("reading Desktop Cargo.lock")?;
    let notices = fs::read_to_string(root.join(FILE)).context(FILE)?;
    validate(&lock, &notices, CRATES)
}

fn validate(lock: &str, notices: &str, crates: &[&str]) -> Result<()> {
    let lock: Lockfile = toml::from_str(lock).context("parsing Desktop Cargo.lock")?;
    for &name in crates {
        let mut found = lock.package.iter().filter(|p| p.name == name);
        let version = &found
            .next()
            .with_context(|| format!("{FILE}: {name} is absent from Cargo.lock"))?
            .version;
        ensure!(
            found.next().is_none(),
            "{FILE}: multiple locked versions of {name}, review attribution"
        );
        let prefix = format!("](https://crates.io/crates/{name}/");
        let link = format!("[{name} {version}{prefix}{version})");
        ensure!(
            notices.contains(&link) && notices.matches(&prefix).count() == 1,
            "{FILE}: expected exactly one {link} matching Cargo.lock"
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOCK: &str = "[[package]]\nname = 'meros-dag'\nversion = '0.1.1'\n";
    const LINK: &str = "[meros-dag 0.1.1](https://crates.io/crates/meros-dag/0.1.1)";

    #[test]
    fn distributed_notices_match_the_desktop_lockfile() {
        check(Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap()).unwrap();
    }

    #[test]
    fn checks_the_label_and_destination_against_the_locked_version() {
        let check = |text: &str| validate(LOCK, text, &["meros-dag"]);
        check(LINK).unwrap();
        let stale = LINK.replace("0.1.1", "0.1.0");
        for text in [
            String::new(),
            stale.clone(),
            LINK.replace(" 0.1.1", " 0.1.0"),
            LINK.replace("/0.1.1", "/0.1.0"),
            format!("{LINK}\n{stale}"),
        ] {
            assert!(check(&text).unwrap_err().to_string().contains(LINK));
        }
    }

    #[test]
    fn requires_review_when_a_noticed_dependency_disappears_or_splits() {
        let other = LOCK.replace("meros-dag", "unrelated");
        assert!(validate(&other, LINK, &["meros-dag"]).is_err());
        let split = format!("{LOCK}{}", LOCK.replace("0.1.1", "0.2.0"));
        assert!(validate(&split, LINK, &["meros-dag"]).is_err());
    }
}
