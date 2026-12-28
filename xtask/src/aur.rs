//! Render Arch recipes from the verified Desktop release, never from a core checkout.
use std::{fs, path::Path, process::Command};

use anyhow::{Result, ensure};

use crate::{
    BuildInfo, install, new_output, output, release, root, run, sdk, sha256,
    system::{BIN, ENTRY, NAME, REQUIRES, check_tree},
};

mod upgrade;
pub use upgrade::{install_pair, upgrade};

const PREBUILT: &str = "mcbtodo-desktop-bin";
const ARCHES: [&str; 2] = ["x86_64", "aarch64"];

fn recipe(template: &str, info: &BuildInfo) -> Result<String> {
    // Versions are interpolated into native PKGBUILDs, including single-quoted JSON.
    info.validate()?;
    Ok(template
        .replace("@VERSION@", &info.version)
        .replace("@CORE_DEPENDENCY@", &info.core_dependency())
        .replace("@CONTRACT@", &serde_json::to_string(info)?)
        .replace(
            "@REQUIREMENTS@",
            &serde_json::to_string_pretty(&info.requirements())?,
        ))
}

fn validate_srcinfo(
    srcinfo: &str,
    package: &str,
    info: &BuildInfo,
    pins: &[(&str, &str, String)],
) -> Result<()> {
    let core = format!("depends = {}", info.core_dependency());
    let package_name = format!("pkgname = {package}");
    let version = format!("pkgver = {}", info.version);
    let lines = srcinfo.lines().map(str::trim);
    for expected in [&package_name, &version, &core] {
        ensure!(
            lines.clone().any(|line| line == expected),
            "{package}: missing {expected}"
        );
    }
    for (_, field, hash) in pins {
        let expected = format!("{field} = {hash}");
        ensure!(
            lines
                .clone()
                .filter(|line| line.split_once(" = ").is_some_and(|(key, _)| key == *field))
                .eq([expected.as_str()]),
            "{package}: missing or incorrect {field}"
        );
    }
    ensure!(
        lines
            .filter(|line| line.starts_with("depends = mcbtodo"))
            .count()
            == 1,
        "{package}: ambiguous core requirement"
    );
    Ok(())
}

pub fn render(dist: &Path, out: &Path) -> Result<()> {
    ensure!(dist.is_dir(), "expected a release directory");
    ensure!(
        !out.try_exists()? && !out.is_symlink(),
        "output already exists: {}",
        out.display()
    );
    let root = root();
    let verified = release::verify_archives(&root, dist)?;
    let info = verified.info;
    let pins = [
        ("@SOURCE_SHA256@", "sha256sums", verified.source),
        (
            "@X86_64_SHA256@",
            "sha256sums_x86_64",
            verified.binaries["x86_64"].clone(),
        ),
        (
            "@AARCH64_SHA256@",
            "sha256sums_aarch64",
            verified.binaries["aarch64"].clone(),
        ),
    ];
    new_output(out, |recipes| {
        for (package, kind, pins) in [(NAME, "aur", &pins[..1]), (PREBUILT, "aur-bin", &pins[1..])]
        {
            let dir = recipes.join(package);
            fs::create_dir(&dir)?;
            let template = fs::read_to_string(root.join(format!("distro/{kind}/PKGBUILD.in")))?;
            let mut contents = recipe(&template, &info)?;
            for (token, _, hash) in pins {
                contents = contents.replace(token, hash);
            }
            ensure!(
                !contents.contains("SKIP")
                    && !contents.split('@').skip(1).any(|s| !s.is_empty()
                        && s.bytes()
                            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == b'_')),
                "unresolved release pin in {package}"
            );
            fs::write(dir.join("PKGBUILD"), contents)?;
            run(Command::new("bash")
                .current_dir(&dir)
                .args(["-n", "PKGBUILD"]))?;
            let srcinfo = output(
                Command::new("makepkg")
                    .current_dir(&dir)
                    .env("LC_ALL", "C")
                    .arg("--printsrcinfo"),
            )?;
            validate_srcinfo(&srcinfo, package, &info, pins)?;
            fs::write(dir.join(".SRCINFO"), format!("{srcinfo}\n"))?;
        }
        Ok(())
    })
}

// makepkg is not available on the Ubuntu CI runners. Let Bash evaluate only the
// native recipe variables/functions, and keep all assertions in the Rust task.
fn bash(path: &Path, expression: &str) -> Command {
    let mut cmd = Command::new("bash");
    cmd.env_remove("BASH_ENV")
        .env("LC_ALL", "C")
        .args([
            "--noprofile",
            "--norc",
            "-euo",
            "pipefail",
            "-c",
            expression,
            "PKGBUILD",
        ])
        .arg(path);
    cmd
}

fn metadata(path: &Path, package: &str, info: &BuildInfo) -> Result<String> {
    let field = |name: &str| {
        output(
            bash(
                path,
                r#"source "$1"; declare -n items="$2"; printf '%s\n' "${items[@]}""#,
            )
            .arg(name),
        )
    };
    let version = &info.version;
    ensure!(
        field("pkgname")? == package && field("pkgver")? == *version,
        "wrong package identity"
    );
    ensure!(field("arch")? == ARCHES.join("\n"), "wrong architectures");
    let deps = field("depends")?;
    let core = info.core_dependency();
    ensure!(
        deps.lines()
            .filter(|dep| dep.starts_with("mcbtodo"))
            .eq([core.as_str()]),
        "expected only {core}"
    );
    for font in ["noto-fonts", "noto-fonts-cjk"] {
        ensure!(deps.lines().any(|dep| dep == font), "missing {font}");
    }
    let release = format!("https://github.com/MCB-SMART-BOY/{NAME}/releases/download/v{version}");
    if package == NAME {
        let file = format!("{NAME}-{version}-source.tar.gz");
        ensure!(
            field("source")? == format!("{file}::{release}/{file}"),
            "wrong source archive"
        );
    } else {
        ensure!(
            field("provides")? == format!("{NAME}={version}") && field("conflicts")? == NAME,
            "incorrect binary provider or conflict"
        );
        for arch in ARCHES {
            let file = format!("{NAME}-{version}-linux-{arch}.tar.gz");
            ensure!(
                field(&format!("source_{arch}"))?
                    == format!("{file}::{release}/{NAME}-linux-{arch}.tar.gz"),
                "incorrect {arch} download or cache name"
            );
        }
    }
    Ok(deps)
}

fn invoke(recipe: &Path, function: &str, src: &Path, pkg: &Path) -> Command {
    let mut cmd = bash(recipe, r#"source "$1"; "$2""#);
    cmd.arg(function)
        .env("srcdir", src)
        .env("pkgdir", pkg)
        .current_dir(src);
    cmd
}

pub fn test(binary: &Path) -> Result<()> {
    let root = root();
    let binary = binary.canonicalize()?;
    let info = sdk::check(&root, &binary)?;
    let work = tempfile::tempdir()?;
    let src = work.path().join("src");
    let tree = src.join(format!("{NAME}-{}", info.version));
    let stage = work.path().join("stage");
    let repack = work.path().join("repack");
    install(&binary, &tree.join("target/release").join(NAME), 0o755)?;
    for file in [
        "distro/mcbtodo.desktop",
        "distro/mcbtodo.svg",
        "LICENSE",
        "THIRD-PARTY-NOTICES.md",
        "distro/README-linux.md",
    ] {
        install(&root.join(file), &tree.join(file), 0o644)?;
    }

    // Only render() pins checksums. Test the real check/package functions before tagging.
    let mut dependencies = None;
    for (kind, name, input, dest) in [
        ("aur", NAME, &src, &stage),
        ("aur-bin", PREBUILT, &stage, &repack),
    ] {
        let path = work.path().join(kind);
        let template = fs::read_to_string(root.join(format!("distro/{kind}/PKGBUILD.in")))?;
        fs::write(&path, recipe(&template, &info)?)?;
        let deps = metadata(&path, name, &info)?;
        if let Some(source) = &dependencies {
            ensure!(&deps == source, "Arch dependency lists differ");
        }
        dependencies = Some(deps);
        for function in ["check", "package"] {
            run(&mut invoke(&path, function, input, dest))?;
        }
    }
    // Compare the recipes with the actual release payload, not just each other.
    let expected = work.path().join("release");
    crate::package::stage(&root, &binary, &expected, &info)?;
    check_tree(&stage, false, Some(&expected))?;
    check_tree(&repack, false, Some(&expected))?;
    run(Command::new("desktop-file-validate").arg(repack.join(ENTRY)))?;
    ensure!(
        sha256(&binary)? == sha256(&repack.join(BIN))?,
        "changed AUR binary"
    );
    fs::write(repack.join(REQUIRES), "{}\n")?;
    let result = invoke(&work.path().join("aur-bin"), "check", &repack, &stage).output()?;
    ensure!(
        result.status.code() == Some(1),
        "binary recipe failed to reject stale requirements"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requires_ipc_provider_and_per_architecture_hashes() {
        let info = BuildInfo {
            version: "0.10.1".into(),
            sdk: "0.10.1".into(),
            workspace_ipc: 5,
            workspace_contract: "fixture".into(),
        };
        let hashes = [
            ("@X86_64_SHA256@", "sha256sums_x86_64", "x86".into()),
            ("@AARCH64_SHA256@", "sha256sums_aarch64", "arm".into()),
        ];
        let valid = "pkgname = mcbtodo-desktop-bin\npkgver = 0.10.1\n\tdepends = mcbtodo-workspace-ipc-5-fixture\n\tsha256sums_x86_64 = x86\n\tsha256sums_aarch64 = arm";
        let check = |data: &str| validate_srcinfo(data, PREBUILT, &info, &hashes);
        check(valid).unwrap();
        assert!(check(&valid.replace("-fixture", "")).is_err());
        assert!(check(&valid.replace("-fixture", "-other")).is_err());
        assert!(check(&valid.replace("mcbtodo-workspace-ipc-5-fixture", "mcbtodo=0.9.1")).is_err());
        assert!(check(&valid.replace("ipc-5", "ipc-4")).is_err());
        assert!(check(&valid.replace("= arm", "= x86")).is_err());
        assert!(check(&format!("{valid}\ndepends = mcbtodo")).is_err());
    }
}
