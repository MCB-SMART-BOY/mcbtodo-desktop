//! Shared user guidance for release notes, portable downloads and the Desktop MSI.

pub const MIGRATION: &str = r#"## 升级或恢复 SQLite 工作区

**核心 0.11.0 的 SQLite 工作区无需转换。** 先核对未决回执并备份，退出原客户端，停止旧服务，再一起更新桌面和核心。重新打开原目录并复核未完成的计划。

Linux、macOS 和 Windows 均支持本机库主从启动向导升级旧库或恢复受支持的备份。只有向导提示旧格式或需要恢复副本时，才执行以下步骤。安装程序不会转换数据。Windows 的工作区、冷备份和恢复副本都须放在本机 NTFS 卷。

1. 先核对未决请求和回执，退出客户端，停止服务和同步。保留旧程序、完整原库和设备配置。冷备份未加密，请妥善保存。
2. 启动桌面时用 `--choose` 选择原库或备份。核对空闲的新位置，选「备份并转换」或「验证并恢复」。核对根标识、世代、管理员和历史序号后，再选「切换并打开」。
3. 保持原库离线。检查任务和历史回执，复核根管理授权和名册，补做备份后的撤权，再按需重新授权和签发票据。

**需要回退时**，只有新库尚无后续写入，才可停用新版程序和服务，用旧程序重新打开完整原库。若新库已有写入，请先停写，保全新旧两份完整工作区和回执，逐项核对新增事件和外部效果。重新授权和签发票据也算写入。不能直接用旧备份覆盖新库，也不要同时写入两份副本。"#;

pub const PLATFORMS: &str = r#"三个平台都支持收件整理、工作指派、执行记录和复核。仅 Linux 桌面支持本机多进程共享服务、同窗切换账号、原生与后台 Agent、独立终端、独立 Markdown 工作台和 Vault 资料来源。

macOS 和 Windows 使用私有核心进程。同一进程可开多个窗口，其他进程需等它释放工作区写锁。macOS 应用采用临时签名，未经 Apple 公证。Windows 程序和安装包未附发布者签名。"#;

#[cfg(any(test, target_os = "macos", windows))]
pub fn portable(
    info: &crate::BuildInfo,
    core_version: &str,
    os: &str,
    arch: &str,
) -> anyhow::Result<String> {
    crate::check_target(os, arch)?;
    let (instructions, launch) = match os {
        "windows" => (
            "使用 ZIP 时，将解压出的 `mcbtodo.exe` 放在 `mcbtodo-desktop.exe` 旁，双击桌面程序启动。使用 Desktop MSI 时，默认选项 **Private core** 已含核心，可从开始菜单打开。请勿手动覆盖 MSI 安装的私有核心。",
            r".\mcbtodo-desktop.exe",
        ),
        "macos" => (
            "需要 macOS 27.0 或更高版本和 Apple Silicon。将解压出的 `mcbtodo` 放在 `mcbtodo-desktop.app` 旁，双击应用启动。",
            "./mcbtodo-desktop.app/Contents/MacOS/mcbtodo-desktop",
        ),
        _ => anyhow::bail!("unsupported portable platform {os}"),
    };
    let archive = crate::core_archive(os, arch);
    let url = format!(
        "https://github.com/MCB-SMART-BOY/mcbtodo/releases/download/v{core_version}/{archive}"
    );
    Ok(format!(
        r#"# mcbtodo Desktop {version} · {os} {arch}

{instructions}

使用便携包时，请下载[配套核心 {core_version}]({url}) 并核对 [SHA-256]({url}.sha256)。使用其他位置的独立核心时，将 `MCB_RUNTIME_DIR` 设为核心所在目录。分别运行两个程序的 `--build-info`，确认 `workspace_ipc` 均为 {ipc}，`workspace_contract` 均为 `{contract}`。

首次启动可新建工作区或打开已有的 SQLite 工作区。也可在程序目录里打开终端，替换示例路径后执行以下命令。

```text
{launch} --vault "path/to/vault" --date 2026-11-20 --timezone Asia/Shanghai
{launch} --choose
```

{MIGRATION}

## 平台支持

{PLATFORMS}
"#,
        version = info.version,
        ipc = info.workspace_ipc,
        contract = info.workspace_contract,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn portable_guides_use_the_tested_core_and_same_recovery_rules() -> anyhow::Result<()> {
        let info = crate::BuildInfo {
            version: "0.12.0".into(),
            sdk: "0.12.0".into(),
            workspace_ipc: 12,
            workspace_contract: "segments-v2.plan-set-v1.vault-v1".into(),
        };
        assert!(portable(&info, "0.11.0", "macos", "x86_64").is_err());
        for (os, arch) in crate::TARGETS {
            if os == "linux" {
                continue;
            }
            let ext = crate::extension(os);
            let guide = portable(&info, "0.11.0", os, arch)?;
            let url = format!(
                "https://github.com/MCB-SMART-BOY/mcbtodo/releases/download/v0.11.0/mcbtodo-cli-{os}-{arch}.{ext}"
            );
            assert!(guide.contains(&format!("]({url})")));
            assert!(guide.contains(&format!("]({url}.sha256)")));
            assert_eq!(guide.contains("Private core"), os == "windows");
            assert!(guide.contains(MIGRATION) && guide.contains(PLATFORMS));
            assert!(guide.contains(&info.workspace_contract));
            assert!(guide.contains("不能直接用旧备份覆盖新库"));
            assert!(guide.contains("新增事件和外部效果"));
            assert_eq!(guide.contains("macOS 27.0"), os == "macos");
        }
        Ok(())
    }
}
