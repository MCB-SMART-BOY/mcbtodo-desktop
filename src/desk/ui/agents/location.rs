//! A local preference suggests an executable at the next project review.
//! It never authorizes a launch. The SDK owns binding, validation and use.
use super::{Desk, Id};
use mcbtodo_client::{desk::AgentProject, model::WorkspacePaths, preferences::Preference};
use rustix::fs::{Access, AtFlags, CWD, accessat};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    env,
    fs::Metadata,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};

const KEY: Preference = Preference::Device("desktop-project-programs");
pub(super) const CHANGED: &str =
    "手选程序已移除、替换或权限已变。请在「设置 → Agent 程序」重新核对，未改用其他程序。";
const UNREADABLE: &str = "无法读取本机程序偏好，请检查文件权限和格式后重新检测。";
const UNSUPPORTED: &str = "当前客户端只支持自动查找。使用手选入口需要支持程序选择的客户端。";

type Check<T> = Result<T, &'static str>;

// 0.13.0 compatibility. The paired SDK supplies the inherent methods.
// A previous explicit choice must never silently become a PATH launch.
#[allow(dead_code)]
trait AutoOnly {
    fn supports_project_program_selection(&self) -> bool {
        false
    }
    fn review_agent_project_at(
        &self,
        _agent: &str,
        _project: &Path,
        _program: &Path,
    ) -> anyhow::Result<AgentProject> {
        anyhow::bail!(UNSUPPORTED)
    }
}
impl AutoOnly for Desk {}
pub(super) fn supported(desk: &Desk) -> bool {
    desk.supports_project_program_selection()
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Identity {
    device: u64,
    inode: u64,
    changed: i64,
    nanos: i64,
}
impl From<Metadata> for Identity {
    fn from(m: Metadata) -> Self {
        Self {
            device: m.dev(),
            inode: m.ino(),
            changed: m.ctime(),
            nanos: m.ctime_nsec(),
        }
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Candidate {
    pub entry: PathBuf,
    pub target: PathBuf,
    link: Identity,
    file: Identity,
}

pub(super) fn visible(path: &Path) -> bool {
    path.is_absolute()
        && path.to_str().is_some_and(|s| {
            !s.chars().any(|c| {
                c.is_control() || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')
            })
        })
}
impl Candidate {
    fn read(entry: &Path) -> Check<Self> {
        if !visible(entry) {
            return Err("请输入可完整显示的绝对路径。");
        }
        let link = entry
            .symlink_metadata()
            .map_err(|_| "找不到入口或无法访问，请检查路径。")?;
        let target = entry
            .canonicalize()
            .map_err(|_| "无法访问程序，链接可能已失效。")?;
        let m = target.metadata().map_err(|_| "请检查程序文件权限。")?;
        if !visible(&target)
            || !m.is_file()
            || m.mode() & 0o111 == 0
            || accessat(CWD, &target, Access::EXEC_OK, AtFlags::EACCESS).is_err()
        {
            return Err("请选择当前用户有权执行的程序文件。");
        }
        Ok(Self {
            entry: entry.to_owned(),
            target,
            link: link.into(),
            file: m.into(),
        })
    }
    pub(super) fn matches(&self) -> bool {
        Self::read(&self.entry).is_ok_and(|c| &c == self)
    }
    pub(super) fn alias_of(&self, prior: &[Self]) -> Option<usize> {
        prior.iter().position(|p| p.file == self.file)
    }
}

#[derive(Default)]
pub(super) struct Matches {
    pub candidates: Vec<Candidate>,
    pub first_blocked: bool,
}
impl Matches {
    pub fn automatic(&self) -> Option<&Candidate> {
        self.candidates.first().filter(|_| !self.first_blocked)
    }
}

// Match the SDK's first PATH entry even if its executable bit is insufficient
// for this identity. Don't advertise the next entry as the automatic choice.
fn search(name: &str, path: &std::ffi::OsStr) -> Check<Matches> {
    if name.is_empty()
        || name.contains('/')
        || matches!(name, "." | "..")
        || name.chars().any(char::is_control)
    {
        return Err("输入单个命令名或绝对路径，参数不写在这里。");
    }
    let mut found = Matches::default();
    for dir in env::split_paths(path).filter(|d| d.is_absolute()) {
        let entry = dir.join(name);
        if found.candidates.iter().any(|c| c.entry == entry) {
            continue;
        }
        if let Ok(c) = Candidate::read(&entry) {
            found.candidates.push(c);
        } else if found.candidates.is_empty()
            && entry
                .metadata()
                .is_ok_and(|m| m.is_file() && m.mode() & 0o111 != 0)
        {
            found.first_blocked = true;
        }
    }
    Ok(found)
}

pub(super) fn find(value: &str) -> Check<Matches> {
    let path = Path::new(value);
    if path.is_absolute() {
        return Ok(Matches {
            candidates: vec![Candidate::read(path)?],
            first_blocked: false,
        });
    }
    search(value, &env::var_os("PATH").unwrap_or_default())
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Owner(Id, Id);
impl Owner {
    pub(super) fn current(desk: &Desk) -> Option<Self> {
        desk.can_select_project_agent()
            .then(|| Self(desk.view.cursor.root, desk.user_id()))
    }
    fn key(self, agent: &str) -> String {
        format!("{}/{}/{agent}", self.0, self.1)
    }
}

#[derive(Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Choices {
    entries: BTreeMap<String, Candidate>,
}

pub(super) struct Saved {
    pub owner: Owner,
    observed: Option<String>,
    values: Choices,
}
impl Saved {
    fn read(paths: &WorkspacePaths, owner: Owner) -> Check<Self> {
        let observed = KEY.read(paths).map_err(|_| UNREADABLE)?;
        let values: Choices = observed
            .as_deref()
            .map(serde_json::from_str)
            .transpose()
            .map_err(|_| UNREADABLE)?
            .unwrap_or_default();
        if values
            .entries
            .values()
            .any(|c| !visible(&c.entry) || !visible(&c.target))
        {
            return Err(UNREADABLE);
        }
        Ok(Self {
            owner,
            observed,
            values,
        })
    }
    pub(super) fn load(owner: Owner) -> Check<Self> {
        Self::read(&WorkspacePaths::discover().map_err(|_| UNREADABLE)?, owner)
    }
    pub(super) fn get(&self, name: &str) -> Option<&Candidate> {
        self.values.entries.get(&self.owner.key(name))
    }
    fn write(&self, paths: &WorkspacePaths, agent: &str, value: Option<&Candidate>) -> Check<()> {
        let mut entries = self.values.entries.clone();
        let key = self.owner.key(agent);
        match value {
            Some(c) if c.matches() => {
                entries.insert(key, c.clone());
            }
            Some(_) => return Err(CHANGED),
            None => {
                entries.remove(&key);
            }
        }
        let text = serde_json::to_string(&Choices { entries }).map_err(|_| "程序偏好无法保存。")?;
        KEY.save(paths, self.observed.as_deref(), &text)
            .map_err(|_| "保存失败，偏好可能已由其他窗口更改。请重新检测并核对。")
    }
    pub(super) fn save(&self, desk: &Desk, agent: &str, value: Option<&Candidate>) -> Check<()> {
        if Owner::current(desk) != Some(self.owner) || !supported(desk) {
            return Err(UNSUPPORTED);
        }
        self.write(
            &WorkspacePaths::discover().map_err(|_| UNREADABLE)?,
            agent,
            value,
        )
    }
}

pub(super) fn review(desk: &Desk, agent: &str, folder: &Path) -> Check<AgentProject> {
    let owner = Owner::current(desk).ok_or("当前身份不能选择本机项目。")?;
    let saved = Saved::load(owner)?;
    if let Some(c) = saved.get(agent) {
        if !supported(desk) {
            return Err(UNSUPPORTED);
        }
        if !c.matches() {
            return Err(CHANGED);
        }
        let project = desk
            .review_agent_project_at(agent, folder, &c.entry)
            .map_err(|_| "请核对项目目录、程序入口与本机权限。")?;
        if project.program() != c.target || !c.matches() {
            return Err(CHANGED);
        }
        Ok(project)
    } else {
        desk.review_agent_project(agent, folder)
            .map_err(|_| "请检查目录权限和桌面应用的 PATH，或在「设置 → Agent 程序」核对入口。")
    }
}
