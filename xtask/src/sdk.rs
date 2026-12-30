//! Check the resolved Desktop graph, then compare the binary against that graph.
//! Only the linked SDK can tell us the IPC version.

use std::{
    path::{Path, PathBuf},
    process::Command,
};

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{BuildInfo, output};

const REGISTRY: &str = "registry+https://github.com/rust-lang/crates.io-index";
const SDK_FEATURES: [&str; 6] = [
    "host",
    "interactive",
    "markdown",
    "msgvault",
    "native-agent",
    "vault-service",
];
const RENDERER: &str = "mcbtodo-gpui-linux";
const LINUX_AGENTS: [&str; 4] = [
    "mcbtodo-agent-codex",
    "mcbtodo-agent-omp",
    "mcbtodo-agent-opencode",
    "mcbtodo-agent-pi",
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
    manifest_path: PathBuf,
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
    #[cfg(target_os = "linux")]
    #[serde(default)]
    dependencies: Vec<String>,
}

fn host_graph(root: &Path, locked: bool) -> Result<Metadata> {
    let rustc = output(Command::new("rustc").current_dir(root).arg("-vV"))?;
    let host = rustc
        .lines()
        .find_map(|line| line.strip_prefix("host: "))
        .context("rustc did not report a host triple")?;
    let mut cargo = Command::new("cargo");
    cargo.current_dir(root).arg("metadata");
    if locked {
        cargo.arg("--locked");
    }
    let json = output(cargo.args(["--format-version", "1", "--filter-platform", host]))?;
    crate::notices::check(root)?;
    serde_json::from_str(&json).context("reading Cargo metadata")
}

#[cfg(any(target_os = "linux", windows))]
pub fn expected(root: &Path) -> Result<Expected> {
    validate(host_graph(root, true)?)
}

fn supports_history(metadata: &Value) -> bool {
    metadata["mcbtodo"]["conversation-api"].as_u64() == Some(1)
}

/// Only the disposable stage can update its lockfile. Capture the full Cargo ID
/// so the build can check that it actually compiled the selected SDK.
pub(super) fn resolve_local(stage: &Path, client: &Path) -> Result<(Expected, String)> {
    let graph = host_graph(stage, false)?;
    let package = graph
        .packages
        .iter()
        .find(|p| p.name == "mcbtodo-client")
        .context("missing local mcbtodo-client")?;
    let id = package.id.clone();
    Ok((validate_graph(graph, Some(client))?, id))
}

#[cfg(target_os = "linux")]
pub fn check_shared(root: &Path, sdk: Option<&Path>) -> Result<Expected> {
    // Validate the entire registry graph at the real checkout, including
    // the exact SDK and renderer. A stage may substitute the selected sibling
    // SDK, but must retain the same version, DAG pin and default features.
    let host = host_graph(root, true)?;
    let id = host.resolve.root.clone();
    let registry_id = host
        .packages
        .iter()
        .find(|p| p.name == "mcbtodo-client")
        .context("missing linked SDK")?
        .id
        .clone();
    let expected = validate(host)?;
    let client_id = if let Some(client) = sdk {
        let stage = crate::local_sdk::Stage::new(root, client)?;
        ensure!(
            stage.expected == expected,
            "local SDK version differs from the registry pin"
        );
        stage.client_id
    } else {
        registry_id
    };
    for name in ["shell", "gpui-test"] {
        let dir = root.join("android").join(name);
        crate::notices::check_dag(root, &dir)?;
        for target in ["aarch64-linux-android", "x86_64-linux-android"] {
            let json = output(Command::new("cargo").current_dir(&dir).args([
                "metadata",
                "--locked",
                "--format-version",
                "1",
                "--filter-platform",
                target,
            ]))?;
            let android = serde_json::from_str(&json)?;
            compare_android(&id, &expected, &client_id, android)
                .with_context(|| format!("checking android/{name} for {target}"))?;
        }
    }
    Ok(expected)
}

// Compare Cargo's full package IDs, not just versions. A copied UI tree or
// stale Android checkout with an identical version must also fail this check.
#[cfg(target_os = "linux")]
fn compare_android(
    desktop: &str,
    expected: &Expected,
    client_id: &str,
    graph: Metadata,
) -> Result<()> {
    let node = |id: &str| {
        graph
            .resolve
            .nodes
            .iter()
            .find(|n| n.id == id)
            .with_context(|| format!("missing resolved dependency {id}"))
    };
    let package = |name: &str| -> Result<&Package> {
        let mut matches = graph.packages.iter().filter(|p| p.name == name);
        let pkg = matches.next().with_context(|| format!("missing {name}"))?;
        ensure!(
            matches.next().is_none(),
            "multiple Android copies of {name}"
        );
        Ok(pkg)
    };
    let app = package("mcbtodo-desktop")?;
    let sdk = package("mcbtodo-client")?;
    ensure!(
        supports_history(&sdk.metadata),
        "Android requires SDK conversation-api = 1"
    );
    ensure!(
        app.id == desktop
            && app.version == expected.version
            && node(&graph.resolve.root)?.dependencies.contains(&app.id),
        "Android must depend directly on the Linux Desktop checkout"
    );
    let android = node(desktop)?;
    check_desktop_features(&android.features)?;
    ensure!(
        sdk.version == expected.sdk
            && client_id == sdk.id
            && android.dependencies.contains(&sdk.id),
        "Android Desktop must use the selected SDK version and source"
    );
    let mut features = node(&sdk.id)?.features.clone();
    features.sort_unstable();
    ensure!(features == SDK_FEATURES, "unexpected Android SDK features");
    Ok(())
}

pub fn check_desktop_features(features: &[String]) -> Result<()> {
    ensure!(
        ["default", "team", "inbox", "vault-sources"]
            .iter()
            .all(|expected| features.iter().any(|actual| actual == expected)),
        "Desktop release requires team, inbox and vault-sources in the default features"
    );
    Ok(())
}

#[cfg(any(test, target_os = "linux", windows))]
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
        app.metadata["mcbtodo"].get("workspace-ipc").is_none()
            && app.metadata["mcbtodo"].get("workspace-contract").is_none(),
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
    // Linux uses our versioned GPUI compositor. Resolve it relative to the
    // inspected Desktop manifest, including when testing an extracted tag.
    let renderer = app
        .manifest_path
        .parent()
        .context("missing Desktop directory")?
        .join("vendor/mcbtodo-gpui-linux/Cargo.toml");
    let mut renderer_seen = false;
    for package in external.clone() {
        if package.name == RENDERER {
            ensure!(
                cfg!(target_os = "linux")
                    && !renderer_seen
                    && package.source.is_none()
                    && package.manifest_path == renderer
                    && package.version == "0.14.1"
                    && app.dependencies.iter().any(|dep| dep.name == RENDERER
                        && dep.req == format!("={}", package.version)
                        && dep.kind.is_none()),
                "expected crates.io packages or the pinned Linux renderer, found {} at {}",
                package.name,
                package.manifest_path.display()
            );
            renderer_seen = true;
            continue;
        }
        if let Some(client) = candidates
            && let Some(name) = package.name.strip_prefix("mcbtodo-")
        {
            let dir = if name == "client" {
                client.to_owned()
            } else {
                client.parent().context("missing SDK parent")?.join(name)
            };
            ensure!(
                package.source.is_none()
                    && package.manifest_path.canonicalize()?
                        == dir.join("Cargo.toml").canonicalize()?,
                "unexpected local SDK source for {} at {}",
                package.name,
                package.manifest_path.display()
            );
            continue;
        }
        ensure!(
            package.source.as_deref() == Some(REGISTRY)
                && !(cfg!(target_os = "linux")
                    && matches!(
                        package.name.as_str(),
                        "gpui_renderer_wgpu" | "gpui_platform_linux"
                    )),
            "expected crates.io packages without a second Linux renderer, found {} at {}",
            package.name,
            package.manifest_path.display()
        );
    }
    ensure!(
        !cfg!(target_os = "linux") || renderer_seen,
        "missing pinned Linux renderer"
    );
    let mut clients = external.clone().filter(|p| p.name == "mcbtodo-client");
    let mut direct = app
        .dependencies
        .iter()
        .filter(|d| d.name.starts_with("mcbtodo") && d.name != RENDERER);
    let message = "desktop must use only the client SDK";
    let sdk = clients.next().context(message)?;
    let dep = direct.next().context(message)?;
    ensure!(
        supports_history(&sdk.metadata),
        "Desktop requires SDK conversation-api = 1"
    );
    ensure!(
        clients.next().is_none() && direct.next().is_none() && dep.name == sdk.name,
        "{message}"
    );
    if candidates.is_some()
        && let v = semver::Version::parse(&app.version)?
        && !v.pre.is_empty()
    {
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
    let sdk_node = nodes.next().context("missing resolved SDK features")?;
    let mut features = sdk_node.features;
    features.sort_unstable();
    ensure!(
        nodes.next().is_none() && features == SDK_FEATURES,
        "unexpected resolved SDK features"
    );

    let mut libs: Vec<_> = external
        .filter(|p| p.id != sdk.id && p.name != RENDERER && p.name.starts_with("mcbtodo"))
        .collect();
    libs.sort_unstable_by_key(|p| &p.name);
    // This SDK revision moves Linux native transports out of the client.
    // The published 0.16 SDK does not yet have these dependencies. Accept
    // exactly the graph declared by the SDK, never a partial or mixed set.
    let native = match sdk.metadata["mcbtodo"].get("native-adapters") {
        None => false,
        Some(v) if v.as_u64() == Some(1) => cfg!(target_os = "linux"),
        _ => anyhow::bail!("unknown SDK native-adapters version"),
    };
    #[cfg(target_os = "linux")]
    if native {
        for package in libs
            .iter()
            .filter(|p| LINUX_AGENTS.contains(&p.name.as_str()))
        {
            ensure!(
                sdk_node.dependencies.contains(&package.id),
                "native adapter {} is outside the SDK",
                package.name
            );
        }
    }
    let adapters = LINUX_AGENTS.into_iter().filter(|_| native);
    ensure!(
        libs.iter()
            .map(|p| p.name.as_str())
            .eq(adapters.chain(LIBRARIES)),
        "unexpected first-party dependencies in desktop"
    );
    Ok(Expected {
        version: app.version.clone(),
        sdk: sdk.version.clone(),
    })
}

#[cfg(any(target_os = "linux", windows))]
pub fn check(root: &Path, binary: &Path) -> Result<BuildInfo> {
    let expected = expected(root)?;
    let info = crate::build_info(binary)?;
    ensure!(
        info.version == expected.version && info.sdk == expected.sdk,
        "linked Desktop or SDK version does not match Cargo: expected {expected:?}, got {info:?}"
    );
    Ok(info)
}

/// Candidate version matching and SDK source checks were performed on the
/// locked graph. Release-only version rules still apply to check-sdk.
pub(super) fn check_local_binary(expected: &Expected, binary: &Path) -> Result<BuildInfo> {
    let info: BuildInfo = serde_json::from_str(&crate::probe(binary, "--build-info")?)?;
    info.validate_runtime()?;
    ensure!(
        info.version == expected.version && info.sdk == expected.sdk,
        "candidate and SDK must match the selected sources: expected {expected:?}, got {info:?}"
    );
    Ok(info)
}

#[cfg(target_os = "linux")]
pub fn check_pair(root: &Path, sdk: &Path, binary: &Path, core: &Path) -> Result<BuildInfo> {
    let stage = crate::local_sdk::Stage::new(root, sdk)?;
    let info = check_local_binary(&stage.expected, binary)?;
    crate::check_core(core, info.workspace_ipc, &info.workspace_contract, None)?;
    Ok(info)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn history_is_only_enabled_by_an_explicit_compatible_sdk() {
        for (value, want) in [
            (Value::Null, false),
            (json!("1"), false),
            (json!(2), false),
            (json!(1), true),
        ] {
            assert_eq!(
                supports_history(&json!({"mcbtodo":{"conversation-api":value}})),
                want
            );
        }
        assert!(!supports_history(&Value::Null));
        reject("conversation-api", |g| g.packages[1].metadata = Value::Null);
        reject("conversation-api", |g| {
            g.packages[1].metadata = json!({"mcbtodo":{"conversation-api":2}});
        });
    }

    fn graph() -> Metadata {
        let package = |name: &str, version: &str| {
            json!({
                "id": name, "name": name, "version": version, "source": REGISTRY,
                "manifest_path": format!("registry/{name}/Cargo.toml"),
                "metadata": null, "dependencies": []
            })
        };
        let mut app = package("mcbtodo-desktop", "0.10.1");
        app["source"] = Value::Null;
        app["manifest_path"] = json!("checkout/Cargo.toml");
        app["dependencies"] = json!([{
            "name": "mcbtodo-client", "req": "=0.10.1", "kind": null, "uses_default_features": false
        }]);
        let mut packages = vec![app, package("mcbtodo-client", "0.10.1")];
        packages[1]["metadata"] = json!({"mcbtodo":{"conversation-api":1}});
        packages.extend(LIBRARIES.map(|name| package(name, "0.9.1")));
        if cfg!(target_os = "linux") {
            packages[0]["dependencies"]
                .as_array_mut()
                .unwrap()
                .push(json!({
                    "name": RENDERER, "req": "=0.14.1", "kind": null, "uses_default_features": true
                }));
            let mut renderer = package(RENDERER, "0.14.1");
            renderer["source"] = Value::Null;
            renderer["manifest_path"] = json!("checkout/vendor/mcbtodo-gpui-linux/Cargo.toml");
            packages.push(renderer);
        }
        serde_json::from_value(json!({
            "workspace_members": ["mcbtodo-desktop"], "packages": packages,
            "resolve": {"root":"mcbtodo-desktop", "nodes": [{
                "id":"mcbtodo-client", "features":["native-agent", "interactive", "host", "markdown", "msgvault", "vault-service"]
            }, {
                "id":"mcbtodo-desktop", "features":["team", "inbox", "default", "vault-sources"]
            }]}
        })).unwrap()
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn android_rejects_a_copied_workbench_or_feature_drift() {
        let expected = validate(graph()).unwrap();
        let id = graph().resolve.root;
        let make = || {
            let mut g = graph();
            g.resolve.root = "android".into();
            g.resolve.nodes.push(Node {
                id: "android".into(),
                dependencies: vec![id.clone()],
                features: vec![],
            });
            g.resolve.nodes[1]
                .dependencies
                .push("mcbtodo-client".into());
            g
        };
        compare_android(&id, &expected, "mcbtodo-client", make()).unwrap();
        assert!(compare_android("other-checkout", &expected, "mcbtodo-client", make()).is_err());
        assert!(compare_android(&id, &expected, "other-client", make()).is_err());
        for missing in ["inbox", "vault-sources"] {
            let mut g = make();
            g.resolve.nodes[1].features.retain(|f| f != missing);
            assert!(compare_android(&id, &expected, "mcbtodo-client", g).is_err());
        }
        let mut g = make();
        g.packages[1].metadata = Value::Null;
        assert!(compare_android(&id, &expected, "mcbtodo-client", g).is_err());
        let mut g = make();
        g.resolve.nodes[0].features.clear();
        assert!(compare_android(&id, &expected, "mcbtodo-client", g).is_err());
        let mut g = make();
        g.resolve.nodes[2].dependencies.clear();
        assert!(compare_android(&id, &expected, "mcbtodo-client", g).is_err());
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
    fn only_the_pinned_in_tree_linux_renderer_may_use_a_path_source() {
        let renderer = || Package {
            id: "renderer".into(),
            name: RENDERER.into(),
            version: "0.14.1".into(),
            source: None,
            manifest_path: "checkout/vendor/mcbtodo-gpui-linux/Cargo.toml".into(),
            metadata: Value::Null,
            dependencies: vec![],
        };
        if cfg!(target_os = "linux") {
            reject("crates.io packages", |g| {
                g.packages[0].dependencies[1].req = "*".into()
            });
            for name in ["gpui_renderer_wgpu", "gpui_platform_linux"] {
                reject("crates.io packages", |g| {
                    g.packages.push(Package {
                        name: name.into(),
                        source: Some(REGISTRY.into()),
                        ..renderer()
                    });
                });
            }
            reject("missing pinned Linux renderer", |g| {
                g.packages.pop();
            });
            reject("crates.io packages", |g| {
                g.packages.last_mut().unwrap().source = Some(REGISTRY.to_string());
            });
        }
        reject("crates.io packages", |g| g.packages.push(renderer()));
        for candidate in [
            Package {
                name: "other".into(),
                ..renderer()
            },
            Package {
                version: "0.14.0".into(),
                ..renderer()
            },
            Package {
                source: Some("git+https://example.org/renderer".into()),
                ..renderer()
            },
            Package {
                manifest_path: "other/vendor/mcbtodo-gpui-linux/Cargo.toml".into(),
                ..renderer()
            },
            Package {
                manifest_path: "checkout/vendor/other/Cargo.toml".into(),
                ..renderer()
            },
        ] {
            reject("crates.io packages", |g| {
                g.packages.retain(|p| p.name != RENDERER);
                g.packages.push(candidate);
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
    fn local_sdk_requires_one_checkout_and_does_not_relax_release_checks() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let client = temp.path().join("client");
        let local = || -> Result<Metadata> {
            let mut graph = graph();
            for package in graph.packages.iter_mut().skip(1) {
                if package.name != RENDERER
                    && let Some(name) = package.name.strip_prefix("mcbtodo-")
                {
                    let dir = temp.path().join(name);
                    std::fs::create_dir_all(&dir)?;
                    package.source = None;
                    package.manifest_path = dir.join("Cargo.toml");
                    std::fs::write(&package.manifest_path, "")?;
                }
            }
            Ok(graph)
        };
        assert_eq!(validate_graph(local()?, Some(&client))?, validate(graph())?);
        assert!(validate(local()?).is_err());
        assert!(validate_graph(graph(), Some(&client)).is_err());
        let mut wrong_path = local()?;
        wrong_path.packages[2].manifest_path = client.join("Cargo.toml");
        assert!(validate_graph(wrong_path, Some(&client)).is_err());
        // Development may substitute the SDK, never the registry DAG.
        let mut untrusted = local()?;
        let mut dag = graph().packages.pop().unwrap();
        dag.name = "meros-dag".into();
        dag.id = "meros-dag".into();
        dag.source = None;
        untrusted.packages.push(dag);
        assert!(validate_graph(untrusted, Some(&client)).is_err());
        let mut mixed = local()?;
        mixed.packages[2].source = Some(REGISTRY.into());
        assert!(validate_graph(mixed, Some(&client)).is_err());

        let candidate = |mut graph: Metadata| {
            let v = "0.12.0-rc.3";
            graph.packages[0].version = v.into();
            graph.packages[1].version = v.into();
            graph.packages[0].dependencies[0].req = format!("={v}");
            graph
        };
        validate_graph(candidate(local()?), Some(&client))?;
        assert!(validate(candidate(graph())).is_err());
        Ok(())
    }

    #[test]
    fn default_release_includes_the_collaborative_workbench() {
        for missing in ["default", "team", "inbox", "vault-sources"] {
            reject("Desktop release requires", |g| {
                g.resolve.nodes[1].features.retain(|f| f != missing)
            });
        }
        reject("missing resolved Desktop features", |g| {
            g.resolve.nodes.pop();
        });
    }

    #[test]
    fn reject_unknown_agent_layout_versions() {
        for version in [json!(0), json!(2), json!("1"), json!(null)] {
            let mut g = graph();
            g.packages[1].metadata["mcbtodo"]["native-adapters"] = version;
            assert!(validate(g).is_err());
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn require_the_complete_set_of_sdk_owned_agent_adapters() -> Result<()> {
        let paired = || {
            let mut g = graph();
            g.packages[1].metadata["mcbtodo"]["native-adapters"] = json!(1);
            for name in LINUX_AGENTS {
                g.packages.push(Package {
                    id: name.into(),
                    name: name.into(),
                    version: "0.9.1".into(),
                    source: Some(REGISTRY.into()),
                    manifest_path: format!("registry/{name}/Cargo.toml").into(),
                    metadata: Value::Null,
                    dependencies: vec![],
                });
                g.resolve.nodes[0].dependencies.push(name.into());
            }
            g
        };
        validate(graph())?;
        validate(paired())?;
        let mut legacy = paired();
        legacy.packages[1].metadata = graph().packages.remove(1).metadata;
        assert!(validate(legacy).is_err());
        for name in LINUX_AGENTS {
            let mut missing = paired();
            missing.packages.retain(|p| p.name != name);
            assert!(validate(missing).is_err());
            let mut indirect = paired();
            indirect.resolve.nodes[0]
                .dependencies
                .retain(|id| id != name);
            assert!(validate(indirect).is_err());
        }
        Ok(())
    }

    #[test]
    fn check_resolved_features_and_transitive_libraries() {
        for feature in ["markdown-local", "terminal"] {
            reject("resolved SDK features", |g| {
                g.resolve.nodes[0].features.push(feature.into())
            });
        }
        for missing in SDK_FEATURES {
            reject("resolved SDK features", |g| {
                g.resolve.nodes[0].features.retain(|f| f != missing)
            });
        }

        for suffix in ["application", "storage-sqlite", "vault", "local"] {
            reject("unexpected first-party", |g| {
                let name = format!("mcbtodo-{suffix}");
                g.packages.push(Package {
                    id: name.clone(),
                    name,
                    version: "0.9.1".into(),
                    source: Some(REGISTRY.into()),
                    manifest_path: "registry/extra/Cargo.toml".into(),
                    metadata: Value::Null,
                    dependencies: vec![],
                });
            });
        }
    }
}
