//! Resolve both Android hosts against the published SDK in a disposable pair.
//! Only the staged copies may acquire new registry entries in their lockfiles.
use std::{
    collections::BTreeMap,
    env,
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
    process::Command,
};

use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use toml_edit::{DocumentMut, Item, TableLike, value};

use crate::{TARGETS, checked, output};

const REGISTRY: &str = "registry+https://github.com/rust-lang/crates.io-index";
const PUBLIC: [&str; 9] = [
    "mcbtodo-application",
    "mcbtodo-client",
    "mcbtodo-domain",
    "mcbtodo-platform",
    "mcbtodo-ports",
    "mcbtodo-protocol",
    "mcbtodo-storage-sqlite",
    "mcbtodo-vault",
    "mcbtodo-workflow",
];
// Cargo locks target-specific packages even when they are absent from the
// Android graph. Check these against Desktop without linking them into the APK.
const LINUX_ADAPTERS: [&str; 4] = [
    "mcbtodo-agent-codex",
    "mcbtodo-agent-omp",
    "mcbtodo-agent-opencode",
    "mcbtodo-agent-pi",
];
const SDK_FEATURES: [&str; 6] = [
    "host",
    "interactive",
    "markdown",
    "msgvault",
    "native-agent",
    "vault-service",
];
const SDK_PATH: &str = "../../../mcbtodo/crates/client";
const USAGE: &str = "cargo xtask registry-release [--check] <new staging directory>";

fn manifest(dir: &Path) -> Result<DocumentMut> {
    let path = dir.join("Cargo.toml");
    fs::read_to_string(&path)?
        .parse()
        .with_context(|| format!("parsing {}", path.display()))
}

fn published_sdk(doc: &DocumentMut) -> Result<&str> {
    let client = doc
        .get("dependencies")
        .and_then(|d| d.get("mcbtodo-client"))
        .context("missing Desktop SDK")?;
    let client = if client.get("workspace").and_then(Item::as_bool) == Some(true) {
        doc.get("workspace")
            .and_then(|workspace| workspace.get("dependencies"))
            .and_then(|deps| deps.get("mcbtodo-client"))
            .context("missing shared Desktop SDK")?
    } else {
        client
    };
    ensure!(
        client.get("path").is_none() && client.get("git").is_none(),
        "registry-release requires a published SDK, use cargo xtask build for development sources"
    );
    let pin = client
        .get("version")
        .and_then(Item::as_str)
        .and_then(|s| s.strip_prefix('='))
        .context("Desktop must pin a published SDK")?;
    ensure!(
        pin.split('.').count() == 3
            && pin
                .split('.')
                .all(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())),
        "invalid SDK version {pin}"
    );
    Ok(pin)
}

// Keep each dependency's feature flags, target restrictions, and version pin.
// Refuse to change an unexpected path to a different source.
fn normalize_dependencies(table: &mut dyn TableLike, sdk: &str) -> Result<()> {
    let Some(deps) = table
        .get_mut("dependencies")
        .and_then(Item::as_table_like_mut)
    else {
        return Ok(());
    };
    for name in PUBLIC {
        let Some(dep) = deps.get_mut(name).and_then(Item::as_table_like_mut) else {
            continue;
        };
        let Some(path) = dep.get("path").and_then(Item::as_str) else {
            continue;
        };
        let crate_name = &name["mcbtodo-".len()..];
        if name == "mcbtodo-client" && path == SDK_PATH {
            let pin = format!("={sdk}");
            if let Some(version) = dep.get("version") {
                ensure!(
                    version.as_str() == Some(&pin),
                    "Android SDK must match the Desktop pin {pin}"
                );
            } else {
                dep.insert("version", value(pin));
            }
        } else {
            ensure!(
                path == format!("../../crates/{crate_name}")
                    || path == format!("../../../crates/{crate_name}"),
                "unexpected path for {name}: {path}"
            );
        }
        dep.remove("path");
    }
    Ok(())
}

fn normalize(doc: &mut DocumentMut, sdk: &str) -> Result<()> {
    normalize_dependencies(doc.as_table_mut(), sdk)?;
    if let Some(workspace) = doc.get_mut("workspace").and_then(Item::as_table_like_mut) {
        normalize_dependencies(workspace, sdk)?;
    }
    if let Some(targets) = doc.get_mut("target").and_then(Item::as_table_mut) {
        for (_, target) in targets.iter_mut() {
            normalize_dependencies(
                target.as_table_like_mut().context("invalid target table")?,
                sdk,
            )?;
        }
    }
    if let Some(patch) = doc.get_mut("patch").and_then(Item::as_table_mut)
        && let Some(registry) = patch.get_mut("crates-io").and_then(Item::as_table_like_mut)
        && registry
            .get("mcbtodo-client")
            .and_then(|d| d.get("path"))
            .and_then(Item::as_str)
            == Some(SDK_PATH)
    {
        registry.remove("mcbtodo-client");
        if registry.is_empty() {
            patch.remove("crates-io");
        }
    }
    Ok(())
}

fn check_lock(project: &Path) -> Result<()> {
    let lock = project.join("Cargo.lock");
    ensure!(
        lock.symlink_metadata()
            .is_ok_and(|m| m.is_file() && m.len() > 0),
        "missing or invalid input lockfile: {}",
        lock.display()
    );
    Ok(())
}

fn copy(src: &Path, dst: &Path) -> Result<()> {
    let metadata = src
        .symlink_metadata()
        .with_context(|| format!("reading {}", src.display()))?;
    if metadata.is_dir() {
        ensure!(
            !dst.starts_with(src),
            "cannot stage inside {}",
            src.display()
        );
        fs::create_dir_all(dst)?;
        for entry in src.read_dir()? {
            let entry = entry?;
            let name = entry.file_name();
            if name != "target"
                && name != ".signing"
                && entry.path().extension().is_none_or(|ext| ext != "apk")
            {
                copy(&entry.path(), &dst.join(name))?;
            }
        }
    } else {
        ensure!(
            metadata.is_file(),
            "expected a regular file: {}",
            src.display()
        );
        fs::create_dir_all(dst.parent().context("missing staging parent")?)?;
        fs::copy(src, dst)?;
    }
    Ok(())
}

fn stage(src: &Path, dst: &Path, entries: &[&str]) -> Result<()> {
    for entry in entries {
        copy(&src.join(entry), &dst.join(entry))?;
    }
    Ok(())
}

fn stage_pair(root: &Path, directory: &Path) -> Result<PathBuf> {
    let desktop = root.parent().context("missing Desktop root")?;
    let core = desktop
        .parent()
        .context("missing paired checkout")?
        .join("mcbtodo");
    for project in [
        desktop.to_owned(),
        root.to_owned(),
        root.join("shell"),
        root.join("gpui-test"),
        root.join("history-tests"),
        core.join("apps/android-owner"),
        core.join("apps/android/native"),
    ] {
        check_lock(&project)?;
    }
    fs::create_dir_all(directory.parent().context("missing output parent")?)?;
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder
        .create(directory)
        .with_context(|| format!("choose a new staging directory: {}", directory.display()))?;
    let work = directory.canonicalize()?;
    let app = work.join("mcbtodo-desktop");
    let android = app.join("android");
    let host = work.join("mcbtodo");
    stage(
        desktop,
        &app,
        &[
            "Cargo.toml",
            "Cargo.lock",
            "src",
            "assets",
            "vendor",
            "build.rs",
            "distro/mcbtodo.png",
            "THIRD-PARTY-NOTICES.md",
            "CRATES.md",
            "LICENSE",
        ],
    )?;
    stage(
        root,
        &android,
        &[
            "Cargo.toml",
            "Cargo.lock",
            "rust-toolchain.toml",
            ".cargo/config.toml",
            "xtask/Cargo.toml",
            "xtask/src",
            "xtask/tests",
            "tests/editor",
            "regression",
            "notifications",
            "transfer",
            "gpui-mobile",
            "shell",
            "gpui-test",
            "history-tests",
            "android/AndroidManifest.xml",
            "android/data_extraction_rules.xml",
            "android/NOTICE.txt",
        ],
    )?;
    stage(&core, &host, &["docs/third-party-notices.md"])?;
    stage(
        &core.join("apps/android-owner"),
        &host.join("apps/android-owner"),
        &["src", "Cargo.toml", "Cargo.lock", "tests"],
    )?;
    // Cargo resolves every member, including tools that are not packaged into GPUI.
    stage(
        &core.join("apps/android/native"),
        &host.join("apps/android/native"),
        &[
            "src",
            "Cargo.toml",
            "Cargo.lock",
            ".cargo/config.toml",
            "xtask/Cargo.toml",
            "xtask/src",
            "platform-dex/Cargo.toml",
            "platform-dex/src",
            "preview/Cargo.toml",
            "preview/src",
        ],
    )?;
    Ok(work)
}

#[derive(Deserialize)]
struct Graph {
    packages: Vec<Package>,
    resolve: Resolution,
}
#[derive(Deserialize)]
struct Package {
    name: String,
    id: String,
    source: Option<String>,
    version: String,
}
#[derive(Deserialize)]
struct Resolution {
    root: Option<String>,
    nodes: Vec<Node>,
}
#[derive(Deserialize)]
struct Node {
    id: String,
    dependencies: Vec<String>,
    features: Vec<String>,
}

impl Graph {
    fn unique(&self, name: &str) -> Result<&Package> {
        let mut matches = self.packages.iter().filter(|p| p.name == name);
        let package = matches.next().with_context(|| format!("missing {name}"))?;
        ensure!(matches.next().is_none(), "expected exactly one {name}");
        Ok(package)
    }

    fn node(&self, id: &str) -> Result<&Node> {
        self.resolve
            .nodes
            .iter()
            .find(|n| n.id == id)
            .with_context(|| format!("missing node {id}"))
    }

    fn root(&self) -> Result<&str> {
        self.resolve
            .root
            .as_deref()
            .context("missing workspace root")
    }

    fn verify(&self, linux: &Graph, project: &str, sdk: &str, core: &str) -> Result<()> {
        let dag = self.unique("meros-dag")?;
        ensure!(
            dag.source.as_deref() == Some(REGISTRY) && dag.id == linux.unique("meros-dag")?.id,
            "{project} and Desktop must use the same crates.io meros-dag package"
        );
        for name in PUBLIC {
            if project == "native" && matches!(name, "mcbtodo-client" | "mcbtodo-protocol") {
                continue;
            }
            let package = self.unique(name)?;
            // The five SDK libraries have independent versions. Bind them to
            // the exact public package identities in Desktop's locked graph.
            let version = match name {
                "mcbtodo-client" => sdk,
                "mcbtodo-application" | "mcbtodo-storage-sqlite" | "mcbtodo-vault" => core,
                _ => {
                    let base = linux.unique(name)?;
                    ensure!(
                        package.id == base.id,
                        "Desktop and {project} disagree on {name}"
                    );
                    &base.version
                }
            };
            ensure!(
                package.source.as_deref() == Some(REGISTRY) && package.version == version,
                "{name} must come from crates.io at {version}"
            );
        }
        if matches!(project, "native" | "android-owner" | "history-tests") {
            return Ok(());
        }
        let app = self.unique("mcbtodo-desktop")?;
        let client = self.unique("mcbtodo-client")?;
        let desktop = self.node(&app.id)?;
        ensure!(
            app.id == linux.root()?
                && self.node(self.root()?)?.dependencies.contains(&app.id)
                && ["default", "team", "inbox", "vault-sources"]
                    .iter()
                    .all(|f| desktop.features.iter().any(|s| s == f)),
            "the release must use the matching full Desktop workbench"
        );
        let mut features = self.node(&client.id)?.features.clone();
        features.sort_unstable();
        ensure!(
            client.id == linux.unique("mcbtodo-client")?.id
                && desktop.dependencies.contains(&client.id)
                && features == SDK_FEATURES,
            "SDK source or features changed"
        );
        Ok(())
    }
}

fn metadata(dir: &Path, target: &str, locked: bool) -> Result<Graph> {
    let mut cmd = Command::new("cargo");
    cmd.current_dir(dir).args([
        "metadata",
        "--format-version",
        "1",
        "--filter-platform",
        target,
    ]);
    if locked {
        cmd.arg("--locked");
    }
    serde_json::from_str(&output(&mut cmd)?)
        .with_context(|| format!("reading Cargo metadata for {} on {target}", dir.display()))
}

// Package IDs from cargo metadata carry the source and version but no digest.
// Compare the shared public crates in the staged locks with the Desktop lock
// and with one another (the private host needs additional core packages).
fn check_checksums(dir: &Path, seen: &mut BTreeMap<String, String>) -> Result<()> {
    let lock = fs::read_to_string(dir.join("Cargo.lock"))?.parse::<DocumentMut>()?;
    let packages = lock
        .get("package")
        .and_then(Item::as_array_of_tables)
        .context("missing packages in Cargo.lock")?;
    for package in packages {
        let name = package
            .get("name")
            .and_then(Item::as_str)
            .context("missing package name")?;
        if name != "meros-dag" && !PUBLIC.contains(&name) && !LINUX_ADAPTERS.contains(&name) {
            continue;
        }
        let digest = package
            .get("checksum")
            .and_then(Item::as_str)
            .with_context(|| format!("missing checksum for {name}"))?;
        ensure!(
            package.get("source").and_then(Item::as_str) == Some(REGISTRY)
                && digest.len() == 64
                && digest.bytes().all(|byte| byte.is_ascii_hexdigit()),
            "expected a checksummed crates.io package for {name}"
        );
        ensure!(
            seen.entry(name.to_owned())
                .or_insert_with(|| digest.to_owned())
                == digest,
            "{name} checksum mismatch in {}",
            dir.display()
        );
    }
    Ok(())
}

fn resolve(work: &Path) -> Result<()> {
    let desktop = work.join("mcbtodo-desktop");
    let core = work.join("mcbtodo/apps");
    let app = manifest(&desktop)?;
    let sdk = published_sdk(&app)?;
    let owner = manifest(&core.join("android-owner"))?;
    let version = owner
        .get("package")
        .and_then(|p| p.get("version"))
        .and_then(Item::as_str)
        .context("missing Android owner version")?;
    let host = output(Command::new("rustc").args(["--print", "host-tuple"]))?;
    let linux = metadata(&desktop, host.trim(), true)?;
    let mut checksums = BTreeMap::new();
    check_checksums(&desktop, &mut checksums)?;
    let projects = [
        ("shell", desktop.join("android/shell")),
        ("gpui-test", desktop.join("android/gpui-test")),
        ("history-tests", desktop.join("android/history-tests")),
        ("android-owner", core.join("android-owner")),
        ("native", core.join("android/native")),
    ];
    // Normalize every staged manifest before resolving transitive dependencies.
    for (_, dir) in &projects {
        let mut doc = manifest(dir)?;
        normalize(&mut doc, sdk)?;
        fs::write(dir.join("Cargo.toml"), doc.to_string())?;
    }
    for (name, dir) in projects {
        metadata(&dir, TARGETS[0], false)?;
        check_checksums(&dir, &mut checksums)?;
        for target in TARGETS {
            metadata(&dir, target, true)?.verify(&linux, name, sdk, version)?;
            println!("Verified {name} {target} against the published package graph");
        }
    }
    Ok(())
}

pub fn run(root: &Path, args: &[OsString]) -> Result<()> {
    let mut directory = None;
    let mut check = false;
    for arg in args {
        if arg == "--help" || arg == "-h" {
            println!("{USAGE}");
            return Ok(());
        }
        if arg == "--check" {
            check = true;
        } else {
            ensure!(
                directory.is_none() && !arg.is_empty() && !arg.as_encoded_bytes().starts_with(b"-"),
                USAGE
            );
            directory = Some(std::path::absolute(arg)?);
        }
    }
    let directory = directory.context(USAGE)?;
    // Reject local development dependencies before creating a staging
    // directory or allowing Cargo to resolve registry packages.
    published_sdk(&manifest(root.parent().context("missing Desktop root")?)?)?;
    let work = stage_pair(root, &directory)?;
    resolve(&work)?;
    let target = env::var_os("CARGO_TARGET_DIR")
        .map(std::path::absolute)
        .transpose()?
        .unwrap_or_else(|| work.join("target"));
    let mut cmd = Command::new("cargo");
    cmd.current_dir(work.join("mcbtodo-desktop/android"))
        .env("CARGO_TARGET_DIR", &target)
        .args(["xtask", "build"]);
    if check {
        cmd.arg("--check");
    } else {
        cmd.arg(work.join("mcbtodo-unsigned.apk"));
    }
    checked(&mut cmd)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_only_public_crates_and_preserves_target_features() -> Result<()> {
        let mut doc: DocumentMut = r#"
[workspace.dependencies]
mcbtodo-domain = { version = "=1.0.0", path = "../../../crates/domain" }
[dependencies]
mcbtodo-domain.workspace = true
mcbtodo-mobile = { path = "../android/native", default-features = false }
mcbtodo-client = { path = "../../../mcbtodo/crates/client", features = ["interactive"] }
[target.'cfg(target_os = "android")'.dependencies]
mcbtodo-application = { path = "../../crates/application", version = "=1.0.0", default-features = false }
[patch.crates-io]
mcbtodo-client = { path = "../../../mcbtodo/crates/client" }
renderer = { path = "vendor" }
"#.parse()?;
        normalize(&mut doc, "1.2.3")?;
        let doc: DocumentMut = doc.to_string().parse()?;
        assert_eq!(published_sdk(&doc)?, "1.2.3");
        assert_eq!(
            doc["dependencies"]["mcbtodo-client"]["features"][0].as_str(),
            Some("interactive")
        );
        assert_eq!(
            doc["dependencies"]["mcbtodo-mobile"]["path"].as_str(),
            Some("../android/native")
        );
        assert!(
            doc["workspace"]["dependencies"]["mcbtodo-domain"]
                .get("path")
                .is_none()
        );
        let app =
            &doc["target"][r#"cfg(target_os = "android")"#]["dependencies"]["mcbtodo-application"];
        assert!(app.get("path").is_none());
        assert_eq!(app["default-features"].as_bool(), Some(false));
        let patch = &doc["patch"]["crates-io"];
        assert!(patch.get("mcbtodo-client").is_none());
        assert_eq!(patch["renderer"]["path"].as_str(), Some("vendor"));
        Ok(())
    }

    #[test]
    fn refuses_to_rewrite_an_explicit_android_sdk_pin() -> Result<()> {
        for version in ["=0.12.0", "^0.13.0", "0.13.0"] {
            let mut doc: DocumentMut = format!(
                r#"
[dependencies]
mcbtodo-client = {{ path = "{SDK_PATH}", version = "{version}" }}
"#
            )
            .parse()?;
            let before = doc.to_string();
            assert!(normalize(&mut doc, "0.13.0").is_err());
            assert_eq!(doc.to_string(), before);
        }
        Ok(())
    }

    #[test]
    fn registry_release_rejects_a_versioned_development_path_before_staging() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path().join("android");
        let dest = temp.path().join("stage");
        fs::create_dir(&root)?;
        for prefix in [
            "[dependencies]",
            "[dependencies]\nmcbtodo-client.workspace = true\n[workspace.dependencies]",
        ] {
            let doc = format!(
                r#"{prefix}
mcbtodo-client = {{ version = "=0.13.0", path = "../mcbtodo/crates/client" }}
"#
            );
            fs::write(temp.path().join("Cargo.toml"), &doc)?;
            assert!(published_sdk(&doc.parse()?).is_err());
            assert!(run(&root, &["--check".into(), dest.clone().into()]).is_err());
            assert!(!dest.try_exists()?);
            let published = doc.replace(r#", path = "../mcbtodo/crates/client""#, "");
            assert_eq!(published_sdk(&published.parse()?)?, "0.13.0");
        }
        Ok(())
    }

    #[test]
    fn rejects_unpinned_sdk_and_an_unrelated_checkout() -> Result<()> {
        let mut doc = r#"[dependencies]
mcbtodo-client = { version = "1.0", path = "../other" }
"#
        .parse()?;
        assert!(published_sdk(&doc).is_err());
        assert!(normalize(&mut doc, "1.2.3").is_err());
        Ok(())
    }

    #[test]
    fn requires_existing_regular_nonempty_input_locks() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        let lock = root.join("Cargo.lock");
        assert!(check_lock(root).is_err());
        fs::write(&lock, "")?;
        assert!(check_lock(root).is_err());
        fs::write(&lock, "version = 4")?;
        check_lock(root)?;
        #[cfg(unix)]
        {
            fs::rename(&lock, root.join("other"))?;
            std::os::unix::fs::symlink("other", &lock)?;
            assert!(check_lock(root).is_err());
        }
        Ok(())
    }

    #[test]
    fn matches_public_checksums_across_locks_including_host_only_dependencies() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let lock = temp.path().join("Cargo.lock");
        let mut seen = BTreeMap::new();
        for name in ["mcbtodo-client", "meros-dag", "mcbtodo-vault"]
            .into_iter()
            .chain(LINUX_ADAPTERS)
        {
            let entry = |source: &str, digest: &str| {
                format!(
                    r#"
[[package]]
name = "{name}"
source = "{source}"
checksum = "{digest}"
[[package]]
name = "mcbtodo-android-owner"
"#
                )
            };
            let valid = "ab".repeat(32);
            fs::write(&lock, entry(REGISTRY, &valid))?;
            check_checksums(temp.path(), &mut seen)?;
            check_checksums(temp.path(), &mut seen)?;
            for wrong in [
                entry("path+file:///test", &valid),
                entry(REGISTRY, "bad"),
                entry(REGISTRY, &"cd".repeat(32)),
            ] {
                fs::write(&lock, wrong)?;
                assert!(check_checksums(temp.path(), &mut seen).is_err());
            }
        }
        Ok(())
    }

    #[test]
    fn rejects_duplicate_public_crates_even_if_the_sdk_is_unique() {
        let mut graph = Graph {
            packages: PUBLIC
                .iter()
                .chain(["meros-dag"].iter())
                .map(|name| Package {
                    id: name.to_string(),
                    name: name.to_string(),
                    source: Some(REGISTRY.to_owned()),
                    version: "1.0.0".to_owned(),
                })
                .collect(),
            resolve: Resolution {
                root: None,
                nodes: vec![],
            },
        };
        let valid = |g: &Graph| g.verify(g, "android-owner", "1.0.0", "1.0.0").is_ok();
        assert!(valid(&graph));
        let base = graph
            .packages
            .iter_mut()
            .find(|p| p.name == "mcbtodo-domain")
            .unwrap();
        base.version = "0.9.0".into();
        assert!(valid(&graph));
        graph.packages[0].version = "0.9.0".into();
        assert!(!valid(&graph));
        graph.packages[0].version = "1.0.0".into();
        let mut dag = graph.packages.pop().unwrap();
        assert!(!valid(&graph));
        dag.source = None;
        graph.packages.push(dag);
        assert!(!valid(&graph));
        graph.packages.last_mut().unwrap().source = Some(REGISTRY.to_owned());
        let linux = Graph {
            packages: vec![Package {
                id: "meros-dag@different-release".into(),
                name: "meros-dag".into(),
                version: "2.0.0".into(),
                source: Some(REGISTRY.to_owned()),
            }],
            resolve: Resolution {
                root: None,
                nodes: vec![],
            },
        };
        for host in [
            "native",
            "android-owner",
            "history-tests",
            "gpui-test",
            "shell",
        ] {
            let error = graph.verify(&linux, host, "1.0.0", "1.0.0").unwrap_err();
            assert!(error.to_string().contains("meros-dag"));
        }
        graph.packages.push(Package {
            id: "other".to_owned(),
            name: "mcbtodo-vault".to_owned(),
            source: None,
            version: "1.0.0".to_owned(),
        });
        assert!(!valid(&graph));
        graph.packages.pop();
        graph.packages[0].source = None;
        assert!(!valid(&graph));
    }
}
