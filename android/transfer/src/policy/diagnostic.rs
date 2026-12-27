//! The only data allowed across the startup dialog / clipboard boundary.
//! A code describes a stage, never an installation, user or error payload.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Diagnostic {
    Binding,
    Environment,
    Session,
    Input,
    Accessibility,
    Workspace,
    Workbench,
    Surface,
    Platform,
}

impl Diagnostic {
    // The renderer reserves this prefix. Do not forward even a substring,
    // exception type, hash or length of the original message.
    pub fn platform(message: &str) -> Self {
        if message.starts_with("surface:") {
            Self::Surface
        } else {
            Self::Platform
        }
    }

    pub fn details(self) -> &'static str {
        match self {
            Self::Binding => "M01 · 无法连接安卓回调。\n请保留数据，更新应用后重试。",
            Self::Environment => "M02 · 无法准备应用启动环境。\n请保留数据，检查可用空间后重试。",
            Self::Session => "M03 · 无法建立本机会话。\n请保留数据，彻底关闭应用后重试。",
            Self::Input => "M04 · 无法启用文字输入。\n请保留数据，更新应用后重试。",
            Self::Accessibility => "M05 · 无法连接无障碍接口。\n请保留数据，更新应用后重试。",
            Self::Workspace => {
                "M06 · 无法打开本地工作区。\n请保留原应用及全部数据，检查可用空间后重试。"
            }
            Self::Workbench => "M07 · 无法打开工作台窗口。\n请保留数据，彻底关闭应用后重试。",
            Self::Surface => "M08 · 无法创建或恢复绘图界面。\n请保留数据，彻底关闭应用后重试。",
            Self::Platform => "M09 · 无法调用安卓系统接口。\n请保留数据，彻底关闭应用后重试。",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Diagnostic::*;

    #[test]
    fn anonymous_codes_are_unique_and_stable() {
        let cases = [
            Binding,
            Environment,
            Session,
            Input,
            Accessibility,
            Workspace,
            Workbench,
            Surface,
            Platform,
        ];
        for (i, kind) in cases.into_iter().enumerate() {
            let text = kind.details();
            assert!(text.starts_with(&format!("M{:02} · ", i + 1)));
            assert_eq!(text.lines().count(), 2);
            assert!(text.contains("无法"));
            assert!(text.contains("请保留"));
            assert!(text.ends_with("重试。"));
            assert!(!text.contains(['/', '\\', '@', ':', '\0']));
        }
    }

    #[test]
    fn platform_input_never_enters_either_visible_or_copied_text() {
        let payload =
            "java.lang.Exception /data/test/secret.json token=SECRET\ncontent://private/42\0请求🙂";
        for prefix in ["", "surface:", "surface", "M06 · ", "log: surface:"] {
            let value = super::Diagnostic::platform(&format!("{prefix}{payload}"));
            assert_eq!(
                value,
                if prefix == "surface:" {
                    Surface
                } else {
                    Platform
                }
            );
            assert_eq!(
                value.details(),
                super::Diagnostic::platform(prefix).details()
            );
            for fragment in ["Exception", "secret", "SECRET", "private", "请求", "🙂"] {
                assert!(!value.details().contains(fragment));
            }
        }
    }
}
