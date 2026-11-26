//! PATH：读用户级 / 系统级 PATH，像终端一样按 PATHEXT 找命令，把找到的文件对应到已安装的组件。
//! 这里只读；写注册表在 `fixes::apply`。

use std::collections::{HashMap, HashSet};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use super::win::{self, Hive};
use super::{EnvCommand, EnvPathEntry, Inst, Kind, Scope};
use crate::util::{display_path, is_within, CREATE_NO_WINDOW};

pub const MACHINE_ENV: &str = r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment";
/// 和 Python 默认版本有关的变量：新的安装管理器看前一个，旧版 py 启动器看后一个
pub const PY_VARS: [&str; 2] = ["PYTHON_MANAGER_DEFAULT", "PY_PYTHON"];
const DEFAULT_PATHEXT: &str = ".COM;.EXE;.BAT;.CMD;.VBS;.VBE;.JS;.JSE;.WSF;.WSH;.MSC";

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    /// 注册表里的原文（可能带 %变量%），写回时原样保留
    pub raw: String,
    pub dir: PathBuf,
}

/// 环境变量的快照：两级 PATH、PATHEXT、和 Python 默认版本有关的变量。
#[derive(Clone, Debug, Default)]
pub struct Sys {
    pub machine: Vec<Entry>,
    pub user: Vec<Entry>,
    pub pathext: Vec<String>,
    pub user_vars: HashMap<String, String>,
    pub machine_vars: HashMap<String, String>,
}

impl Sys {
    pub fn read() -> Sys {
        let user = win::get_str(Hive::User, "Environment", "Path").map(|(s, _)| s).unwrap_or_default();
        let machine = win::get_str(Hive::Machine, MACHINE_ENV, "Path").map(|(s, _)| s).unwrap_or_default();
        let pathext = win::get_string(Hive::Machine, MACHINE_ENV, "PATHEXT")
            .or_else(|| std::env::var("PATHEXT").ok())
            .unwrap_or_else(|| DEFAULT_PATHEXT.into());
        let read_vars = |hive: Hive, sub: &str| {
            PY_VARS
                .iter()
                .filter_map(|n| win::get_string(hive, sub, n).map(|v| (n.to_string(), v)))
                .collect::<HashMap<_, _>>()
        };
        Sys {
            machine: entries(&machine, expand_env),
            user: entries(&user, expand_env),
            pathext: parse_pathext(&pathext),
            user_vars: read_vars(Hive::User, "Environment"),
            machine_vars: read_vars(Hive::Machine, MACHINE_ENV),
        }
    }

    /// 生效的值：用户级优先，其次系统级
    pub fn var(&self, name: &str) -> Option<&str> {
        self.user_vars.get(name).or_else(|| self.machine_vars.get(name)).map(|s| s.as_str())
    }

    pub fn user_raw(&self) -> Vec<String> {
        self.user.iter().map(|e| e.raw.clone()).collect()
    }

    /// 改完以后的样子（用来预览，不写注册表）
    pub fn with_changes(&self, user_path: &[String], vars: &[(String, Option<String>)]) -> Sys {
        let mut s = self.clone();
        let old: HashMap<&str, &PathBuf> = self.user.iter().map(|e| (e.raw.as_str(), &e.dir)).collect();
        s.user = user_path
            .iter()
            .map(|raw| Entry { raw: raw.clone(), dir: old.get(raw.as_str()).map(|d| (*d).clone()).unwrap_or_else(|| PathBuf::from(expand_env(raw))) })
            .collect();
        for (k, v) in vars {
            match v {
                Some(v) => s.user_vars.insert(k.clone(), v.clone()),
                None => s.user_vars.remove(k),
            };
        }
        s
    }
}

pub fn parse_pathext(s: &str) -> Vec<String> {
    s.split(';').map(|x| x.trim().to_lowercase()).filter(|x| x.starts_with('.')).collect()
}

/// 按分号拆开（引号里的分号不算），去掉空项；目录名两边的引号去掉（原文保留）
pub fn entries(raw: &str, expand: impl Fn(&str) -> String) -> Vec<Entry> {
    let mut parts = Vec::new();
    let (mut cur, mut quoted) = (String::new(), false);
    for c in raw.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                cur.push(c);
            }
            ';' if !quoted => parts.push(std::mem::take(&mut cur)),
            _ => cur.push(c),
        }
    }
    parts.push(cur);
    parts
        .into_iter()
        .filter(|s| !s.trim().trim_matches('"').trim().is_empty())
        .map(|s| {
            let dir = PathBuf::from(expand(s.trim().trim_matches('"')));
            Entry { raw: s, dir }
        })
        .collect()
}

/// 展开 %变量%：先看注册表里的用户变量、系统变量，再看本进程的环境变量。找不到的原样保留。
pub fn expand_env(s: &str) -> String {
    expand_with(s, |name| {
        win::get_string(Hive::User, "Environment", name)
            .or_else(|| win::get_string(Hive::Machine, MACHINE_ENV, name))
            .or_else(|| std::env::var(name).ok())
    })
}

pub fn expand_with(s: &str, lookup: impl Fn(&str) -> Option<String>) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find('%') {
        out.push_str(&rest[..i]);
        let after = &rest[i + 1..];
        match after.find('%') {
            Some(j) if j > 0 => {
                let name = &after[..j];
                match lookup(name) {
                    Some(v) => out.push_str(&v),
                    None => {
                        out.push('%');
                        out.push_str(name);
                        out.push('%');
                    }
                }
                rest = &after[j + 1..];
            }
            _ => {
                out.push('%');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// 比较目录用的键：小写、统一反斜杠、去掉末尾的反斜杠
pub fn norm_key(p: &Path) -> String {
    let s = p.to_string_lossy().replace('/', "\\").to_lowercase();
    s.trim_end_matches('\\').to_string()
}

// ---------------------------------------------------------------- 在 PATH 里找命令

/// 每个目录里有哪些文件（小写文件名），同一次扫描里只读一次
#[derive(Default)]
pub struct DirCache(HashMap<String, Option<HashSet<String>>>);

impl DirCache {
    fn list(&mut self, dir: &Path) -> Option<&HashSet<String>> {
        self.0
            .entry(norm_key(dir))
            .or_insert_with(|| {
                let rd = std::fs::read_dir(dir).ok()?;
                Some(
                    rd.flatten()
                        .filter(|e| e.file_type().map(|t| !t.is_dir()).unwrap_or(false))
                        .map(|e| e.file_name().to_string_lossy().to_lowercase())
                        .collect(),
                )
            })
            .as_ref()
    }
}

pub struct Dir {
    pub scope: Scope,
    pub entry: Entry,
    pub exists: bool,
    names: HashSet<String>,
}

/// 生效的 PATH：系统级在前，用户级在后（Windows 拼接新进程 PATH 的顺序）
pub struct PathIndex {
    pub dirs: Vec<Dir>,
    pathext: Vec<String>,
}

impl PathIndex {
    pub fn build(sys: &Sys, cache: &mut DirCache) -> PathIndex {
        let mut dirs = Vec::new();
        for (scope, list) in [(Scope::Machine, &sys.machine), (Scope::User, &sys.user)] {
            for e in list {
                let names = cache.list(&e.dir).cloned();
                dirs.push(Dir { scope, entry: e.clone(), exists: names.is_some(), names: names.unwrap_or_default() });
            }
        }
        PathIndex { dirs, pathext: sys.pathext.clone() }
    }

    /// 目录里的这个命令（按 PATHEXT 顺序找第一个）
    fn find_in(&self, d: &Dir, cmd: &str) -> Option<PathBuf> {
        let cmd = cmd.to_lowercase();
        self.pathext.iter().find_map(|ext| {
            let name = format!("{cmd}{ext}");
            d.names.contains(&name).then(|| d.entry.dir.join(&name))
        })
    }

    /// 所有找得到的同名文件，按 PATH 顺序；第一个就是实际运行的。重复的目录只算一次。
    pub fn find_all(&self, cmd: &str) -> Vec<(Scope, PathBuf)> {
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for d in &self.dirs {
            if let Some(f) = self.find_in(d, cmd) {
                if seen.insert(norm_key(&f)) {
                    out.push((d.scope, f));
                }
            }
        }
        out
    }

    pub fn entries(&self) -> Vec<EnvPathEntry> {
        let mut seen = HashSet::new();
        self.dirs
            .iter()
            .map(|d| EnvPathEntry {
                scope: d.scope,
                path: display_path(&d.entry.dir),
                exists: d.exists,
                duplicate: !seen.insert(norm_key(&d.entry.dir)),
                provides: PROVIDES.iter().filter(|c| self.find_in(d, c).is_some()).map(|c| c.to_string()).collect(),
            })
            .collect()
    }

    /// 用户级 PATH 里不存在的目录、和前面重复的目录（原文）
    pub fn user_dead_and_dups(&self) -> (Vec<String>, Vec<String>) {
        let mut seen = HashSet::new();
        let (mut dead, mut dups) = (Vec::new(), Vec::new());
        for d in &self.dirs {
            let first = seen.insert(norm_key(&d.entry.dir));
            if d.scope == Scope::User {
                if !d.exists {
                    dead.push(d.entry.raw.clone());
                } else if !first {
                    dups.push(d.entry.raw.clone());
                }
            }
        }
        (dead, dups)
    }

    pub fn machine_dead(&self) -> Vec<String> {
        self.dirs.iter().filter(|d| d.scope == Scope::Machine && !d.exists).map(|d| display_path(&d.entry.dir)).collect()
    }
}

// ---------------------------------------------------------------- 常用命令

pub struct CmdSpec {
    pub name: &'static str,
    pub kind: Kind,
    /// 读版本时的参数（只在对应不到已安装组件时才运行）
    pub args: &'static [&'static str],
}

pub const COMMANDS: &[CmdSpec] = &[
    CmdSpec { name: "python", kind: Kind::Python, args: &["--version"] },
    CmdSpec { name: "pip", kind: Kind::Python, args: &["--version"] },
    CmdSpec { name: "py", kind: Kind::Python, args: &["--version"] },
    CmdSpec { name: "pymanager", kind: Kind::Python, args: &[] },
    CmdSpec { name: "node", kind: Kind::Node, args: &["--version"] },
    CmdSpec { name: "npm", kind: Kind::Node, args: &["--version"] },
    CmdSpec { name: "uv", kind: Kind::Python, args: &["--version"] },
    CmdSpec { name: "java", kind: Kind::Java, args: &["-version"] },
    CmdSpec { name: "go", kind: Kind::Go, args: &["version"] },
    CmdSpec { name: "cargo", kind: Kind::Rust, args: &["--version"] },
    CmdSpec { name: "dotnet", kind: Kind::Dotnet, args: &["--version"] },
    CmdSpec { name: "adb", kind: Kind::Android, args: &["version"] },
];

/// PATH 表格里“提供哪些命令”看的名字
const PROVIDES: &[&str] = &[
    "python", "pip", "py", "pymanager", "uv", "node", "npm", "npx", "pnpm", "yarn", "java", "javac", "go", "cargo", "rustc", "rustup",
    "dotnet", "adb", "flutter", "git", "gh", "winget", "code",
];

pub fn spec(name: &str) -> Option<&'static CmdSpec> {
    COMMANDS.iter().find(|c| c.name == name)
}

/// 运行 `<file> <args>` 读版本号。最多等 5 秒；不运行应用商店的占位程序和空文件。
pub fn run_version(spec: &CmdSpec, file: &Path) -> Option<String> {
    if spec.args.is_empty() || in_windows_apps(file) || std::fs::metadata(file).map(|m| m.len() == 0).unwrap_or(true) {
        return None;
    }
    let ext = file.extension()?.to_string_lossy().to_lowercase();
    if !matches!(ext.as_str(), "exe" | "cmd" | "bat") {
        return None;
    }
    let text = run_capture(file, spec.args, Duration::from_secs(5))?;
    if spec.name == "adb" {
        // 第一行是协议版本（1.0.41），工具版本在 "Version 37.0.1-..." 这一行
        if let Some(line) = text.lines().find(|l| l.trim_start().starts_with("Version ")) {
            return super::find_version(line);
        }
    }
    text.lines().find_map(super::find_version)
}

/// 运行程序，返回标准输出和标准错误。超时就结束它。
pub fn run_capture(file: &Path, args: &[&str], timeout: Duration) -> Option<String> {
    run_cmd(Command::new(file).args(args), timeout)
}

pub fn run_cmd(cmd: &mut Command, timeout: Duration) -> Option<String> {
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .ok()?;
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if start.elapsed() < timeout => std::thread::sleep(Duration::from_millis(20)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
    let out = child.wait_with_output().ok()?;
    let mut s = String::from_utf8_lossy(&out.stdout).into_owned();
    s.push('\n');
    s.push_str(&String::from_utf8_lossy(&out.stderr));
    Some(s)
}

pub fn in_windows_apps(p: &Path) -> bool {
    p.parent().is_some_and(|d| norm_key(d).ends_with(r"\microsoft\windowsapps"))
}

// ---------------------------------------------------------------- 文件 → 组件

/// 文件属于哪个组件（`owns` 里最具体的那个目录）
pub fn owner<'a>(file: &Path, inv: &'a [Inst]) -> Option<&'a Inst> {
    inv.iter()
        .filter_map(|i| i.owns.iter().filter(|o| is_within(file, o)).map(|o| (o.components().count(), i)).max_by_key(|x| x.0))
        .max_by_key(|x| x.0)
        .map(|x| x.1)
}

/// 安装管理器的全局启动器（`%LOCALAPPDATA%\Python\bin\python.exe`）旁边有 `python.exe.__target__`，写着实际运行的 python.exe
pub fn shim_target(file: &Path) -> Option<PathBuf> {
    let mut t = file.as_os_str().to_owned();
    t.push(".__target__");
    let s = std::fs::read_to_string(PathBuf::from(t)).ok()?;
    let s = s.trim().trim_start_matches('\u{feff}');
    (!s.is_empty()).then(|| PathBuf::from(s))
}

/// pip 的版本：`<prefix>\Lib\site-packages\pip-24.0.dist-info`
pub fn pip_version(prefix: &Path) -> Option<String> {
    let rd = std::fs::read_dir(prefix.join("Lib").join("site-packages")).ok()?;
    rd.flatten().find_map(|e| {
        let n = e.file_name().to_string_lossy().to_string();
        n.strip_prefix("pip-")?.strip_suffix(".dist-info").map(|v| v.to_string())
    })
}

/// 和 node.exe 放在一起的 npm 的版本
fn npm_version(file: &Path) -> Option<String> {
    let pkg = file.parent()?.join("node_modules").join("npm").join("package.json");
    let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(pkg).ok()?).ok()?;
    v.get("version")?.as_str().map(|s| s.to_string())
}

fn runtimes(inv: &[Inst]) -> impl Iterator<Item = &Inst> {
    inv.iter().filter(|i| i.is_py_runtime())
}

fn pick_by_tag<'a>(tag: &str, list: impl Iterator<Item = &'a Inst>) -> Option<&'a Inst> {
    list.filter(|i| {
        i.py.as_ref().and_then(|p| p.tag.as_deref()).is_some_and(|t| t.eq_ignore_ascii_case(tag))
            || i.version.as_deref().is_some_and(|v| super::version_matches(tag, v))
    })
    .max_by(|a, b| super::cmp_version(a.version.as_deref().unwrap_or(""), b.version.as_deref().unwrap_or("")))
}

/// 安装管理器（新版 py、应用商店目录里的 python）会选哪个 Python
pub fn manager_choice<'a>(sys: &Sys, inv: &'a [Inst]) -> Option<&'a Inst> {
    match sys.var(PY_VARS[0]) {
        Some(tag) => pick_by_tag(tag, runtimes(inv)),
        None => runtimes(inv).find(|i| i.py.as_ref().is_some_and(|p| p.pm_default)),
    }
}

/// 旧版 py 启动器会选哪个 Python：PY_PYTHON 指定的，否则是注册表里登记的最新版本
pub fn launcher_choice<'a>(sys: &Sys, inv: &'a [Inst]) -> Option<&'a Inst> {
    let registered = || runtimes(inv).filter(|i| i.py.as_ref().is_some_and(|p| p.pep514));
    match sys.var(PY_VARS[1]) {
        Some(tag) => pick_by_tag(tag, registered()),
        None => registered().max_by(|a, b| super::cmp_version(a.version.as_deref().unwrap_or(""), b.version.as_deref().unwrap_or(""))),
    }
}

/// python 类命令（python、pip、py）实际跑的是哪个 Python
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum PyVia {
    Direct,
    Manager,
    Launcher,
}

pub fn python_runtime<'a>(file: &Path, sys: &Sys, inv: &'a [Inst]) -> Option<(&'a Inst, PyVia)> {
    if let Some(t) = shim_target(file) {
        return owner(&t, inv).filter(|i| i.is_py_runtime()).map(|i| (i, PyVia::Direct));
    }
    if in_windows_apps(file) {
        let has_manager = inv.iter().any(|i| i.py.as_ref().is_some_and(|p| p.manager));
        return if has_manager { manager_choice(sys, inv).map(|i| (i, PyVia::Manager)) } else { None };
    }
    let o = owner(file, inv)?;
    if o.py.as_ref().is_some_and(|p| p.launcher) {
        return launcher_choice(sys, inv).map(|i| (i, PyVia::Launcher));
    }
    o.is_py_runtime().then_some((o, PyVia::Direct))
}

// ---------------------------------------------------------------- 解析常用命令

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Resolved {
    pub name: &'static str,
    pub file: Option<PathBuf>,
    pub scope: Option<Scope>,
    pub shadowed: Vec<PathBuf>,
    /// 前端显示的组件
    pub inst: Option<String>,
    /// python、pip、py 实际跑的 Python
    pub runtime: Option<String>,
    pub version: Option<String>,
    /// 应用商店的 python 占位程序（会打开商店）
    pub store_stub: bool,
}

pub type Probe<'a> = &'a (dyn Fn(&CmdSpec, &Path) -> Option<String> + Sync);

pub fn resolve(sys: &Sys, idx: &PathIndex, inv: &[Inst], probe: Probe) -> Vec<Resolved> {
    let mut out: Vec<(Resolved, bool)> = COMMANDS
        .iter()
        .map(|spec| {
            let hits = idx.find_all(spec.name);
            let mut r = Resolved { name: spec.name, ..Default::default() };
            let Some((scope, file)) = hits.first().cloned() else { return (r, false) };
            r.scope = Some(scope);
            r.shadowed = hits[1..].iter().map(|h| h.1.clone()).collect();
            let need_probe = describe(&mut r, spec, &file, sys, inv);
            r.file = Some(file);
            (r, need_probe)
        })
        .collect();
    let probed: Vec<Option<String>> = std::thread::scope(|s| {
        let handles: Vec<_> = out
            .iter()
            .map(|(r, need)| {
                let file = r.file.clone();
                let need = *need;
                let spec = spec(r.name).expect("COMMANDS 里的命令");
                s.spawn(move || if need { file.and_then(|f| probe(spec, &f)) } else { None })
            })
            .collect();
        handles.into_iter().map(|h| h.join().ok().flatten()).collect()
    });
    for ((r, need), v) in out.iter_mut().zip(probed) {
        if !*need {
            continue;
        }
        r.version = v.clone().or(r.version.take());
        // dotnet 这类入口不在组件目录里：版本号对上了也算它的
        if r.inst.is_none() {
            let kind = spec(r.name).map(|s| s.kind);
            if let Some(i) = inv.iter().find(|i| Some(i.kind) == kind && i.version.is_some() && i.version == v) {
                r.inst = Some(i.id.clone());
            }
        }
    }
    out.into_iter().map(|x| x.0).collect()
}

/// 填好组件和版本；返回 true 表示还要运行程序读版本
fn describe(r: &mut Resolved, spec: &CmdSpec, file: &Path, sys: &Sys, inv: &[Inst]) -> bool {
    match spec.name {
        "python" | "py" => {
            if let Some((rt, via)) = python_runtime(file, sys, inv) {
                r.runtime = Some(rt.id.clone());
                let v = rt.version.clone().unwrap_or_else(|| "未知版本".into());
                r.version = Some(match (spec.name, via) {
                    ("py", PyVia::Launcher) => format!("{v}（旧版启动器选的）"),
                    ("py", PyVia::Manager) => format!("{v}（安装管理器选的）"),
                    _ => v,
                });
                r.inst = match via {
                    PyVia::Launcher => owner(file, inv).map(|i| i.id.clone()),
                    _ => Some(rt.id.clone()),
                };
                false
            } else if in_windows_apps(file) && spec.name == "python" {
                r.store_stub = true;
                r.version = Some("应用商店占位程序（会打开商店）".into());
                false
            } else {
                r.inst = owner(file, inv).map(|i| i.id.clone());
                true
            }
        }
        "pip" => {
            let rt = shim_target(file).and_then(|t| owner(&t, inv)).or_else(|| owner(file, inv)).filter(|i| i.is_py_runtime());
            match rt {
                Some(rt) => {
                    r.runtime = Some(rt.id.clone());
                    r.inst = Some(rt.id.clone());
                    let minor = rt.minor().unwrap_or_else(|| "?".into());
                    r.version = Some(match pip_version(&rt.path) {
                        Some(v) => format!("{v}（Python {minor}）"),
                        None => format!("Python {minor} 的 pip"),
                    });
                    false
                }
                None => true,
            }
        }
        "pymanager" => {
            let o = owner(file, inv);
            r.inst = o.map(|i| i.id.clone());
            let own = o.and_then(|i| i.version.clone()).unwrap_or_else(|| "未知版本".into());
            r.version = Some(match manager_choice(sys, inv).and_then(|i| i.version.clone()) {
                Some(d) => format!("{own}（默认 {d}）"),
                None => own,
            });
            false
        }
        _ => {
            let o = owner(file, inv);
            r.inst = o.map(|i| i.id.clone());
            if spec.name == "npm" {
                r.version = npm_version(file);
                return r.version.is_none();
            }
            r.version = o.and_then(|i| i.version.clone());
            r.version.is_none()
        }
    }
}

impl Resolved {
    pub fn to_command(&self) -> EnvCommand {
        EnvCommand {
            command: self.name.to_string(),
            resolved: self.file.as_deref().map(display_path),
            version: self.version.clone(),
            install_id: self.inst.clone(),
            scope: self.scope,
            shadowed: self.shadowed.iter().map(|p| display_path(p)).collect(),
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::envs::PyInfo;

    pub fn touch(p: &Path) {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, b"x").unwrap();
    }

    pub fn sys_of(machine: &[&Path], user: &[&Path]) -> Sys {
        let e = |ps: &[&Path]| ps.iter().map(|p| Entry { raw: p.display().to_string(), dir: p.to_path_buf() }).collect();
        Sys { machine: e(machine), user: e(user), pathext: parse_pathext(DEFAULT_PATHEXT), ..Default::default() }
    }

    pub fn py(id: &str, ver: &str, prefix: &Path, info: PyInfo) -> Inst {
        Inst {
            id: id.into(),
            rule: "python",
            kind: Kind::Python,
            name: format!("Python {ver}"),
            version: Some(ver.into()),
            path: prefix.to_path_buf(),
            owns: vec![prefix.to_path_buf()],
            bins: vec![prefix.join("Scripts"), prefix.to_path_buf()],
            py: Some(info),
            ..Default::default()
        }
    }

    const NO_PROBE: Probe = &|_, _| None;

    #[test]
    fn splits_and_expands_path() {
        let es = entries(r#"%SystemRoot%\system32;;C:\A\ ; "C:\B";"C:\x;y";"";%NOPE%\x"#, |s| {
            expand_with(s, |n| (n.eq_ignore_ascii_case("systemroot")).then(|| r"C:\WINDOWS".to_string()))
        });
        let dirs: Vec<String> = es.iter().map(|e| e.dir.display().to_string()).collect();
        assert_eq!(dirs, [r"C:\WINDOWS\system32", r"C:\A\", r"C:\B", r"C:\x;y", r"%NOPE%\x"]);
        // 原文原样保留，写回时不会把 %SystemRoot% 换成展开后的路径
        assert_eq!(es[0].raw, r"%SystemRoot%\system32");
        assert_eq!(expand_with("100%", |_| None), "100%");
        assert_eq!(norm_key(Path::new(r"C:\Program Files\nodejs\")), r"c:\program files\nodejs");
    }

    #[test]
    fn resolves_in_path_order_with_pathext() {
        let t = tempfile::tempdir().unwrap();
        let (m, u1, u2) = (t.path().join("m"), t.path().join("u1"), t.path().join("u2"));
        touch(&m.join("node.exe"));
        touch(&u1.join("node.cmd"));
        touch(&u1.join("tool.bat"));
        touch(&u1.join("tool.exe"));
        touch(&u2.join("tool.exe"));
        let sys = sys_of(&[&m], &[&u1, &u2, &u1]);
        let idx = PathIndex::build(&sys, &mut DirCache::default());
        // 系统级排在用户级前面
        let node = idx.find_all("node");
        assert_eq!(node[0], (Scope::Machine, m.join("node.exe")));
        assert_eq!(node[1].1, u1.join("node.cmd"));
        // 同一个目录里按 PATHEXT 顺序：.EXE 在 .BAT 前面；重复的目录只算一次
        let tool = idx.find_all("TOOL");
        assert_eq!(tool.iter().map(|x| x.1.clone()).collect::<Vec<_>>(), [u1.join("tool.exe"), u2.join("tool.exe")]);
        assert!(idx.find_all("missing").is_empty());

        let es = idx.entries();
        assert_eq!(es.len(), 4);
        assert!(es[3].duplicate && !es[1].duplicate);
        assert_eq!(es[0].provides, ["node"]);
    }

    #[test]
    fn finds_dead_and_duplicate_user_entries() {
        let t = tempfile::tempdir().unwrap();
        let (a, b) = (t.path().join("a"), t.path().join("b"));
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        let gone = t.path().join("gone");
        let sys = sys_of(&[&a], &[&b, &gone, &a, &b]);
        let idx = PathIndex::build(&sys, &mut DirCache::default());
        let (dead, dups) = idx.user_dead_and_dups();
        assert_eq!(dead, [gone.display().to_string()]);
        assert_eq!(dups, [a.display().to_string(), b.display().to_string()]);
    }

    /// 照着用户电脑：python、pip 指向 3.11（官方安装包），py 是旧版启动器，安装管理器默认 3.14，Python\bin 的启动器指向 3.14
    pub struct PyMachine {
        pub _t: tempfile::TempDir,
        pub sys: Sys,
        pub inv: Vec<Inst>,
        pub p311: PathBuf,
        pub bin: PathBuf,
        pub apps: PathBuf,
    }

    pub fn py_machine() -> PyMachine {
        let t = tempfile::tempdir().unwrap();
        let p311 = t.path().join("Programs").join("Python311");
        let p314 = t.path().join("Python").join("pythoncore-3.14-64");
        let bin = t.path().join("Python").join("bin");
        let apps = t.path().join("Microsoft").join("WindowsApps");
        let win = t.path().join("WINDOWS");
        touch(&p311.join("python.exe"));
        touch(&p311.join("Scripts").join("pip.exe"));
        std::fs::create_dir_all(p311.join("Lib").join("site-packages").join("pip-24.0.dist-info")).unwrap();
        touch(&p314.join("python.exe"));
        touch(&p314.join("Scripts").join("pip.exe"));
        for n in ["python.exe", "pip.exe"] {
            touch(&bin.join(n));
            std::fs::write(bin.join(format!("{n}.__target__")), p314.join("python.exe").display().to_string()).unwrap();
        }
        for n in ["python.exe", "py.exe", "pymanager.exe"] {
            touch(&apps.join(n));
        }
        touch(&win.join("py.exe"));
        let sys = sys_of(&[&win], &[&p311.join("Scripts"), &p311, &apps, &bin]);
        let inv = vec![
            py("py311", "3.11.9", &p311, PyInfo { tag: Some("3.11".into()), pep514: true, ..Default::default() }),
            py("py314", "3.14.6", &p314, PyInfo { tag: Some("3.14-64".into()), managed: true, pm_default: true, pep514: true, ..Default::default() }),
            Inst {
                id: "pylauncher".into(),
                kind: Kind::Python,
                version: Some("3.11.9".into()),
                owns: vec![win.join("py.exe")],
                py: Some(PyInfo { launcher: true, ..Default::default() }),
                ..Default::default()
            },
            Inst {
                id: "pymanager".into(),
                kind: Kind::Python,
                version: Some("26.4".into()),
                owns: vec![apps.join("pymanager.exe")],
                py: Some(PyInfo { manager: true, ..Default::default() }),
                ..Default::default()
            },
        ];
        PyMachine { _t: t, sys, inv, p311, bin, apps }
    }

    #[test]
    fn maps_python_commands_to_runtimes() {
        let m = py_machine();
        let idx = PathIndex::build(&m.sys, &mut DirCache::default());
        let r = resolve(&m.sys, &idx, &m.inv, NO_PROBE);
        let get = |n: &str| r.iter().find(|x| x.name == n).unwrap().clone();

        let python = get("python");
        assert_eq!(python.file, Some(m.p311.join("python.exe")));
        assert_eq!((python.inst.as_deref(), python.version.as_deref()), (Some("py311"), Some("3.11.9")));
        assert_eq!(python.shadowed, [m.apps.join("python.exe"), m.bin.join("python.exe")]);

        let pip = get("pip");
        assert_eq!((pip.runtime.as_deref(), pip.version.as_deref()), (Some("py311"), Some("24.0（Python 3.11）")));

        // 旧版启动器没设 PY_PYTHON 时选注册表里最新的
        let py = get("py");
        assert_eq!(py.scope, Some(Scope::Machine));
        assert_eq!((py.inst.as_deref(), py.runtime.as_deref()), (Some("pylauncher"), Some("py314")));
        assert_eq!(py.version.as_deref(), Some("3.14.6（旧版启动器选的）"));

        let pm = get("pymanager");
        assert_eq!(pm.version.as_deref(), Some("26.4（默认 3.14.6）"));
        assert!(get("node").file.is_none());
    }

    #[test]
    fn python_vars_change_the_choice() {
        let m = py_machine();
        let sys = m.sys.with_changes(&m.sys.user_raw(), &[("PY_PYTHON".into(), Some("3.11".into())), ("PYTHON_MANAGER_DEFAULT".into(), Some("3.11".into()))]);
        assert_eq!(launcher_choice(&sys, &m.inv).map(|i| i.id.as_str()), Some("py311"));
        assert_eq!(manager_choice(&sys, &m.inv).map(|i| i.id.as_str()), Some("py311"));
        assert_eq!(manager_choice(&m.sys, &m.inv).map(|i| i.id.as_str()), Some("py314"));
    }

    #[test]
    fn shim_and_store_stub() {
        let m = py_machine();
        // Python\bin 排到最前面：python、pip 都走启动器，指向 3.14
        let sys = m.sys.with_changes(&[m.bin.display().to_string(), m.p311.display().to_string()], &[]);
        let idx = PathIndex::build(&sys, &mut DirCache::default());
        let r = resolve(&sys, &idx, &m.inv, NO_PROBE);
        assert_eq!(r[0].runtime.as_deref(), Some("py314"));
        assert_eq!(r[1].runtime.as_deref(), Some("py314"));

        // 没有安装管理器时，应用商店目录里的 python 是占位程序
        let inv: Vec<Inst> = m.inv.iter().filter(|i| i.id != "pymanager").cloned().collect();
        let sys = m.sys.with_changes(&[m.apps.display().to_string()], &[]);
        let idx = PathIndex::build(&sys, &mut DirCache::default());
        let r = resolve(&sys, &idx, &inv, NO_PROBE);
        assert!(r[0].store_stub && r[0].inst.is_none());
    }

    #[test]
    #[ignore = "读本机注册表和 PATH，手动运行：cargo test --lib real_path -- --ignored --nocapture"]
    fn real_path() {
        let sys = Sys::read();
        println!("PATHEXT {:?}\nvars user {:?} machine {:?}", sys.pathext, sys.user_vars, sys.machine_vars);
        let idx = PathIndex::build(&sys, &mut DirCache::default());
        for e in idx.entries() {
            println!("{:?} {} exists={} dup={} {:?}", e.scope, e.path, e.exists, e.duplicate, e.provides);
        }
        for r in resolve(&sys, &idx, &[], &run_version) {
            println!("{:<9} {:?} {:?} stub={} shadowed={:?}", r.name, r.file, r.version, r.store_stub, r.shadowed);
        }
    }

    #[test]
    fn probes_only_unknown_commands() {
        let t = tempfile::tempdir().unwrap();
        let d = t.path().join("dotnet");
        touch(&d.join("dotnet.exe"));
        touch(&d.join("uv.exe"));
        let sys = sys_of(&[&d], &[]);
        let inv = vec![Inst { id: "sdk9".into(), kind: Kind::Dotnet, version: Some("9.0.317".into()), ..Default::default() }];
        let probe: Probe = &|s, _| match s.name {
            "dotnet" => Some("9.0.317".into()),
            "uv" => Some("0.12.9".into()),
            _ => panic!("不该运行 {}", s.name),
        };
        let idx = PathIndex::build(&sys, &mut DirCache::default());
        let r = resolve(&sys, &idx, &inv, probe);
        let get = |n: &str| r.iter().find(|x| x.name == n).unwrap().clone();
        assert_eq!(get("dotnet").inst.as_deref(), Some("sdk9"));
        assert_eq!((get("uv").inst, get("uv").version.as_deref()), (None, Some("0.12.9")));
    }
}
