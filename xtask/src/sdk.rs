//! Check the resolved Desktop graph, then compare the binary against that graph.
//! Only the linked SDK can tell us the IPC version.

use std::{path::Path, process::Command};

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{BuildInfo, build_info, output};

const REGISTRY: &str = "registry+https://github.com/rust-lang/crates.io-index";
const SDK_FEATURES: [&str; 5] = [
    "host",
    "interactive",
    "markdown",
    "msgvault",
    "native-agent",
];
const LIBRARIES: [&str; 5] = [
    "mcbtodo-domain",
    "mcbtodo-platform",
    "mcbtodo-ports",
    "mcbtodo-protocol",
    "mcbtodo-workflow",
];

#[derive(Debug, Clone, Serialize, Eq, PartialEq)]
pub struct Expected {
    pub version: String,
    pub sdk: String,
}

// Deserialize just the fields needed from Cargo's format-version 1.
#[derive(Deserialize)]
struct Metadata {
    workspace_members: Vec<String>,
    packages: Vec<Package>,
    resolve: Resolution,
}

#[derive(Deserialize)]
struct Package {
    id: String,
    name: String,
    version: String,
    source: Option<String>,
    #[serde(default)]
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    manifest_path: std::path::PathBuf,
    metadata: Value,
    dependencies: Vec<Dependency>,
}

#[derive(Deserialize)]
struct Dependency {
    name: String,
    req: String,
    kind: Option<String>,
    uses_default_features: bool,
}

#[derive(Deserialize)]
struct Resolution {
    root: String,
    nodes: Vec<Node>,
}

#[derive(Deserialize)]
struct Node {
    id: String,
    features: Vec<String>,
}

pub fn expected(root: &Path) -> Result<Expected> {
    crate::notices::check(root)?;
    let rustc = output(Command::new("rustc").current_dir(root).arg("-vV"))?;
    let host = rustc
        .lines()
        .find_map(|line| line.strip_prefix("host: "))
        .context("rustc did not report a host triple")?;
    let json = output(Command::new("cargo").current_dir(root).args([
        "metadata",
        "--locked",
        "--format-version",
        "1",
        "--filter-platform",
        host,
    ]))?;
    validate(serde_json::from_str(&json).context("reading Cargo metadata")?)
}

pub fn check_desktop_features(features: &[String]) -> Result<()> {
    ensure!(
        ["default", "team", "inbox"]
            .iter()
            .all(|expected| features.iter().any(|actual| actual == expected)),
        "Desktop release requires team and inbox in the default features"
    );
    Ok(())
}

fn validate(graph: Metadata) -> Result<Expected> {
    validate_graph(graph, None)
}

fn validate_graph(graph: Metadata, candidates: Option<&Path>) -> Result<Expected> {
    let root = &graph.resolve.root;
    let app = graph
        .packages
        .iter()
        .find(|p| p.id == *root)
        .context("missing root package")?;
    ensure!(
        graph.workspace_members == std::slice::from_ref(root) && app.name == "mcbtodo-desktop",
        "expected a standalone desktop"
    );
    ensure!(
        app.metadata["mcbtodo"].get("workspace-ipc").is_none(),
        "workspace IPC must come from the linked SDK"
    );
    let desktop_node = graph
        .resolve
        .nodes
        .iter()
        .find(|node| node.id == *root)
        .context("missing resolved Desktop features")?;
    check_desktop_features(&desktop_node.features)?;
    let external = graph.packages.iter().filter(|p| p.id != *root);
    for p in external.clone() {
        if let Some(sdk) = candidates
            && p.name.starts_with("mcbtodo-")
        {
            let name = p.name.trim_start_matches("mcbtodo-");
            ensure!(
                p.source.is_none()
                    && p.manifest_path.canonicalize()?
                        == sdk.join(name).join("Cargo.toml").canonicalize()?,
                "unexpected local SDK source for {}",
                p.name
            );
        } else {
            ensure!(
                p.source.as_deref() == Some(REGISTRY),
                "expected crates.io packages only"
            );
        }
    }
    let mut clients = external.clone().filter(|p| p.name == "mcbtodo-client");
    let mut direct = app
        .dependencies
        .iter()
        .filter(|d| d.name.starts_with("mcbtodo"));
    let message = "desktop must use only the client SDK";
    let sdk = clients.next().context(message)?;
    let dep = direct.next().context(message)?;
    ensure!(
        clients.next().is_none() && direct.next().is_none() && dep.name == sdk.name,
        "{message}"
    );
    if candidates.is_some() {
        let v = semver::Version::parse(&app.version)?;
        ensure!(
            app.version == sdk.version && v.pre.as_str().starts_with("rc.") && v.build.is_empty(),
            "expected matching local release candidates"
        );
    } else {
        crate::check_versions(&app.version, &sdk.version)?;
    }
    ensure!(
        dep.req == format!("={}", sdk.version) && dep.kind.is_none() && !dep.uses_default_features,
        "pin the SDK exactly without defaults"
    );
    // Only resolved features account for feature unification through other dependencies.
    let mut nodes = graph
        .resolve
        .nodes
        .into_iter()
        .filter(|node| node.id == sdk.id);
    let mut features = nodes
        .next()
        .context("missing resolved SDK features")?
        .features;
    features.sort_unstable();
    ensure!(
        nodes.next().is_none() && features == SDK_FEATURES,
        "unexpected resolved SDK features"
    );

    let mut libs: Vec<_> = external
        .filter(|p| p.id != sdk.id && p.name.starts_with("mcbtodo"))
        .collect();
    libs.sort_unstable_by_key(|p| &p.name);
    ensure!(
        libs.iter().map(|p| p.name.as_str()).eq(LIBRARIES),
        "unexpected first-party dependencies in desktop"
    );
    Ok(Expected {
        version: app.version.clone(),
        sdk: sdk.version.clone(),
    })
}

pub fn check(root: &Path, binary: &Path) -> Result<BuildInfo> {
    let expected = expected(root)?;
    let info = build_info(binary)?;
    ensure!(
        info.version == expected.version && info.sdk == expected.sdk,
        "linked Desktop or SDK version does not match Cargo: expected {expected:?}, got {info:?}"
    );
    Ok(info)
}

/// The release validator still requires stable releases and registry sources.
/// Local candidates must match the exact directory selected by the caller.
#[cfg(target_os = "linux")]
pub fn check_pair(root: &Path, sdk: &Path, binary: &Path, core: &Path) -> Result<BuildInfo> {
    crate::notices::check(root)?;
    let sdk = sdk.canonicalize()?;
    let config = format!(
        "patch.crates-io.mcbtodo-client.path={}",
        serde_json::to_string(&sdk)?
    );
    let rustc = output(Command::new("rustc").arg("-vV"))?;
    let host = rustc
        .lines()
        .find_map(|s| s.strip_prefix("host: "))
        .context("missing rustc host")?;
    let json = output(Command::new("cargo").current_dir(root).args([
        "--config",
        &config,
        "metadata",
        "--locked",
        "--format-version",
        "1",
        "--filter-platform",
        host,
    ]))?;
    let expected = validate_graph(
        serde_json::from_str(&json)?,
        Some(sdk.parent().context("SDK directory")?),
    )?;
    let info: BuildInfo = serde_json::from_str(&crate::probe(binary, "--build-info")?)?;
    ensure!(
        info.version == expected.version && info.sdk == expected.sdk,
        "candidate and SDK must match the locked sources"
    );
    crate::check_core(
        core,
        info.workspace_ipc,
        Some(&info.workspace_contract),
        None,
    )?;
    Ok(info)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn graph() -> Metadata {
        let package = |name: &str, version: &str| {
            json!({
                "id": name, "name": name, "version": version, "source": REGISTRY,
                "metadata": null, "dependencies": []
            })
        };
        let mut app = package("mcbtodo-desktop", "0.10.1");
        app["source"] = Value::Null;
        app["dependencies"] = json!([{
            "name": "mcbtodo-client", "req": "=0.10.1", "kind": null, "uses_default_features": false
        }]);
        let mut packages = vec![app, package("mcbtodo-client", "0.10.1")];
        packages.extend(LIBRARIES.map(|name| package(name, "0.9.1")));
        serde_json::from_value(json!({
            "workspace_members": ["mcbtodo-desktop"], "packages": packages,
            "resolve": {"root":"mcbtodo-desktop", "nodes": [{
                "id":"mcbtodo-client", "features":["native-agent", "interactive", "host", "markdown", "msgvault"]
            }, {
                "id":"mcbtodo-desktop", "features":["team", "inbox", "default"]
            }]}
        })).unwrap()
    }

    fn reject(why: &str, change: impl FnOnce(&mut Metadata)) {
        let mut bad = graph();
        change(&mut bad);
        let error = validate(bad).unwrap_err();
        assert!(
            error.to_string().contains(why),
            "expected {why}, got {error}"
        );
    }

    #[test]
    fn independent_patches_and_protocol_version() {
        let mut data = graph();
        let current = validate(graph()).unwrap();
        assert_eq!(current.sdk, "0.10.1");
        data.packages[2].version = "1.0.0".into();
        assert_eq!(validate(data).unwrap(), current);
        let mut data = graph();
        data.packages[0].version = "0.10.2".into();
        assert_eq!(validate(data).unwrap().version, "0.10.2");
        let mut data = graph();
        data.packages[0].dependencies[0].req = "=0.10.2".into();
        data.packages[1].version = "0.10.2".into();
        let updated = validate(data).unwrap();
        assert_eq!(updated.version, current.version);
        assert_eq!(updated.sdk, "0.10.2");
        reject("pin the SDK", |g| g.packages[1].version = "0.10.2".into());
        for version in ["1.10.0", "0.9.1"] {
            reject("share major and minor", |g| {
                g.packages[0].version = version.into()
            });
        }
        for value in [json!(999), json!(-3.5), Value::Null] {
            reject("workspace IPC", |g| {
                g.packages[0].metadata = json!({"mcbtodo":{"workspace-ipc":value}})
            });
        }
    }

    #[test]
    fn only_the_pinned_registry_client_can_be_direct() {
        reject("standalone", |g| g.workspace_members.push("other".into()));
        reject("crates.io packages", |g| g.packages[1].source = None);
        reject("pin the SDK", |g| {
            g.packages[0].dependencies[0].req = "*".into()
        });
        reject("pin the SDK", |g| {
            g.packages[0].dependencies[0].uses_default_features = true
        });
        reject("pin the SDK", |g| {
            g.packages[0].dependencies[0].kind = Some("dev".into())
        });
        reject("only the client SDK", |g| {
            g.packages[0].dependencies.push(Dependency {
                name: "mcbtodo-domain".into(),
                req: "*".into(),
                kind: None,
                uses_default_features: false,
            })
        });
    }

    #[test]
    fn default_release_includes_the_collaborative_workbench() {
        for missing in ["default", "team", "inbox"] {
            reject("Desktop release requires", |g| {
                g.resolve.nodes[1].features.retain(|f| f != missing)
            });
        }
        reject("missing resolved Desktop features", |g| {
            g.resolve.nodes.pop();
        });
    }

    #[test]
    fn check_resolved_features_and_transitive_libraries() {
        for feature in ["markdown-local", "terminal"] {
            reject("resolved SDK features", |g| {
                g.resolve.nodes[0].features.push(feature.into())
            });
        }
        reject("resolved SDK features", |g| {
            g.resolve.nodes[0].features.retain(|f| f != "markdown")
        });

        for suffix in ["application", "storage-sqlite", "vault", "local"] {
            reject("unexpected first-party", |g| {
                let name = format!("mcbtodo-{suffix}");
                g.packages.push(Package {
                    manifest_path: Default::default(),
                    id: name.clone(),
                    name,
                    version: "0.9.1".into(),
                    source: Some(REGISTRY.into()),
                    metadata: Value::Null,
                    dependencies: vec![],
                });
            });
        }
    }
}
