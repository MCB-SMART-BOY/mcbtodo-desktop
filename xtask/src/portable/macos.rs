//! The new Desktop distribution has a deployment policy of its own. In
//! particular, a pinned, already published CLI may have a lower minimum.
use anyhow::{Result, ensure};
use std::{
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::Path,
};

pub(crate) const MINIMUM: &str = "27.0";
pub(crate) const PLIST: &str = "mcbtodo-desktop.app/Contents/Info.plist";

pub(crate) fn plist(version: &str) -> String {
    let name = "mcbtodo-desktop";
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleExecutable</key><string>{name}</string>
  <key>CFBundleIconFile</key><string>{name}.icns</string>
  <key>CFBundleIdentifier</key><string>io.github.mcb-smart-boy.mcbtodo-desktop</string>
  <key>CFBundleName</key><string>mcbtodo Desktop</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>{version}</string>
  <key>CFBundleVersion</key><string>{version}</string>
  <key>LSMinimumSystemVersion</key><string>{MINIMUM}</string>
  <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
"#
    )
}

// Called after check_machine has verified the thin ARM64 Mach-O header. Check
// the load command on the Linux publisher too, not just the builder's env.
pub(crate) fn check_deployment(exe: &Path) -> Result<()> {
    const LC_BUILD_VERSION: u32 = 0x32;
    const PLATFORM_MACOS: u32 = 1;
    let mut file = std::io::BufReader::new(File::open(exe)?);
    fn word(input: &mut impl Read) -> Result<u32> {
        let mut buf = [0; 4];
        input.read_exact(&mut buf)?;
        Ok(u32::from_le_bytes(buf))
    }

    file.seek(SeekFrom::Start(16))?;
    let count = word(&mut file)?;
    let mut remaining = word(&mut file)?;
    let mut offset = 32;
    let mut found = false;
    for _ in 0..count {
        file.seek(SeekFrom::Start(offset))?;
        let kind = word(&mut file)?;
        let size = word(&mut file)?;
        ensure!(
            size >= 8 && size % 8 == 0 && size <= remaining,
            "invalid Mach-O load command"
        );
        remaining -= size;
        offset += u64::from(size);
        ensure!(kind != 0x24, "unexpected legacy LC_VERSION_MIN_MACOSX");
        if kind != LC_BUILD_VERSION {
            continue;
        }
        ensure!(
            !found && size >= 24 && word(&mut file)? == PLATFORM_MACOS,
            "expected one macOS LC_BUILD_VERSION"
        );
        let min = word(&mut file)?;
        let sdk = word(&mut file)?;
        ensure!(
            (size - 24) / 8 == word(&mut file)?,
            "invalid build tool count"
        );
        eprintln!(
            "ARM64 Mach-O macOS minos {}.{}.{} SDK {}.{}.{}",
            min >> 16,
            (min >> 8) & 255,
            min & 255,
            sdk >> 16,
            (sdk >> 8) & 255,
            sdk & 255
        );
        ensure!(
            min == 27 << 16 && sdk >> 16 == 27,
            "build Desktop with MACOSX_DEPLOYMENT_TARGET={MINIMUM} and macOS 27 SDK"
        );
        found = true;
    }
    ensure!(
        found && remaining == 0,
        "missing or invalid macOS build version"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deployment_applies_only_to_new_desktop_packages() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let file = tmp.path().join("desktop");
        let version = 27 << 16;
        let mut words = [
            0xfeedfacf_u32,
            0x0100000c,
            0,
            2,
            2,
            32,
            0,
            0,
            0x1b,
            8,
            0x32,
            24,
            1,
            version,
            version,
            0,
        ];
        let write = |words: &[u32]| -> Result<()> {
            std::fs::write(
                &file,
                words
                    .iter()
                    .flat_map(|x| x.to_le_bytes())
                    .collect::<Vec<_>>(),
            )?;
            super::super::check_machine(&file, "macos", "aarch64")
        };
        write(&words)?;
        check_deployment(&file)?;
        assert!(plist("1.0.0").contains("<key>LSMinimumSystemVersion</key><string>27.0</string>"));
        for (index, value) in [
            (8, 0x24),
            (9, 0),
            (10, 0),
            (11, 32),
            (12, 2),
            (13, 11 << 16),
            (13, version + 1),
            (14, 26 << 16),
            (15, u32::MAX),
        ] {
            let prior = std::mem::replace(&mut words[index], value);
            write(&words)?;
            assert!(check_deployment(&file).is_err(), "word {index} = {value}");
            words[index] = prior;
        }
        Ok(())
    }
}
