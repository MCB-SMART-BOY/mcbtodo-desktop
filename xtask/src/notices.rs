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

#[derive(Deserialize, PartialEq, Eq)]
struct Package {
    name: String,
    version: String,
    source: Option<String>,
    checksum: Option<String>,
}

// Release checks require the same published DAG and checksum on both hosts.
// Development compares the actual Cargo package IDs and source paths in sdk.rs.
fn dag_pin(root: &Path) -> Result<Package> {
    let path = root.join("Cargo.lock");
    let lock: Lockfile = toml::from_str(&fs::read_to_string(&path)?)
        .with_context(|| format!("parsing {}", path.display()))?;
    let mut entries = lock.package.into_iter().filter(|p| p.name == "meros-dag");
    let pin = entries
        .next()
        .with_context(|| format!("missing meros-dag in {}", path.display()))?;
    ensure!(
        entries.next().is_none()
            && pin.source.as_deref()
                == Some("registry+https://github.com/rust-lang/crates.io-index")
            && pin
                .checksum
                .as_ref()
                .is_some_and(|s| s.len() == 64 && s.bytes().all(|c| c.is_ascii_hexdigit())),
        "expected one checksummed crates.io meros-dag in {}",
        path.display()
    );
    Ok(pin)
}

pub(super) fn check_dag(root: &Path, other: &Path) -> Result<()> {
    let desktop = dag_pin(root)?;
    let resolved = dag_pin(other)?;
    ensure!(
        desktop == resolved,
        "meros-dag lock mismatch between {} ({}) and {} ({}), review the version, checksum and THIRD-PARTY-NOTICES.md",
        root.display(),
        desktop.version,
        other.display(),
        resolved.version
    );
    Ok(())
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
        let package = found
            .next()
            .with_context(|| format!("{FILE}: {name} is absent from Cargo.lock"))?;
        let version = &package.version;
        ensure!(
            found.next().is_none(),
            "{FILE}: multiple locked versions of {name}, review attribution"
        );
        let prefix = format!("](https://crates.io/crates/{name}/");
        if name == "meros-dag" && package.source.is_none() {
            let source =
                "https://github.com/MCB-SMART-BOY/meros/tree/master/crates/mechanisms/meros-dag";
            let link = format!("[{name} {version}]({source})");
            ensure!(
                notices.contains(&link)
                    && notices.matches(source).count() == 1
                    && !notices.contains(&prefix),
                "{FILE}: expected exactly one {link} for the local DAG"
            );
            continue;
        }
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

    #[test]
    fn independent_hosts_cannot_change_the_dag_pin_during_resolution() -> Result<()> {
        let root = tempfile::tempdir()?;
        let host = tempfile::tempdir()?;
        let lock = format!(
            "{LOCK}source = 'registry+https://github.com/rust-lang/crates.io-index'\nchecksum = '{}'\n",
            "a".repeat(64)
        );
        fs::write(root.path().join("Cargo.lock"), &lock)?;
        let other = host.path().join("Cargo.lock");
        fs::write(&other, &lock)?;
        check_dag(root.path(), host.path())?;
        for bad in [
            lock.replace("0.1.1", "0.1.2"),
            lock.replace(&"a".repeat(64), &"b".repeat(64)),
            lock.replace("github.com", "example.org"),
            lock.replace("meros-dag", "unrelated"),
            format!("{lock}{lock}"),
            LOCK.to_owned(),
        ] {
            fs::write(&other, bad)?;
            assert!(check_dag(root.path(), host.path()).is_err());
        }
        Ok(())
    }

    const LOCK: &str = "[[package]]\nname = 'meros-dag'\nversion = '0.1.1'\n";
    const LINK: &str = "[meros-dag 0.1.1](https://crates.io/crates/meros-dag/0.1.1)";

    #[test]
    fn distributed_notices_match_the_desktop_lockfile() {
        check(Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap()).unwrap();
    }

    #[test]
    fn checks_the_label_and_destination_against_the_locked_version() {
        let published =
            format!("{LOCK}source = 'registry+https://github.com/rust-lang/crates.io-index'\n");
        let check = |text: &str| validate(&published, text, &["meros-dag"]);
        assert!(validate(LOCK, LINK, &["meros-dag"]).is_err());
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
