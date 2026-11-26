//! 运行环境管理：电脑上装了哪些开发环境、敲命令实际运行的是哪个版本、各个项目用到什么，
//! 以及改默认版本、卸载、清理缓存和旧产物。扫描只读；写操作都由前端确认后才调用，改环境变量前自动备份。
//!
//! 结构体和前端 `src/api/types.ts` 的 Env* 类型一一对应（camelCase）。

pub mod api;
pub mod backup;
pub mod clean;
pub mod cleanup;
pub mod fixes;
pub mod inventory;
pub mod pathenv;
pub mod projects;
pub mod rules;
pub mod sizes;
pub mod testdirs;
pub mod uninstall;
mod win;

use std::cmp::Ordering;
use std::path::PathBuf;

use serde::Serialize;

// ---------------------------------------------------------------- 给前端的数据

#[derive(Serialize, Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord, Default)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Python,
    Node,
    Java,
    Go,
    Rust,
    Dotnet,
    Android,
    #[default]
    System,
}

/// 建议：safe 可以删，check 看情况，keep 别删
#[derive(Serialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Advice {
    Safe,
    Check,
    Keep,
}

#[derive(Serialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "camelCase")]
pub enum UninstallKind {
    Uninstaller,
    Pymanager,
    VsInstaller,
    Rustup,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct EnvUninstall {
    pub kind: UninstallKind,
    pub label: String,
    pub needs_admin: bool,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct EnvUsage {
    pub project_id: i64,
    pub via: String,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct EnvInstall {
    pub id: String,
    pub kind: Kind,
    pub name: String,
    pub version: Option<String>,
    pub path: String,
    pub source: String,
    pub bytes: Option<u64>,
    pub count: Option<u32>,
    pub default_for: Vec<String>,
    pub description: String,
    pub advice: Advice,
    pub advice_text: String,
    pub used_by: Vec<EnvUsage>,
    pub uninstall: Option<EnvUninstall>,
    pub set_default_fix: Option<String>,
}

#[derive(Serialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Scope {
    Machine,
    User,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct EnvCommand {
    pub command: String,
    pub resolved: Option<String>,
    pub version: Option<String>,
    pub install_id: Option<String>,
    pub scope: Option<Scope>,
    pub shadowed: Vec<String>,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct EnvFixOption {
    pub id: String,
    pub label: String,
    pub hint: String,
    pub recommended: bool,
}

/// 前端还支持 error，后端的诊断目前最重到 warn
#[derive(Serialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    Warn,
    Info,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct EnvIssue {
    pub id: String,
    pub level: Level,
    pub title: String,
    pub detail: String,
    pub fixes: Vec<EnvFixOption>,
    pub install_id: Option<String>,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct EnvVarChange {
    pub name: String,
    pub before: Option<String>,
    pub after: Option<String>,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct EnvEffect {
    pub command: String,
    pub before: String,
    pub after: String,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct EnvFixPreview {
    pub fix_id: String,
    pub title: String,
    pub path_before: Vec<String>,
    pub path_after: Vec<String>,
    pub vars: Vec<EnvVarChange>,
    pub effects: Vec<EnvEffect>,
    pub notes: Vec<String>,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct EnvPathEntry {
    pub scope: Scope,
    pub path: String,
    pub exists: bool,
    pub duplicate: bool,
    pub provides: Vec<String>,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct EnvCache {
    pub id: String,
    pub name: String,
    pub path: String,
    pub bytes: Option<u64>,
    pub method: String,
    pub description: String,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct EnvArtifact {
    pub id: String,
    pub project_id: i64,
    pub name: String,
    pub path: String,
    pub bytes: Option<u64>,
    pub restore: String,
}

#[derive(Serialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum StaleKind {
    Package,
    Build,
    Tool,
    Global,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct EnvStale {
    pub id: String,
    pub kind: StaleKind,
    pub project_id: Option<i64>,
    pub name: String,
    pub path: String,
    pub files: Vec<String>,
    pub bytes: Option<u64>,
    pub reason: String,
}

#[derive(Serialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct EnvProjectClean {
    pub stale: Vec<EnvStale>,
    pub artifacts: Vec<EnvArtifact>,
    pub test_dirs: Vec<EnvTestDir>,
}

/// 历史测试目录是用户数据候选，不属于可自动重建的旧产物。
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct EnvTestDir {
    pub id: String,
    pub project_id: i64,
    pub name: String,
    pub path: String,
    pub group: String,
    pub kind: String,
    pub modified_at: Option<String>,
    pub bytes: Option<u64>,
    pub status: String,
    pub reason: String,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct EnvSize {
    pub id: String,
    pub bytes: u64,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct EnvScan {
    pub scanned_at: String,
    pub installs: Vec<EnvInstall>,
    pub commands: Vec<EnvCommand>,
    pub issues: Vec<EnvIssue>,
    pub path: Vec<EnvPathEntry>,
    pub caches: Vec<EnvCache>,
    pub artifacts: Vec<EnvArtifact>,
    pub stale: Vec<EnvStale>,
    pub test_dirs: Vec<EnvTestDir>,
}

/// 项目详情里的一行：这个项目用到哪个组件、依据是什么
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct EnvProjectUse {
    pub install_id: String,
    pub name: String,
    pub via: String,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct EnvBackup {
    pub id: i64,
    pub at: String,
    pub reason: String,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct EnvCleanResult {
    pub id: String,
    pub ok: bool,
    pub freed: u64,
    pub error: Option<String>,
}

// ---------------------------------------------------------------- 内部数据

/// 卸载途径（只在后端保存，前端只拿到 installId）
#[derive(Clone, Debug, PartialEq)]
pub enum Route {
    /// 注册表卸载项里的命令；`key` 用来在卸载程序结束后判断卸载完没有
    Uninstaller { command: String, machine: bool, wow32: bool, key: String },
    /// `pymanager uninstall -y <tag>`
    Pymanager { tag: String },
    /// 打开 Visual Studio Installer
    VsInstaller,
    /// `rustup self uninstall`
    Rustup,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PyInfo {
    /// 安装管理器里的标签，例如 3.14-64；旧式安装为 3.11
    pub tag: Option<String>,
    /// 由安装管理器管理（能用 pymanager uninstall 卸载）
    pub managed: bool,
    /// 安装管理器自己配置的默认版本（不看 PYTHON_MANAGER_DEFAULT）
    pub pm_default: bool,
    /// 在 PEP 514 注册表里登记过（旧版 py 启动器只认这些）
    pub pep514: bool,
    /// 旧版 py 启动器（C:\Windows\py.exe）
    pub launcher: bool,
    /// Python 安装管理器本身
    pub manager: bool,
}

/// 扫描出来的一个已安装组件。`owns` 里的目录下的程序都算它的。
#[derive(Clone, Debug, Default)]
pub struct Inst {
    pub id: String,
    /// 规则表里的条目名，决定说明和建议
    pub rule: &'static str,
    pub kind: Kind,
    pub name: String,
    pub version: Option<String>,
    pub path: PathBuf,
    pub source: String,
    /// 扫描时就知道的大小（注册表的估计值、单个文件）；为空时后台算 `sizes` 里的目录加起来
    pub bytes: Option<u64>,
    pub sizes: Vec<PathBuf>,
    /// 算大小时跳过的子目录（单独列出的组件，例如 Android Studio 里的 jbr）
    pub size_skip: Vec<PathBuf>,
    pub count: Option<u32>,
    pub owns: Vec<PathBuf>,
    /// 放进 PATH 的目录（设为默认、加进 PATH 时用）
    pub bins: Vec<PathBuf>,
    /// 随别的软件附带的（例如 hermes 自带的 Node），不提供“设为默认”
    pub host: Option<String>,
    pub uninstall: Option<Route>,
    pub py: Option<PyInfo>,
}

impl Inst {
    pub fn is_py_runtime(&self) -> bool {
        self.kind == Kind::Python && self.py.as_ref().is_some_and(|p| !p.launcher && !p.manager)
    }

    /// 版本号的前两段，例如 3.11.9 → 3.11
    pub fn minor(&self) -> Option<String> {
        let v = self.version.as_deref()?;
        let parts: Vec<&str> = v.split('.').take(2).collect();
        (parts.len() == 2).then(|| parts.join("."))
    }
}

// ---------------------------------------------------------------- 版本号

/// 文字里第一个至少两段的版本号，例如 "v24.18.0" → 24.18.0，"go1.25.3" → 1.25.3。
pub fn find_version(text: &str) -> Option<String> {
    let b = text.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i].is_ascii_digit() && (i == 0 || !(b[i - 1].is_ascii_digit() || b[i - 1] == b'.')) {
            let start = i;
            let mut dots = 0;
            let mut end = i;
            while end < b.len() && (b[end].is_ascii_digit() || (b[end] == b'.' && end + 1 < b.len() && b[end + 1].is_ascii_digit())) {
                if b[end] == b'.' {
                    dots += 1;
                }
                end += 1;
            }
            if dots >= 1 {
                return Some(text[start..end].to_string());
            }
            i = end;
        } else {
            i += 1;
        }
    }
    None
}

/// 版本号的数字部分，例如 "v1.2.3-beta" → [1, 2, 3]
pub fn version_key(v: &str) -> Vec<u64> {
    let v = v.trim_start_matches(['v', 'V']);
    let mut out = Vec::new();
    for part in v.split('.') {
        let digits: String = part.chars().take_while(|c| c.is_ascii_digit()).collect();
        if digits.is_empty() {
            break;
        }
        out.push(digits.parse().unwrap_or(u64::MAX));
        if digits.len() != part.len() {
            break;
        }
    }
    out
}

/// 按数字比较版本号；数字相同时，带预发布后缀（-beta 等）的排在正式版前面。
pub fn cmp_version(a: &str, b: &str) -> Ordering {
    let (ka, kb) = (version_key(a), version_key(b));
    let n = ka.len().max(kb.len());
    for i in 0..n {
        let (x, y) = (ka.get(i).copied().unwrap_or(0), kb.get(i).copied().unwrap_or(0));
        if x != y {
            return x.cmp(&y);
        }
    }
    let pre = |s: &str| s.contains('-');
    pre(b).cmp(&pre(a))
}

/// `tag` 指的是不是这个版本：3.11 匹配 3.11.9，3.14-64 匹配 3.14.6，3 匹配 3.x
pub fn version_matches(tag: &str, version: &str) -> bool {
    let t = tag.trim().trim_end_matches("-64").trim_end_matches("-32");
    if t.is_empty() {
        return false;
    }
    version == t || version.starts_with(&format!("{t}."))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_versions_in_tool_output() {
        assert_eq!(find_version("v24.18.0").as_deref(), Some("24.18.0"));
        assert_eq!(find_version("cargo 1.99.1 (5f94df478 2026-08-27)").as_deref(), Some("1.99.1"));
        assert_eq!(find_version("go version go1.25.3 windows/amd64").as_deref(), Some("1.25.3"));
        assert_eq!(find_version("openjdk version \"21.0.10\" 2026-01-20").as_deref(), Some("21.0.10"));
        assert_eq!(find_version("Python installation manager 26.4").as_deref(), Some("26.4"));
        assert_eq!(find_version("win32-x64 build 7"), None);
        assert_eq!(find_version("1."), None);
    }

    #[test]
    fn compares_versions_numerically() {
        assert_eq!(cmp_version("1.0.10", "1.0.9"), Ordering::Greater);
        assert_eq!(cmp_version("v45.0.0", "44.10.2"), Ordering::Greater);
        assert_eq!(cmp_version("3.11", "3.11.0"), Ordering::Equal);
        assert_eq!(cmp_version("2.0.0-beta.1", "2.0.0"), Ordering::Less);
        assert_eq!(version_key("v1.2.3-rc1"), vec![1, 2, 3]);
    }

    #[test]
    fn tags_match_versions() {
        assert!(version_matches("3.11", "3.11.9"));
        assert!(version_matches("3.14-64", "3.14.6"));
        assert!(version_matches("3", "3.14.6"));
        assert!(!version_matches("3.1", "3.11.9"));
        assert!(!version_matches("", "3.11.9"));
    }
}
