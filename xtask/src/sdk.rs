//! Check the resolved Desktop graph, then compare the binary against that graph.
//! Only the linked SDK can tell us the IPC version.

use std::{path::Path, process::Command};

use anyhow::{Context, Result, ensure};
use semver::Version;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{BuildInfo, build_info, output};

const REGISTRY: &str = "registry+https://github.com/rust-lang/crates.io-index";
const FEATURES: [&str; 4] = ["host", "interactive", "markdown", "native-agent"];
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
    pub core: String,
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

fn validate(graph: Metadata) -> Result<Expected> {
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
    let external = graph.packages.iter().filter(|p| p.id != *root);
    ensure!(
        external
            .clone()
            .all(|p| p.source.as_deref() == Some(REGISTRY)),
        "expected crates.io packages only"
    );
    let mut clients = external.clone().filter(|p| p.name == "mcbtodo-client");
    let direct: Vec<_> = app
        .dependencies
        .iter()
        .filter(|d| d.name.starts_with("mcbtodo"))
        .collect();
    let message = "desktop must use only the client SDK";
    let sdk = clients.next().context(message)?;
    ensure!(
        clients.next().is_none()
            && !direct.is_empty()
            && direct.iter().all(|dep| dep.name == sdk.name),
        "{message}"
    );
    let desktop = Version::parse(&app.version)?;
    let client = Version::parse(&sdk.version)?;
    ensure!(
        (desktop.major, desktop.minor) == (client.major, client.minor),
        "Desktop and SDK must share major and minor versions"
    );
    ensure!(
        direct
            .iter()
            .all(|dep| dep.req == format!("={}", sdk.version)
                && dep.kind.is_none()
                && !dep.uses_default_features),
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
        nodes.next().is_none() && features == FEATURES,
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
    let protocol = libs
        .iter()
        .find(|p| p.name == "mcbtodo-protocol")
        .context("missing protocol")?;
    ensure!(
        libs.iter().all(|p| p.version == protocol.version),
        "mixed workspace library versions"
    );
    Ok(Expected {
        version: app.version.clone(),
        sdk: sdk.version.clone(),
        core: protocol.version.clone(),
    })
}

pub fn check(root: &Path, binary: &Path) -> Result<BuildInfo> {
    let expected = expected(root)?;
    let info = build_info(binary)?;
    ensure!(
        info.version == expected.version && info.sdk == expected.sdk && info.core == expected.core,
        "linked desktop, SDK or runtime contract does not match Cargo: expected {expected:?}, got {info:?}"
    );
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
        let mut app = package("mcbtodo-desktop", "0.8.0");
        app["source"] = Value::Null;
        app["dependencies"] = json!([{
            "name": "mcbtodo-client", "req": "=0.8.1", "kind": null, "uses_default_features": false
        }]);
        let mut packages = vec![app, package("mcbtodo-client", "0.8.1")];
        packages.extend(LIBRARIES.map(|name| package(name, "0.7.2")));
        serde_json::from_value(json!({
            "workspace_members": ["mcbtodo-desktop"], "packages": packages,
            "resolve": {"root":"mcbtodo-desktop", "nodes": [{
                "id":"mcbtodo-client", "features":["native-agent", "interactive", "host", "markdown"]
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
        assert_eq!(current.sdk, "0.8.1");
        assert_eq!(current.core, "0.7.2");
        data.packages[0].version = "0.8.2".into();
        assert_eq!(validate(data).unwrap().version, "0.8.2");
        for version in ["1.8.0", "0.9.0"] {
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
    fn check_resolved_features_and_transitive_libraries() {
        for feature in ["markdown-local", "terminal"] {
            reject("resolved SDK features", |g| {
                g.resolve.nodes[0].features.push(feature.into())
            });
        }
        reject("resolved SDK features", |g| {
            g.resolve.nodes[0].features.retain(|f| f != "markdown")
        });
        reject("mixed workspace library versions", |g| {
            g.packages[2].version = "0.0.0".into()
        });
        for suffix in ["application", "storage-sqlite", "vault", "local"] {
            reject("unexpected first-party", |g| {
                let name = format!("mcbtodo-{suffix}");
                g.packages.push(Package {
                    id: name.clone(),
                    name,
                    version: "0.7.2".into(),
                    source: Some(REGISTRY.into()),
                    metadata: Value::Null,
                    dependencies: vec![],
                });
            });
        }
    }
}
