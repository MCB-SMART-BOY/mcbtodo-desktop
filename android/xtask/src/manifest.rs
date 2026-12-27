//! Check aapt's view of the linked manifest and the linked XML entry.
use anyhow::{Context, Result, ensure};
use std::collections::BTreeMap;

pub(super) fn verify(manifest: &str, resources: &str, rules: &str, lab: bool) -> Result<()> {
    let mut tags = Vec::new();
    let mut app = BTreeMap::new();
    for line in manifest.lines().map(str::trim) {
        if let Some(tag) = line.strip_prefix("E: ") {
            tags.push(tag.split_whitespace().next().context("invalid element")?);
        } else if tags.last() == Some(&"application")
            && let Some(raw) = line.strip_prefix("A: android:")
        {
            let (key, value) = raw
                .split_once('=')
                .context("malformed application attribute")?;
            let name = key.split('(').next().context("missing attribute name")?;
            ensure!(
                app.insert(name, value).is_none(),
                "duplicate attribute {name}"
            );
        }
    }
    let mut allowed = vec!["manifest", "uses-sdk"];
    if !lab {
        allowed.push("uses-permission");
    }
    allowed.extend([
        "application",
        "activity",
        "meta-data",
        "intent-filter",
        "action",
        "category",
    ]);
    ensure!(tags == allowed, "unexpected component or permission");
    const OFF: &str = "(type 0x12)0x0";
    for flag in [
        "allowBackup",
        "fullBackupContent",
        "usesCleartextTraffic",
        "extractNativeLibs",
    ] {
        ensure!(app.get(flag) == Some(&OFF), "expected {flag}=false");
    }
    for flag in ["debuggable", "testOnly"] {
        ensure!(app.get(flag).is_none_or(|v| *v == OFF), "unexpected {flag}");
    }
    let id = app
        .get("dataExtractionRules")
        .and_then(|v| v.strip_prefix('@'))
        .context("missing extraction rules")?;
    let package = if lab {
        "io.github.mcbsmartboy.mcbtodo.desktop.lab"
    } else {
        "io.github.mcbsmartboy.mcbtodo"
    };
    let spec = format!("spec resource {id} {package}:xml/data_extraction_rules: ");
    ensure!(
        resources.lines().any(|s| s.trim().starts_with(&spec)),
        "unexpected extraction resource"
    );
    let actual = rules
        .lines()
        .map(|s| s.split(" (").next().unwrap_or_default());
    ensure!(
        actual.eq(exclusions().lines()),
        "incomplete private data exclusions"
    );
    Ok(())
}

fn exclusions() -> String {
    let mut tree = String::from("E: data-extraction-rules\n");
    for route in ["cloud-backup", "device-transfer"] {
        tree.push_str(&format!("  E: {route}\n"));
        for domain in ["file", "sharedpref", "database", "root"] {
            tree.push_str(&format!(
                "    E: exclude\n      A: domain=\"{domain}\"\n      A: path=\".\"\n"
            ));
        }
    }
    tree
}

#[test]
fn rejects_modified_permissions_flags_or_incomplete_data_exclusions() {
    let m = "E: manifest\nE: uses-sdk\nE: uses-permission\nE: application\nA: android:allowBackup=(type 0x12)0x0\nA: android:fullBackupContent=(type 0x12)0x0\nA: android:extractNativeLibs=(type 0x12)0x0\nA: android:usesCleartextTraffic=(type 0x12)0x0\nA: android:dataExtractionRules=@0x123\nE: activity\nE: meta-data\nE: intent-filter\nE: action\nE: category";
    let res =
        "spec resource 0x123 io.github.mcbsmartboy.mcbtodo:xml/data_extraction_rules: flags=0";
    let tree = exclusions();
    verify(m, res, &tree, false).unwrap();
    assert!(verify(m, res, &tree, true).is_err());
    for changed in [
        m.replace(
            "E: activity",
            "A: android:debuggable=(type 0x12)0xffffffff\nE: activity",
        ),
        m.replace("E: activity", "E: service\nE: activity"),
        m.replace("0x123", "0x124"),
        m.replace("allowBackup", "other"),
        m.replace("0x0", "0xffffffff"),
    ] {
        assert!(verify(&changed, res, &tree, false).is_err());
    }
    assert!(verify(m, res, &tree.replace("sharedpref", "file"), false).is_err());
    assert!(verify(m, res, &tree.replace("device-transfer", "other"), false).is_err());
}
