//! 清理清单：下载缓存、项目里能整个删掉的文件夹、四类旧产物（规则见 docs/env-manager/design.md 第 3 节）。
//! 这里只列出、不删除。每一项带一个 `Target`，删除时（T6）按它重新校验路径。

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::SystemTime;

use super::inventory::is_reparse;
use super::{cmp_version, find_version, EnvArtifact, EnvCache, EnvStale, StaleKind};
use crate::util::{display_path, is_within};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rule {
    Cache,
    Artifact,
    Package,
    Incremental,
    Tool,
    Global,
    TestDir,
    TestCache,
}

/// 一项清理在后端的样子：前端只拿到 id
#[derive(Clone, Debug, PartialEq)]
pub struct Target {
    pub id: String,
    pub rule: Rule,
    pub project: Option<i64>,
    /// 要删的东西必须都在这个目录里面
    pub root: PathBuf,
    pub paths: Vec<PathBuf>,
    /// 缓存的官方清理命令（程序, 参数）；没有时删掉 `paths`
    pub command: Option<(PathBuf, Vec<String>)>,
}

pub struct Project {
    pub id: i64,
    pub name: String,
    pub root: PathBuf,
    /// 位于本项目里面的其他已登记项目，不算本项目的
    pub exclude: Vec<PathBuf>,
}

/// 由 (id, 名字, 路径) 建项目清单，算出互相嵌套的
pub fn projects_from(rows: &[(i64, String, PathBuf)]) -> Vec<Project> {
    rows.iter()
        .map(|(id, name, root)| Project {
            id: *id,
            name: name.clone(),
            root: root.clone(),
            exclude: rows.iter().filter(|(o, _, r)| o != id && is_within(r, root) && !is_within(root, r)).map(|(_, _, r)| r.clone()).collect(),
        })
        .collect()
}

/// 项目在用的版本：版本 → 用到它的项目名。全局缓存里保留这些。
#[derive(Default, Debug)]
pub struct InUse {
    pub electron: BTreeMap<String, Vec<String>>,
    /// 发行版目录名，例如 gradle-9.2.1-bin
    pub gradle: BTreeMap<String, Vec<String>>,
    pub build_tools: BTreeMap<String, Vec<String>>,
    /// 没写 buildToolsVersion 的安卓项目：用哪一版由 Gradle 插件决定，缺了会自动下载
    pub android_unpinned: Vec<String>,
    /// pnpm 存储格式版本（pnpm 10 → 10，pnpm 7–9 → 3）
    pub pnpm: BTreeMap<u32, Vec<String>>,
}

impl InUse {
    fn merge(&mut self, o: InUse) {
        fn m<K: Ord>(a: &mut BTreeMap<K, Vec<String>>, b: BTreeMap<K, Vec<String>>) {
            for (k, v) in b {
                let e = a.entry(k).or_default();
                for n in v {
                    if !e.contains(&n) {
                        e.push(n);
                    }
                }
            }
        }
        m(&mut self.electron, o.electron);
        m(&mut self.gradle, o.gradle);
        m(&mut self.build_tools, o.build_tools);
        m(&mut self.pnpm, o.pnpm);
        for n in o.android_unpinned {
            if !self.android_unpinned.contains(&n) {
                self.android_unpinned.push(n);
            }
        }
    }
}

#[derive(Default)]
pub struct ProjectScan {
    pub artifacts: Vec<EnvArtifact>,
    pub stale: Vec<EnvStale>,
    pub targets: Vec<Target>,
    pub in_use: InUse,
}

impl ProjectScan {
    fn merge(&mut self, o: ProjectScan) {
        self.artifacts.extend(o.artifacts);
        self.stale.extend(o.stale);
        self.targets.extend(o.targets);
        self.in_use.merge(o.in_use);
    }
}

// ---------------------------------------------------------------- 小工具

fn read(p: &Path) -> Option<String> {
    let m = fs::metadata(p).ok()?;
    (m.is_file() && m.len() < 1 << 20).then(|| fs::read_to_string(p).ok()).flatten()
}

/// 子文件夹（不含链接），按名字排序
fn subdirs(dir: &Path) -> Vec<(String, PathBuf)> {
    let mut v: Vec<(String, PathBuf)> = fs::read_dir(dir)
        .map(|rd| {
            rd.flatten()
                .filter(|e| e.metadata().is_ok_and(|m| m.is_dir() && !is_reparse(&m)))
                .map(|e| (e.file_name().to_string_lossy().into_owned(), e.path()))
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    v
}

fn rel(root: &Path, p: &Path) -> String {
    p.strip_prefix(root).unwrap_or(p).display().to_string()
}

fn id_part(s: &str) -> String {
    s.to_lowercase().replace('\\', "/")
}

/// “示例待办”“A、B”“A、B 等 5 个项目”
fn names(v: &[String]) -> String {
    match v.len() {
        0 => String::new(),
        1 | 2 => v.join("、"),
        n => format!("{} 等 {n} 个项目", v[..2].join("、")),
    }
}

fn kept_text(kept: &[(String, Option<&Vec<String>>)]) -> String {
    let parts: Vec<String> = kept
        .iter()
        .map(|(v, users)| match users.filter(|u| !u.is_empty()) {
            Some(u) => {
                let n = names(u);
                let gap = if n.ends_with(|c: char| c.is_ascii_alphanumeric()) { " " } else { "" };
                format!("{v}（{n}{gap}在用）")
            }
            None => v.clone(),
        })
        .collect();
    format!("保留了 {}", parts.join("、"))
}

fn by_version_desc(a: &str, b: &str) -> std::cmp::Ordering {
    cmp_version(b, a)
}

const SKIP_DIRS: &[&str] = &["node_modules", "target", "site-packages", "bin", "obj", "dist", "build", "out"];

/// 代码可能在的目录：项目根目录，加上它的子文件夹（有的项目文件夹只是个外壳）
fn code_dirs(p: &Project) -> Vec<PathBuf> {
    let mut v = vec![p.root.clone()];
    for (name, path) in subdirs(&p.root).into_iter().take(40) {
        let n = name.to_lowercase();
        if n.starts_with('.') || SKIP_DIRS.contains(&n.as_str()) || p.exclude.iter().any(|x| is_within(&path, x)) {
            continue;
        }
        v.push(path);
    }
    v
}

// ---------------------------------------------------------------- 整个删掉的文件夹 + 工具缓存

fn node_restore(dir: &Path) -> String {
    let has = |f: &str| dir.join(f).is_file();
    if has("pnpm-lock.yaml") {
        "pnpm install"
    } else if has("yarn.lock") {
        "yarn install"
    } else if has("bun.lockb") || has("bun.lock") {
        "bun install"
    } else {
        "npm install"
    }
    .into()
}

fn py_restore(dir: &Path, venv: &str) -> String {
    let has = |f: &str| dir.join(f).is_file();
    if has("uv.lock") {
        "uv sync".into()
    } else if has("poetry.lock") {
        "poetry install".into()
    } else if has("requirements.txt") {
        format!("重建 {venv} 后 pip install -r requirements.txt")
    } else {
        format!("重建 {venv}，再装一遍用到的包")
    }
}

fn has_ext(dir: &Path, exts: &[&str]) -> bool {
    fs::read_dir(dir)
        .map(|rd| rd.flatten().any(|e| e.path().extension().is_some_and(|x| exts.iter().any(|y| x.eq_ignore_ascii_case(y)))))
        .unwrap_or(false)
}

/// `dir` 是不是能整个删掉、能重新生成的文件夹；是的话返回怎么重新生成。要有对应的标志文件才算。`name` 是小写。
pub(crate) fn artifact_rule(name: &str, parent: &Path, dir: &Path) -> Option<String> {
    let has = |f: &str| parent.join(f).is_file();
    let gradle = || ["build.gradle", "build.gradle.kts", "settings.gradle", "settings.gradle.kts"].iter().any(|f| has(f));
    Some(match name {
        "node_modules" if has("package.json") => node_restore(parent),
        ".venv" | "venv" | "env" if dir.join("pyvenv.cfg").is_file() => py_restore(parent, name),
        "target" if has("Cargo.toml") => {
            if parent.file_name().is_some_and(|n| n == "src-tauri") {
                "下次运行 tauri dev 或 tauri build 时重新编译，要几分钟".into()
            } else {
                "cargo build（从头编译，要几分钟）".into()
            }
        }
        ".dart_tool" if has("pubspec.yaml") => "flutter pub get".into(),
        "build" if has("pubspec.yaml") => "flutter build".into(),
        "build" | ".gradle" | ".cxx" if gradle() => "Gradle 下次编译时重建".into(),
        ".next" if has("package.json") => "下次 next dev 或 next build 时重建".into(),
        ".svelte-kit" | ".nuxt" if has("package.json") => "下次运行开发服务器时重建".into(),
        "bin" | "obj" if has_ext(parent, &["csproj", "fsproj", "vbproj"]) => "dotnet build".into(),
        _ => return None,
    })
}

/// 本身就是缓存、删了自动重建的文件夹：（名字, 显示名, 理由）
const TOOL_IN_NODE_MODULES: &[(&str, &str, &str)] = &[
    (".vite", "Vite 预构建缓存", "下次启动开发服务器时自动重建"),
    (".astro", "Astro 构建缓存", "下次构建时自动重建"),
];
const TOOL_AT_PACKAGE: &[(&str, &str, &str)] = &[
    (".parcel-cache", "Parcel 缓存", "下次构建时自动重建"),
    (".turbo", "Turborepo 缓存", "下次构建时自动重建"),
];
const PY_TOOLS: &[(&str, &str)] = &[("__pycache__", "字节码"), (".pytest_cache", "测试"), (".mypy_cache", "类型检查"), (".ruff_cache", "代码检查")];

/// `parent` 下面叫 `name`（小写）的文件夹是不是工具自己的缓存
pub(crate) fn is_tool_dir(name: &str, parent: &Path) -> bool {
    let pn = parent.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
    (pn == "node_modules" && TOOL_IN_NODE_MODULES.iter().any(|(k, _, _)| *k == name))
        || (pn == ".next" && name == "cache")
        || TOOL_AT_PACKAGE.iter().any(|(k, _, _)| *k == name)
        || PY_TOOLS.iter().any(|(k, _)| *k == name)
}

const ARTIFACT_DEPTH: usize = 3;
const WALK_DEPTH: usize = 5;
const MAX_DIRS: usize = 8000;

struct Walker<'a> {
    p: &'a Project,
    running: Option<&'a Path>,
    out: ProjectScan,
    visited: usize,
    py: BTreeMap<&'static str, Vec<PathBuf>>,
}

impl Walker<'_> {
    fn add_artifact(&mut self, dir: &Path, mut restore: String) {
        let name = rel(&self.p.root, dir);
        if self.running.is_some_and(|exe| is_within(exe, dir)) {
            restore.push_str("（本程序正从这里运行，正在用的文件删不掉）");
        }
        let id = format!("a-{}-{}", self.p.id, id_part(&name));
        self.out.artifacts.push(EnvArtifact { id: id.clone(), project_id: self.p.id, name, path: display_path(dir), bytes: None, restore });
        self.out.targets.push(Target { id, rule: Rule::Artifact, project: Some(self.p.id), root: self.p.root.clone(), paths: vec![dir.to_path_buf()], command: None });
    }

    fn add_tool(&mut self, dir: &Path, label: &str, reason: &str) {
        let name = dir.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let id = format!("s-{}-tool-{}", self.p.id, id_part(&rel(&self.p.root, dir)));
        self.out.stale.push(EnvStale {
            id: id.clone(),
            kind: StaleKind::Tool,
            project_id: Some(self.p.id),
            name: label.into(),
            path: display_path(dir),
            files: vec![name],
            bytes: None,
            reason: reason.into(),
        });
        self.out.targets.push(Target { id, rule: Rule::Tool, project: Some(self.p.id), root: self.p.root.clone(), paths: vec![dir.to_path_buf()], command: None });
    }

    fn walk(&mut self, dir: &Path, depth: usize) {
        if self.visited >= MAX_DIRS {
            return;
        }
        self.visited += 1;
        for (name, path) in subdirs(dir) {
            if self.p.exclude.iter().any(|x| is_within(&path, x)) {
                continue;
            }
            let n = name.to_lowercase();
            if depth <= ARTIFACT_DEPTH {
                if let Some(restore) = artifact_rule(&n, dir, &path) {
                    self.add_artifact(&path, restore);
                    let inner: &[(&str, &str, &str)] = match n.as_str() {
                        "node_modules" => TOOL_IN_NODE_MODULES,
                        ".next" => &[("cache", "Next.js 构建缓存", "下次构建时自动重建")],
                        _ => &[],
                    };
                    for (sub, label, reason) in inner {
                        let p = path.join(sub);
                        if fs::symlink_metadata(&p).is_ok_and(|m| m.is_dir() && !is_reparse(&m)) {
                            self.add_tool(&p, label, reason);
                        }
                    }
                    continue;
                }
            }
            if let Some((key, _)) = PY_TOOLS.iter().find(|(k, _)| *k == n) {
                self.py.entry(*key).or_default().push(path);
                continue;
            }
            if let Some((_, label, reason)) = TOOL_AT_PACKAGE.iter().find(|(k, _, _)| *k == n) {
                self.add_tool(&path, label, reason);
                continue;
            }
            if n.starts_with('.') || n == "site-packages" || n == "node_modules" || n == "target" {
                continue;
            }
            if depth < WALK_DEPTH {
                self.walk(&path, depth + 1);
            }
        }
    }

    fn finish_python(&mut self) {
        if self.py.is_empty() {
            return;
        }
        let mut what = Vec::new();
        let mut files = Vec::new();
        let mut paths = Vec::new();
        for (key, label) in PY_TOOLS {
            if let Some(list) = self.py.remove(key) {
                what.push(*label);
                files.push(if list.len() > 1 { format!("{key}（{} 个文件夹）", list.len()) } else { key.to_string() });
                paths.extend(list);
            }
        }
        let name = format!("Python {}缓存", what.join("和"));
        let reason = if what.len() == 1 { "运行脚本时自动重建" } else { "运行脚本、跑测试和检查时自动重建" };
        let id = format!("s-{}-py", self.p.id);
        self.out.stale.push(EnvStale {
            id: id.clone(),
            kind: StaleKind::Tool,
            project_id: Some(self.p.id),
            name,
            path: display_path(&self.p.root),
            files,
            bytes: None,
            reason: reason.into(),
        });
        self.out.targets.push(Target { id, rule: Rule::Tool, project: Some(self.p.id), root: self.p.root.clone(), paths, command: None });
    }
}

// ---------------------------------------------------------------- 旧版本安装包

const PKG_EXT: &[&str] = &["exe", "msi", "apk", "aab", "dmg", "appimage", "zip", "7z", "blockmap"];
const PKG_DIRS: &[(&str, usize)] = &[
    ("dist", 2),
    ("release", 2),
    ("out", 2),
    (r"src-tauri\target\release\bundle", 2),
    (r"target\release\bundle", 2),
    (r"build\compose\binaries", 6),
    (r"build\app\outputs", 5),
];

/// 文件名里的程序名和版本号：“示例待办-1.0.1-安装版.exe” → (示例待办, 1.0.1, 1.0.1)，“ledger-v1.0.0.apk” → (ledger, 1.0.0, v1.0.0)
fn parse_package(file: &str) -> Option<(String, String, String)> {
    let v = find_version(file)?;
    let start = file.find(&v)?;
    let before = &file[..start];
    let disp = if before.ends_with(['v', 'V']) { format!("v{v}") } else { v.clone() };
    let program = before.trim_end_matches(['v', 'V']).trim_end_matches(['-', '_', ' ', '.']).to_lowercase();
    Some((program, v, disp))
}

/// 文件名是不是带版本号的安装包
pub(crate) fn is_package_file(name: &str) -> bool {
    Path::new(name).extension().is_some_and(|x| PKG_EXT.iter().any(|y| x.eq_ignore_ascii_case(y))) && parse_package(name).is_some()
}

fn package_files(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let Ok(m) = e.metadata() else { continue };
        if is_reparse(&m) {
            continue;
        }
        let p = e.path();
        if m.is_dir() {
            if depth > 1 {
                package_files(&p, depth - 1, out);
            }
        } else if p.extension().is_some_and(|x| PKG_EXT.iter().any(|y| x.eq_ignore_ascii_case(y))) {
            out.push(p);
        }
    }
}

fn packages(p: &Project, dirs: &[PathBuf], out: &mut ProjectScan) {
    let mut seen = HashSet::new();
    for code in dirs {
        for (sub, depth) in PKG_DIRS {
            let base = code.join(sub);
            if !base.is_dir() || !seen.insert(id_part(&base.display().to_string())) || p.exclude.iter().any(|x| is_within(&base, x)) {
                continue;
            }
            let mut files = Vec::new();
            package_files(&base, *depth, &mut files);
            // 程序 → 版本 → (显示的版本号, 文件)
            let mut progs: BTreeMap<String, BTreeMap<String, (String, Vec<PathBuf>)>> = BTreeMap::new();
            for f in files {
                let fname = f.file_name().unwrap_or_default().to_string_lossy().into_owned();
                if let Some((prog, v, disp)) = parse_package(&fname) {
                    progs.entry(prog).or_default().entry(v).or_insert_with(|| (disp, Vec::new())).1.push(f);
                }
            }
            let progs: Vec<_> = progs.into_iter().filter(|(_, vs)| vs.len() > 2).collect();
            let several = progs.len() > 1;
            for (prog, versions) in progs {
                let mut vs: Vec<(String, (String, Vec<PathBuf>))> = versions.into_iter().collect();
                vs.sort_by(|a, b| by_version_desc(&a.0, &b.0));
                let kept: Vec<(String, Option<&Vec<String>>)> = vs[..2].iter().map(|(_, (d, _))| (d.clone(), None)).collect();
                let reason = kept_text(&kept);
                for (v, (disp, mut list)) in vs.into_iter().skip(2) {
                    list.sort();
                    let label = if several && !prog.is_empty() { format!("{prog} 安装包 {disp}") } else { format!("安装包 {disp}") };
                    let id = format!("s-{}-pkg-{}|{}|{}", p.id, id_part(&rel(&p.root, &base)), prog, v);
                    out.stale.push(EnvStale {
                        id: id.clone(),
                        kind: StaleKind::Package,
                        project_id: Some(p.id),
                        name: label,
                        path: display_path(&base),
                        files: list.iter().map(|f| rel(&base, f)).collect(),
                        bytes: None,
                        reason: reason.clone(),
                    });
                    out.targets.push(Target { id, rule: Rule::Package, project: Some(p.id), root: base.clone(), paths: list, command: None });
                }
            }
        }
    }
}

// ---------------------------------------------------------------- Rust 增量编译的旧记录

pub const INCR_REASON: &str = "每个编译配置只用最新一份；删了以后，旧配置下次编译会慢一点";

fn incremental(p: &Project, dirs: &[PathBuf], out: &mut ProjectScan) {
    let mut seen = HashSet::new();
    for code in dirs.iter().flat_map(|d| [d.clone(), d.join("src-tauri")]) {
        let target = code.join("target");
        if !code.join("Cargo.toml").is_file() || !target.is_dir() || !seen.insert(id_part(&target.display().to_string())) {
            continue;
        }
        let mut incr_dirs = Vec::new();
        for (_, c) in subdirs(&target) {
            if c.join("incremental").is_dir() {
                incr_dirs.push(c.join("incremental"));
            } else {
                incr_dirs.extend(subdirs(&c).into_iter().map(|(_, g)| g.join("incremental")).filter(|g| g.is_dir()));
            }
        }
        for incr in incr_dirs {
            let mut groups: BTreeMap<String, Vec<(SystemTime, PathBuf)>> = BTreeMap::new();
            for (name, path) in subdirs(&incr) {
                let Some((krate, _hash)) = name.rsplit_once('-') else { continue };
                let t = fs::metadata(&path).and_then(|m| m.modified()).unwrap_or(SystemTime::UNIX_EPOCH);
                groups.entry(krate.to_string()).or_default().push((t, path));
            }
            let mut files: Vec<(usize, String)> = Vec::new();
            let mut paths = Vec::new();
            for (krate, mut list) in groups {
                if list.len() < 2 {
                    continue;
                }
                list.sort_by(|a, b| b.0.cmp(&a.0));
                files.push((list.len() - 1, krate));
                paths.extend(list.into_iter().skip(1).map(|(_, p)| p));
            }
            if paths.is_empty() {
                continue;
            }
            files.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
            let profile = incr.parent().and_then(|d| d.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let name = if profile == "debug" { "Rust 增量编译缓存".to_string() } else { format!("Rust 增量编译缓存（{profile}）") };
            let id = format!("s-{}-incr-{}", p.id, id_part(&rel(&p.root, &incr)));
            out.stale.push(EnvStale {
                id: id.clone(),
                kind: StaleKind::Build,
                project_id: Some(p.id),
                name,
                path: display_path(&incr),
                files: files.into_iter().map(|(n, k)| format!("{k}：{n} 份旧记录")).collect(),
                bytes: None,
                reason: INCR_REASON.into(),
            });
            out.targets.push(Target { id, rule: Rule::Incremental, project: Some(p.id), root: incr.clone(), paths, command: None });
        }
    }
}

// ---------------------------------------------------------------- 项目在用的版本

fn quoted_after(text: &str, key: &str) -> Option<String> {
    let at = text.find(key)? + key.len();
    let rest = &text[at..];
    let q = rest.find(['"', '\''])?;
    let rest = &rest[q + 1..];
    let end = rest.find(['"', '\''])?;
    Some(rest[..end].to_string()).filter(|s| !s.is_empty() && s.len() < 40)
}

fn in_use(p: &Project, dirs: &[PathBuf]) -> InUse {
    let mut u = InUse::default();
    let me = || vec![p.name.clone()];
    for d in dirs {
        let json = |f: &Path| read(f).and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok());
        if let Some(v) = json(&d.join(r"node_modules\electron\package.json")).and_then(|j| j.get("version")?.as_str().map(String::from)) {
            u.electron.insert(v, me());
        }
        if let Some(pm) = json(&d.join("package.json")).and_then(|j| j.get("packageManager")?.as_str().map(String::from)) {
            let major = pm.strip_prefix("pnpm@").and_then(|v| v.split('.').next()?.parse::<u32>().ok());
            let store = match major {
                Some(m) if m >= 10 => Some(m),
                Some(7..=9) => Some(3),
                _ => None,
            };
            if let Some(s) = store {
                u.pnpm.insert(s, me());
            }
        }
        for g in [d.clone(), d.join("android"), d.join(r"src-tauri\gen\android")] {
            if let Some(t) = read(&g.join(r"gradle\wrapper\gradle-wrapper.properties")) {
                let url = t.lines().find_map(|l| l.trim().strip_prefix("distributionUrl=")).unwrap_or("");
                if let Some(dist) = url.rsplit('/').next().and_then(|f| f.strip_suffix(".zip")).filter(|s| s.starts_with("gradle-")) {
                    u.gradle.insert(dist.to_string(), me());
                }
            }
            let android = ["app/build.gradle", "app/build.gradle.kts"].iter().any(|f| read(&g.join(f)).is_some_and(|t| t.contains("com.android")));
            let mut pinned = false;
            for f in ["app/build.gradle", "app/build.gradle.kts", "build.gradle", "build.gradle.kts"] {
                if let Some(v) = read(&g.join(f)).and_then(|t| quoted_after(&t, "buildToolsVersion")) {
                    u.build_tools.insert(v, me());
                    pinned = true;
                }
            }
            if android && !pinned && !u.android_unpinned.contains(&p.name) {
                u.android_unpinned.push(p.name.clone());
            }
        }
    }
    u
}

// ---------------------------------------------------------------- 项目

/// 一个项目的旧产物和能整个删掉的文件夹（大小留空，后台再算）
pub fn scan_project(p: &Project, running: Option<&Path>) -> ProjectScan {
    if !p.root.is_dir() {
        return ProjectScan::default();
    }
    let dirs = code_dirs(p);
    let mut w = Walker { p, running, out: ProjectScan::default(), visited: 0, py: BTreeMap::new() };
    w.walk(&p.root, 1);
    w.finish_python();
    let mut out = w.out;
    packages(p, &dirs, &mut out);
    incremental(p, &dirs, &mut out);
    out.in_use = in_use(p, &dirs);
    out
}

pub fn scan_projects(ps: &[Project], running: Option<&Path>) -> ProjectScan {
    let chunk = ps.len().div_ceil(8).max(1);
    let parts: Vec<ProjectScan> = thread::scope(|s| {
        let jobs: Vec<_> = ps.chunks(chunk).map(|part| s.spawn(move || part.iter().map(|p| scan_project(p, running)).collect::<Vec<_>>())).collect();
        jobs.into_iter().flat_map(|j| j.join().unwrap_or_default()).collect()
    });
    let mut all = ProjectScan::default();
    for p in parts {
        all.merge(p);
    }
    all
}

// ---------------------------------------------------------------- 全局

pub struct GlobalCtx<'a> {
    /// %LOCALAPPDATA%
    pub local: PathBuf,
    /// %USERPROFILE%
    pub home: PathBuf,
    /// 环境变量（用户级优先，已展开）
    pub var: &'a (dyn Fn(&str) -> Option<String> + Sync),
    pub android_sdk: Option<PathBuf>,
    /// 命令名 → 敲这个命令时实际运行的文件（pip、npm、uv、dotnet、go）
    pub tools: HashMap<&'static str, PathBuf>,
    /// 已登记项目（名字, 路径），用来说明 Playwright 浏览器被谁用着
    pub projects: Vec<(String, PathBuf)>,
}

impl GlobalCtx<'_> {
    fn dir_var(&self, name: &str) -> Option<PathBuf> {
        (self.var)(name).map(PathBuf::from)
    }

    fn gradle_home(&self) -> PathBuf {
        self.dir_var("GRADLE_USER_HOME").unwrap_or_else(|| self.home.join(".gradle"))
    }
}

pub fn caches(cx: &GlobalCtx) -> (Vec<EnvCache>, Vec<Target>) {
    let mut list = Vec::new();
    let mut targets = Vec::new();
    let mut push = |id: &str, name: &str, path: PathBuf, cmd: Option<(&'static str, &[&str])>, desc: String| {
        if !fs::symlink_metadata(&path).is_ok_and(|m| m.is_dir() && !is_reparse(&m)) {
            return;
        }
        let command = cmd.and_then(|(c, args)| cx.tools.get(c).map(|f| (f.clone(), args.iter().map(|a| a.to_string()).collect::<Vec<_>>())));
        let method = match (&command, cmd) {
            (Some(_), Some((c, args))) => format!("{c} {}", args.join(" ")),
            _ => "删除文件夹".into(),
        };
        list.push(EnvCache { id: id.into(), name: name.into(), path: display_path(&path), bytes: None, method, description: desc });
        let root = path.parent().map(Path::to_path_buf).unwrap_or_else(|| path.clone());
        targets.push(Target { id: id.into(), rule: Rule::Cache, project: None, root, paths: vec![path], command });
    };
    let redownload = "删了以后再装包会重新下载。";
    push("c-npm", "npm 下载缓存", cx.dir_var("npm_config_cache").unwrap_or_else(|| cx.local.join("npm-cache")), Some(("npm", &["cache", "clean", "--force"])), format!("npm install 下载过的包。{redownload}"));
    push("c-pip", "pip 下载缓存", cx.dir_var("PIP_CACHE_DIR").unwrap_or_else(|| cx.local.join(r"pip\cache")), Some(("pip", &["cache", "purge"])), format!("pip install 下载过的包。{redownload}"));
    push("c-uv", "uv 缓存", cx.dir_var("UV_CACHE_DIR").unwrap_or_else(|| cx.local.join(r"uv\cache")), Some(("uv", &["cache", "clean"])), "uv 下载和解压过的 Python 包。删了以后再装包会重新下载；uv 装的 Python 不在这里，不受影响。".into());
    push(
        "c-nuget",
        "NuGet 包缓存",
        cx.dir_var("NUGET_PACKAGES").unwrap_or_else(|| cx.home.join(r".nuget\packages")),
        Some(("dotnet", &["nuget", "locals", "global-packages", "--clear"])),
        "C# 项目用过的库。删了以后，下次编译会重新下载。".into(),
    );
    let gh = cx.gradle_home();
    push("c-gradle", "Gradle 缓存", gh.join("caches"), None, "安卓和 Java 项目编译时下载的依赖。删了以后，下次编译会重新下载，第一次会比较慢。".into());
    let default_gh = cx.home.join(".gradle");
    if !is_within(&default_gh, &gh) {
        push("c-gradle-old", "Gradle 缓存（旧位置）", default_gh.join("caches"), None, format!("设置 GRADLE_USER_HOME（{}）之前用的位置，现在的 Gradle 不会再用到。", display_path(&gh)));
    }
    let cargo = cx.dir_var("CARGO_HOME").unwrap_or_else(|| cx.home.join(".cargo"));
    push("c-cargo", "Cargo 下载缓存", cargo.join("registry"), None, "Rust 项目下载过的库的源码。删了以后，下次编译会重新下载。".into());
    push("c-go", "Go 编译缓存", cx.dir_var("GOCACHE").unwrap_or_else(|| cx.local.join("go-build")), Some(("go", &["clean", "-cache"])), "Go 编译的中间结果。删了以后，下次编译会慢一点。".into());
    (list, targets)
}

fn global_item(id: &str, name: &str, root: &Path, files: Vec<String>, paths: Vec<PathBuf>, reason: String, out: &mut (Vec<EnvStale>, Vec<Target>)) {
    if paths.is_empty() {
        return;
    }
    let path = if paths.len() == 1 { paths[0].clone() } else { root.to_path_buf() };
    out.0.push(EnvStale { id: id.into(), kind: StaleKind::Global, project_id: None, name: name.into(), path: display_path(&path), files, bytes: None, reason });
    out.1.push(Target { id: id.into(), rule: Rule::Global, project: None, root: root.to_path_buf(), paths, command: None });
}

/// 按版本分好的条目 → 保留的（项目在用的 + 最新 `keep_newest` 个）和要删的
fn split_versions<'a, T>(mut all: Vec<(String, T)>, used: &'a BTreeMap<String, Vec<String>>, keep_newest: usize) -> (Vec<(String, Option<&'a Vec<String>>)>, Vec<(String, T)>) {
    all.sort_by(|a, b| by_version_desc(&a.0, &b.0));
    let mut kept = Vec::new();
    let mut gone = Vec::new();
    for (i, (v, x)) in all.into_iter().enumerate() {
        let users = used.get(&v);
        if users.is_some() || i < keep_newest {
            kept.push((v, users));
        } else {
            gone.push((v, x));
        }
    }
    (kept, gone)
}

fn electron(cx: &GlobalCtx, u: &InUse, out: &mut (Vec<EnvStale>, Vec<Target>)) {
    let root = cx.dir_var("ELECTRON_CACHE").unwrap_or_else(|| cx.local.join(r"electron\Cache"));
    let zip_version = |name: &str| name.strip_prefix("electron-v").filter(|n| n.ends_with(".zip")).and_then(find_version);
    let mut by: BTreeMap<String, Vec<PathBuf>> = BTreeMap::new();
    for e in fs::read_dir(&root).into_iter().flatten().flatten() {
        let Ok(m) = e.metadata() else { continue };
        if is_reparse(&m) {
            continue;
        }
        let name = e.file_name().to_string_lossy().into_owned();
        let v = if m.is_dir() {
            fs::read_dir(e.path()).into_iter().flatten().flatten().find_map(|f| zip_version(&f.file_name().to_string_lossy()))
        } else {
            zip_version(&name)
        };
        if let Some(v) = v {
            by.entry(v).or_default().push(e.path());
        }
    }
    let (kept, gone) = split_versions(by.into_iter().collect(), &u.electron, 2);
    let files = gone.iter().map(|(v, ps)| if ps.len() > 1 { format!("v{v}（{} 份）", ps.len()) } else { format!("v{v}") }).collect();
    let kept: Vec<_> = kept.into_iter().map(|(v, us)| (format!("v{v}"), us)).collect();
    global_item("g-electron", "Electron 下载缓存", &root, files, gone.into_iter().flat_map(|(_, ps)| ps).collect(), kept_text(&kept), out);
}

fn playwright(cx: &GlobalCtx, out: &mut (Vec<EnvStale>, Vec<Target>)) {
    let root = cx.dir_var("PLAYWRIGHT_BROWSERS_PATH").filter(|p| p.as_os_str() != "0").unwrap_or_else(|| cx.local.join("ms-playwright"));
    // .links 里每个文件记着一个装过浏览器的 playwright-core 目录，它的 browsers.json 写着要哪一版
    let mut used: HashMap<(String, String), Vec<String>> = HashMap::new();
    for e in fs::read_dir(root.join(".links")).into_iter().flatten().flatten() {
        let Some(core) = read(&e.path()).map(|s| PathBuf::from(s.trim())) else { continue };
        let Some(j) = read(&core.join("browsers.json")).and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok()) else { continue };
        let who = cx.projects.iter().find(|(_, r)| is_within(&core, r)).map(|(n, _)| n.clone());
        for b in j.get("browsers").and_then(|b| b.as_array()).into_iter().flatten() {
            if let (Some(n), Some(r)) = (b.get("name").and_then(|x| x.as_str()), b.get("revision").and_then(|x| x.as_str())) {
                let users = used.entry((n.replace('-', "_"), r.to_string())).or_default();
                users.extend(who.clone());
            }
        }
    }
    let mut browsers: BTreeMap<String, Vec<(String, PathBuf)>> = BTreeMap::new();
    for (name, path) in subdirs(&root) {
        if let Some((b, r)) = name.rsplit_once('-').filter(|(_, r)| !r.is_empty() && r.chars().all(|c| c.is_ascii_digit())) {
            browsers.entry(b.to_string()).or_default().push((r.to_string(), path));
        }
    }
    let (mut files, mut paths) = (Vec::new(), Vec::new());
    // 只写有东西要删的浏览器保留了哪些版本
    let mut kept: Vec<(String, Vec<String>)> = Vec::new();
    for (b, revs) in browsers {
        let used_here: BTreeMap<String, Vec<String>> = used.iter().filter(|((n, _), _)| *n == b).map(|((_, r), us)| (r.clone(), us.clone())).collect();
        let (k, g) = split_versions(revs, &used_here, 2);
        if g.is_empty() {
            continue;
        }
        for (r, us) in k {
            let i = kept.iter().position(|(x, _)| *x == r).unwrap_or_else(|| {
                kept.push((r, Vec::new()));
                kept.len() - 1
            });
            for n in us.into_iter().flatten() {
                if !kept[i].1.contains(n) {
                    kept[i].1.push(n.clone());
                }
            }
        }
        for (r, p) in g {
            files.push(format!("{b}-{r}"));
            paths.push(p);
        }
    }
    kept.sort_by(|a, b| by_version_desc(&a.0, &b.0));
    let kept: Vec<_> = kept.iter().map(|(r, us)| (r.clone(), Some(us))).collect();
    global_item("g-playwright", "Playwright 浏览器", &root, files, paths, kept_text(&kept), out);
}

fn pnpm(cx: &GlobalCtx, u: &InUse, out: &mut (Vec<EnvStale>, Vec<Target>)) {
    let root = cx.dir_var("PNPM_STORE_DIR").unwrap_or_else(|| cx.local.join(r"pnpm\store"));
    let stores: Vec<(u32, PathBuf)> = subdirs(&root).into_iter().filter_map(|(n, p)| Some((n.strip_prefix('v')?.parse().ok()?, p))).collect();
    let Some(current) = stores.iter().map(|(v, _)| *v).max() else { return };
    let gone: Vec<&(u32, PathBuf)> = stores.iter().filter(|(v, _)| *v != current && !u.pnpm.contains_key(v)).collect();
    let pinned: Vec<String> = u.pnpm.iter().filter(|(v, _)| **v != current).map(|(v, us)| format!("v{v}（{}在用）", names(us))).collect();
    let old: Vec<String> = gone.iter().map(|(v, _)| format!("v{v}")).collect();
    let reason = if pinned.is_empty() {
        format!("新版 pnpm 用的是 v{current}，没有项目指定用旧版 pnpm，{} 不会再用到", old.join("、"))
    } else {
        format!("新版 pnpm 用的是 v{current}；保留了 {}", pinned.join("、"))
    };
    global_item("g-pnpm", "pnpm 旧格式存储", &root, old, gone.iter().map(|(_, p)| p.clone()).collect(), reason, out);
}

fn gradle(cx: &GlobalCtx, u: &InUse, out: &mut (Vec<EnvStale>, Vec<Target>)) {
    let dists = |home: &Path| -> Vec<(String, PathBuf)> {
        subdirs(&home.join(r"wrapper\dists")).into_iter().filter(|(n, _)| n.starts_with("gradle-") && find_version(n).is_some()).collect()
    };
    let gh = cx.gradle_home();
    let all = dists(&gh);
    // 同一版本的 -bin 和 -all 是两份，按目录名算
    let mut list: Vec<(String, (String, PathBuf))> = all.into_iter().map(|(n, p)| (find_version(&n).unwrap_or_default(), (n, p))).collect();
    list.sort_by(|a, b| by_version_desc(&a.0, &b.0));
    let mut kept = Vec::new();
    let (mut files, mut paths) = (Vec::new(), Vec::new());
    for (i, (v, (n, p))) in list.into_iter().enumerate() {
        let users = u.gradle.get(&n);
        if users.is_some() || i < 2 {
            kept.push((v, users));
        } else {
            files.push(n);
            paths.push(p);
        }
    }
    global_item("g-gradle", "Gradle 发行版", &gh.join(r"wrapper\dists"), files, paths, kept_text(&kept), out);

    let default_gh = cx.home.join(".gradle");
    if !is_within(&default_gh, &gh) {
        let old = dists(&default_gh);
        let reason = format!("设置 GRADLE_USER_HOME 之前的位置，现在 Gradle 用的是 {}", display_path(&gh));
        let files = old.iter().map(|(n, _)| n.clone()).collect();
        global_item("g-gradle-old", "Gradle 发行版（旧位置）", &default_gh.join(r"wrapper\dists"), files, old.into_iter().map(|(_, p)| p).collect(), reason, out);
    }
}

fn build_tools(cx: &GlobalCtx, u: &InUse, out: &mut (Vec<EnvStale>, Vec<Target>)) {
    let Some(sdk) = &cx.android_sdk else { return };
    let root = sdk.join("build-tools");
    let all: Vec<(String, PathBuf)> = subdirs(&root).into_iter().filter(|(n, _)| find_version(n).is_some()).collect();
    let (kept, gone) = split_versions(all, &u.build_tools, 2);
    let files = gone.iter().map(|(v, _)| v.clone()).collect();
    let mut reason = kept_text(&kept);
    if !u.android_unpinned.is_empty() {
        reason.push_str(&format!("；{} 没指定 build-tools 版本，缺了会在下次编译时自动下载", names(&u.android_unpinned)));
    }
    global_item("g-build-tools", "安卓 build-tools", &root, files, gone.into_iter().map(|(_, p)| p).collect(), reason, out);
}

/// 全局缓存里的旧版本
pub fn global_stale(cx: &GlobalCtx, u: &InUse) -> (Vec<EnvStale>, Vec<Target>) {
    let mut out = (Vec::new(), Vec::new());
    electron(cx, u, &mut out);
    playwright(cx, &mut out);
    pnpm(cx, u, &mut out);
    gradle(cx, u, &mut out);
    build_tools(cx, u, &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::envs::sizes::tests::{junction, put};
    use std::time::Duration;

    fn touch(p: &Path) {
        put(p, 1);
    }

    fn proj(id: i64, root: &Path) -> Project {
        Project { id, name: format!("项目{id}"), root: root.to_path_buf(), exclude: vec![] }
    }

    /// 把目录的修改时间改成 `ago` 秒前
    fn age(p: &Path, ago: u64) {
        use std::os::windows::fs::OpenOptionsExt;
        let f = fs::OpenOptions::new().access_mode(0x100).custom_flags(0x0200_0000).open(p).unwrap();
        f.set_modified(SystemTime::now() - Duration::from_secs(ago)).unwrap();
    }

    fn stale<'a>(s: &'a ProjectScan, id: &str) -> &'a EnvStale {
        s.stale.iter().find(|x| x.id == id).unwrap_or_else(|| panic!("没有 {id}：{:?}", s.stale.iter().map(|x| &x.id).collect::<Vec<_>>()))
    }

    fn target<'a>(targets: &'a [Target], id: &str) -> &'a Target {
        targets.iter().find(|x| x.id == id).unwrap()
    }

    #[test]
    fn parses_package_names() {
        assert_eq!(parse_package("示例待办-1.0.1-安装版.exe"), Some(("示例待办".into(), "1.0.1".into(), "1.0.1".into())));
        assert_eq!(parse_package("示例待办-1.0.1-安装版.exe.blockmap").map(|x| x.1), Some("1.0.1".into()));
        assert_eq!(parse_package("ledger-v1.0.0-debug.apk"), Some(("ledger".into(), "1.0.0".into(), "v1.0.0".into())));
        assert_eq!(parse_package("project-manager_0.2.0_x64_zh-CN.msi").map(|x| x.0), Some("project-manager".into()));
        assert_eq!(parse_package("setup.exe"), None);
    }

    #[test]
    fn old_packages_keep_newest_two() {
        let t = tempfile::tempdir().unwrap();
        let root = t.path().join("todo");
        for v in ["1.0.0", "1.0.1", "1.0.2", "1.0.3"] {
            touch(&root.join("dist").join(format!("示例待办-{v}-安装版.exe")));
            touch(&root.join("dist").join(format!("示例待办-{v}-安装版.exe.blockmap")));
            touch(&root.join("dist").join(format!("示例待办-{v}-便携版.exe")));
        }
        touch(&root.join("dist").join("other-2.0.zip"));
        touch(&root.join("dist").join("win-unpacked").join("示例待办.exe"));
        let bundle = root.join(r"src-tauri\target\release\bundle");
        for v in ["0.1.0", "0.2.0", "0.3.0", "0.3.1"] {
            touch(&bundle.join("nsis").join(format!("project-manager_{v}_x64-setup.exe")));
            touch(&bundle.join("msi").join(format!("project-manager_{v}_x64_zh-CN.msi")));
        }
        let s = scan_project(&proj(6, &root), None);
        let pkgs: Vec<&str> = s.stale.iter().filter(|x| x.kind == StaleKind::Package).map(|x| x.name.as_str()).collect();
        assert_eq!(pkgs, ["安装包 1.0.1", "安装包 1.0.0", "安装包 0.2.0", "安装包 0.1.0"]);
        let a = stale(&s, "s-6-pkg-dist|示例待办|1.0.1");
        assert_eq!(a.files, ["示例待办-1.0.1-便携版.exe", "示例待办-1.0.1-安装版.exe", "示例待办-1.0.1-安装版.exe.blockmap"]);
        assert_eq!(a.reason, "保留了 1.0.3、1.0.2");
        let b = stale(&s, "s-6-pkg-src-tauri/target/release/bundle|project-manager|0.2.0");
        assert_eq!(b.files, [r"msi\project-manager_0.2.0_x64_zh-CN.msi", r"nsis\project-manager_0.2.0_x64-setup.exe"]);
        assert_eq!(b.reason, "保留了 0.3.1、0.3.0");
        assert_eq!(target(&s.targets, &b.id).paths.len(), 2);
        // 旧安装包在 target 里，勾了整个 target 时前端靠路径判断“包含在内”
        let tgt = s.artifacts.iter().find(|a| a.name == r"src-tauri\target");
        assert!(tgt.is_none(), "没有 Cargo.toml 的 target 不算依赖文件夹");
    }

    #[test]
    fn incremental_keeps_newest_per_crate() {
        let t = tempfile::tempdir().unwrap();
        let root = t.path().join("pm");
        touch(&root.join(r"src-tauri\Cargo.toml"));
        let incr = root.join(r"src-tauri\target\debug\incremental");
        let mk = |name: &str, ago: u64| {
            let d = incr.join(name);
            touch(&d.join("s-1").join("dep-graph.bin"));
            age(&d, ago);
            d
        };
        let lib_new = mk("project_manager_lib-aaa", 10);
        let lib_old1 = mk("project_manager_lib-bbb", 100);
        let lib_old2 = mk("project_manager_lib-ccc", 1000);
        let _bin = mk("project_manager-ddd", 10);
        let bs_old = mk("build_script_build-eee", 500);
        let _bs_new = mk("build_script_build-fff", 50);
        let s = scan_project(&proj(5, &root), None);
        let item = stale(&s, "s-5-incr-src-tauri/target/debug/incremental");
        assert_eq!(item.name, "Rust 增量编译缓存");
        assert_eq!(item.files, ["project_manager_lib：2 份旧记录", "build_script_build：1 份旧记录"]);
        let mut paths = target(&s.targets, &item.id).paths.clone();
        paths.sort();
        let mut want = vec![lib_old1, lib_old2, bs_old];
        want.sort();
        assert_eq!(paths, want);
        assert!(!paths.contains(&lib_new));
        assert_eq!(s.artifacts.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(), [r"src-tauri\target"]);
    }

    #[test]
    fn folders_need_markers_and_links_are_not_followed() {
        let t = tempfile::tempdir().unwrap();
        let root = t.path().join("p");
        let outside = t.path().join("outside");
        touch(&root.join("package.json"));
        touch(&root.join("pnpm-lock.yaml"));
        touch(&root.join(r"node_modules\.vite\deps\x.js"));
        touch(&root.join(r"web\node_modules\x.js")); // web 里没有 package.json
        touch(&root.join("requirements.txt"));
        touch(&root.join(r".venv\pyvenv.cfg"));
        touch(&root.join(r".venv\Lib\site-packages\pkg\__pycache__\a.pyc"));
        touch(&root.join(r"app\__pycache__\a.pyc"));
        touch(&root.join(r"app\sub\__pycache__\b.pyc"));
        touch(&root.join(r".pytest_cache\v\x"));
        touch(&root.join(r"nested\package.json"));
        touch(&root.join(r"nested\node_modules\x.js"));
        touch(&outside.join("package.json"));
        touch(&outside.join(r"node_modules\x.js"));
        junction(&root.join("linked"), &outside);
        let mut p = proj(1, &root);
        p.exclude = vec![root.join("nested")];
        let exe = root.join(r"node_modules\.bin\app.exe");
        let s = scan_project(&p, Some(&exe));
        let names: Vec<(&str, &str)> = s.artifacts.iter().map(|a| (a.name.as_str(), a.restore.as_str())).collect();
        assert_eq!(names, [(".venv", "重建 .venv 后 pip install -r requirements.txt"), ("node_modules", "pnpm install（本程序正从这里运行，正在用的文件删不掉）")]);
        let vite = stale(&s, "s-1-tool-node_modules/.vite");
        assert_eq!((vite.name.as_str(), vite.path.as_str()), ("Vite 预构建缓存", root.join(r"node_modules\.vite").to_str().unwrap()));
        let py = stale(&s, "s-1-py");
        assert_eq!(py.name, "Python 字节码和测试缓存");
        assert_eq!(py.files, ["__pycache__（2 个文件夹）", ".pytest_cache"]);
        assert_eq!(target(&s.targets, "s-1-py").paths.len(), 3);
        for t in &s.targets {
            for p in &t.paths {
                assert!(is_within(p, &root) && !is_within(p, &outside) && !is_within(p, &root.join("nested")), "{p:?}");
            }
        }
    }

    #[test]
    fn nested_projects_are_excluded() {
        let rows = vec![(1, "外".to_string(), PathBuf::from(r"D:\a")), (2, "里".to_string(), PathBuf::from(r"D:\a\projects\b")), (3, "旁".to_string(), PathBuf::from(r"D:\ab"))];
        let ps = projects_from(&rows);
        assert_eq!(ps[0].exclude, [PathBuf::from(r"D:\a\projects\b")]);
        assert!(ps[1].exclude.is_empty() && ps[2].exclude.is_empty());
    }

    struct Machine {
        _t: tempfile::TempDir,
        local: PathBuf,
        home: PathBuf,
        gradle: PathBuf,
        sdk: PathBuf,
        proj: PathBuf,
    }

    fn machine() -> Machine {
        let t = tempfile::tempdir().unwrap();
        let (local, home, gradle, sdk, proj) = (t.path().join("Local"), t.path().join("home"), t.path().join(r"Android\Gradle"), t.path().join(r"Android\Sdk"), t.path().join("todo"));
        let cache = local.join(r"electron\Cache");
        for (dir, v) in [("h1", "45.2.1"), ("h2", "45.0.0"), ("h3", "44.10.2"), ("h4", "44.4.5"), ("h5", "44.4.5"), ("h6", "37.10.3")] {
            touch(&cache.join(dir).join(format!("electron-v{v}-win32-x64.zip")));
        }
        touch(&cache.join("electron-v37.10.3-win32-x64.zip"));
        touch(&cache.join("electron-v38.8.6-win32-x64.zip"));
        let pw = local.join("ms-playwright");
        for d in ["chromium-1200", "chromium-1217", "chromium-1228", "chromium-1234", "chromium_headless_shell-1217", "chromium_headless_shell-1234", "ffmpeg-1011"] {
            touch(&pw.join(d).join("x"));
        }
        // 项目用的 playwright-core 要的是 1217
        let core = proj.join(r"node_modules\playwright-core");
        put(&core.join("browsers.json"), 0);
        fs::write(core.join("browsers.json"), r#"{"browsers":[{"name":"chromium","revision":"1217"},{"name":"chromium-headless-shell","revision":"1217"}]}"#).unwrap();
        fs::create_dir_all(pw.join(".links")).unwrap();
        fs::write(pw.join(".links").join("abc"), core.display().to_string()).unwrap();
        for v in ["v10", "v11", "v3"] {
            touch(&local.join(r"pnpm\store").join(v).join("files").join("x"));
        }
        for d in ["gradle-9.2.1-bin", "gradle-8.11.1-bin", "gradle-8.9-all", "gradle-8.7-bin"] {
            touch(&gradle.join(r"wrapper\dists").join(d).join("x"));
        }
        touch(&home.join(r".gradle\wrapper\dists\gradle-8.0-bin\x"));
        touch(&home.join(r".gradle\caches\x"));
        touch(&gradle.join(r"caches\x"));
        for v in ["29.0.3", "33.0.1", "34.0.0", "35.0.0", "36.0.0"] {
            touch(&sdk.join("build-tools").join(v).join("aapt.exe"));
        }
        touch(&local.join(r"npm-cache\_cacache\x"));
        touch(&local.join(r"pip\cache\http\x"));
        touch(&home.join(r".cargo\registry\x"));
        Machine { _t: t, local, home, gradle, sdk, proj }
    }

    #[test]
    fn global_caches_keep_used_and_newest() {
        let m = machine();
        let gradle_home = m.gradle.display().to_string();
        let var = move |n: &str| (n == "GRADLE_USER_HOME").then(|| gradle_home.clone());
        let cx = GlobalCtx {
            local: m.local.clone(),
            home: m.home.clone(),
            var: &var,
            android_sdk: Some(m.sdk.clone()),
            tools: HashMap::from([("npm", PathBuf::from(r"C:\Program Files\nodejs\npm.cmd"))]),
            projects: vec![("示例待办".into(), m.proj.clone())],
        };
        let mut u = InUse::default();
        u.electron.insert("37.10.3".into(), vec!["示例待办".into()]);
        u.build_tools.insert("33.0.1".into(), vec!["Flutter 记账".into()]);
        u.gradle.insert("gradle-8.7-bin".into(), vec!["Flutter 记账".into()]);
        u.android_unpinned = vec!["sample-core".into()];
        let (stale, targets) = global_stale(&cx, &u);
        let get = |id: &str| stale.iter().find(|s| s.id == id).unwrap_or_else(|| panic!("没有 {id}"));

        let e = get("g-electron");
        assert_eq!(e.files, ["v44.10.2", "v44.4.5（2 份）", "v38.8.6"]);
        assert_eq!(e.reason, "保留了 v45.2.1、v45.0.0、v37.10.3（示例待办在用）");
        assert_eq!(target(&targets, "g-electron").paths.len(), 4);

        // 1217 是项目在用的，不删；headless 只有两版、ffmpeg 一版，都不动
        let p = get("g-playwright");
        assert_eq!(p.files, ["chromium-1200"]);
        assert_eq!(p.reason, "保留了 1234、1228、1217（示例待办在用）");

        let pn = get("g-pnpm");
        assert_eq!(pn.files, ["v10", "v3"]);
        assert_eq!(pn.reason, "新版 pnpm 用的是 v11，没有项目指定用旧版 pnpm，v10、v3 不会再用到");

        let g = get("g-gradle");
        assert_eq!(g.files, ["gradle-8.9-all"]);
        assert_eq!(g.reason, "保留了 9.2.1、8.11.1、8.7（Flutter 记账在用）");
        let old = get("g-gradle-old");
        assert_eq!(old.files, ["gradle-8.0-bin"]);
        assert!(old.reason.starts_with("设置 GRADLE_USER_HOME 之前的位置"));

        let b = get("g-build-tools");
        assert_eq!(b.files, ["34.0.0", "29.0.3"]);
        assert_eq!(b.reason, "保留了 36.0.0、35.0.0、33.0.1（Flutter 记账在用）；sample-core 没指定 build-tools 版本，缺了会在下次编译时自动下载");
        assert_eq!(kept_text(&[("v45.2.1".into(), Some(&vec!["MCP".to_string()]))]), "保留了 v45.2.1（MCP 在用）");

        for t in &targets {
            assert!(t.paths.iter().all(|p| is_within(p, &t.root) && p != &t.root), "{t:?}");
        }

        let (caches, ct) = caches(&cx);
        let got: Vec<(&str, &str)> = caches.iter().map(|c| (c.id.as_str(), c.method.as_str())).collect();
        assert_eq!(got, [("c-npm", "npm cache clean --force"), ("c-pip", "删除文件夹"), ("c-gradle", "删除文件夹"), ("c-gradle-old", "删除文件夹"), ("c-cargo", "删除文件夹")]);
        assert_eq!(target(&ct, "c-npm").command.as_ref().map(|c| c.1.join(" ")), Some("cache clean --force".into()));
        assert_eq!(caches.iter().find(|c| c.id == "c-gradle").unwrap().path, m.gradle.join("caches").display().to_string());
    }

    /// 手动运行：$env:PM_DB 指向 projects.db（只读打开）。只列出、算大小，不删任何东西。
    #[test]
    #[ignore]
    fn real_cleanup() {
        use crate::envs::{fixes::Ctx as FixCtx, inventory, pathenv, sizes};
        let db = std::env::var("PM_DB").expect("设置 PM_DB");
        let conn = rusqlite::Connection::open_with_flags(&db, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        let mut st = conn.prepare("SELECT id, name, path FROM projects ORDER BY id").unwrap();
        let rows: Vec<(i64, String, PathBuf)> = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, PathBuf::from(r.get::<_, String>(2)?)))).unwrap().flatten().collect();
        let t0 = std::time::Instant::now();
        let ps = projects_from(&rows);
        let exe = std::env::current_exe().ok();
        let scan = scan_projects(&ps, exe.as_deref());
        println!("项目扫描 {:?}；在用 {:?}", t0.elapsed(), scan.in_use);
        let sys = pathenv::Sys::read();
        let inv = inventory::collect(&sys);
        let fx = FixCtx::new(&sys, &inv, &pathenv::run_version);
        let tools: HashMap<&'static str, PathBuf> = fx.before().into_iter().filter_map(|r| Some((r.name, r.file?))).collect();
        let var = |n: &str| inventory::env_var(n);
        let cx = GlobalCtx {
            local: PathBuf::from(std::env::var("LOCALAPPDATA").unwrap()),
            home: PathBuf::from(std::env::var("USERPROFILE").unwrap()),
            var: &var,
            android_sdk: var("ANDROID_HOME").or_else(|| var("ANDROID_SDK_ROOT")).map(PathBuf::from),
            tools,
            projects: rows.iter().map(|(_, n, p)| (n.clone(), p.clone())).collect(),
        };
        let (caches, ct) = caches(&cx);
        let (gstale, gt) = global_stale(&cx, &scan.in_use);
        let targets: Vec<&Target> = scan.targets.iter().chain(&ct).chain(&gt).collect();
        let jobs = targets.iter().map(|t| sizes::Job { id: t.id.clone(), paths: t.paths.clone(), skip: vec![] }).collect();
        let got = std::sync::Mutex::new(HashMap::new());
        let t1 = std::time::Instant::now();
        sizes::run(jobs, 4, &|| true, &|s| {
            got.lock().unwrap().insert(s.id, s.bytes);
        });
        let got = got.into_inner().unwrap();
        println!("算大小 {:?}（{} 项）", t1.elapsed(), got.len());
        let gb = |id: &str| format!("{:.2} GB", *got.get(id).unwrap_or(&0) as f64 / 1e9);
        let pname = |id: Option<i64>| rows.iter().find(|r| Some(r.0) == id).map(|r| r.1.clone()).unwrap_or_default();
        println!("\n== 下载缓存");
        for c in &caches {
            println!("{} | {} | {} | {}", c.name, gb(&c.id), c.method, c.path);
        }
        println!("\n== 全局旧版本");
        for s in &gstale {
            println!("{} | {} | {:?} | {} | {}", s.name, gb(&s.id), s.files, s.reason, s.path);
        }
        println!("\n== 项目旧产物");
        for s in &scan.stale {
            println!("[{}] {} | {} | {:?} | {} | {}", pname(s.project_id), s.name, gb(&s.id), s.files.iter().take(6).collect::<Vec<_>>(), s.reason, s.path);
        }
        println!("\n== 整个删掉的文件夹");
        for a in &scan.artifacts {
            println!("[{}] {} | {} | {}", pname(Some(a.project_id)), a.name, gb(&a.id), a.restore);
        }
    }

    #[test]
    fn project_versions_in_use() {
        let t = tempfile::tempdir().unwrap();
        let root = t.path().join("app");
        put(&root.join(r"node_modules\electron\package.json"), 0);
        fs::write(root.join(r"node_modules\electron\package.json"), r#"{"name":"electron","version":"45.2.1"}"#).unwrap();
        fs::write(root.join("package.json"), r#"{"packageManager":"pnpm@9.15.0"}"#).unwrap();
        put(&root.join(r"android\gradle\wrapper\gradle-wrapper.properties"), 0);
        fs::write(root.join(r"android\gradle\wrapper\gradle-wrapper.properties"), "distributionUrl=https\\://services.gradle.org/distributions/gradle-8.7-bin.zip\n").unwrap();
        put(&root.join(r"android\app\build.gradle"), 0);
        fs::write(root.join(r"android\app\build.gradle"), "android {\n  buildToolsVersion \"34.0.0\"\n}\n").unwrap();
        let s = scan_project(&proj(3, &root), None);
        let me = vec!["项目3".to_string()];
        assert_eq!(s.in_use.electron.get("45.2.1"), Some(&me));
        assert_eq!(s.in_use.pnpm.get(&3), Some(&me));
        assert_eq!(s.in_use.gradle.get("gradle-8.7-bin"), Some(&me));
        assert_eq!(s.in_use.build_tools.get("34.0.0"), Some(&me));
        assert!(s.in_use.android_unpinned.is_empty());

        let f = t.path().join("flutter");
        put(&f.join(r"android\app\build.gradle.kts"), 0);
        fs::write(f.join(r"android\app\build.gradle.kts"), "plugins { id(\"com.android.application\") }\n").unwrap();
        assert_eq!(scan_project(&proj(4, &f), None).in_use.android_unpinned, ["项目4"]);
    }
}
