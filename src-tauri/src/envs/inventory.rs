//! 已安装清单：注册表卸载项（只认规则表里的名字）、Python 安装管理器、PEP 514、常见安装位置，
//! 以及 PATH 里找得到但前面都没认出来的程序。每个字段都来自文件、注册表或命令输出；读不到的留空。

use std::collections::{BTreeSet, HashMap};
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use super::pathenv::{self, norm_key, DirCache, PathIndex, Sys, MACHINE_ENV};
use super::win::{self, Hive};
use super::{cmp_version, find_version, version_key, Inst, Kind, PyInfo, Route};
use crate::util::is_within;

const UNINSTALL: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall";
const STORE_PACKAGES: &str = r"Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\Repository\Packages";
const WEBVIEW2_CLIENT: &str = r"SOFTWARE\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}";
pub const VS_INSTALLER: &str = r"C:\Program Files (x86)\Microsoft Visual Studio\Installer\setup.exe";

/// 注册表里的一个卸载项
#[derive(Clone, Debug)]
pub struct RegEntry {
    pub hive: Hive,
    pub key: String,
    pub name: String,
    pub version: Option<String>,
    pub location: Option<PathBuf>,
    pub uninstall: Option<String>,
    pub size_kb: Option<u32>,
}

impl RegEntry {
    pub fn route(&self) -> Option<Route> {
        Some(Route::Uninstaller { command: self.uninstall.clone()?, machine: self.hive != Hive::User, wow32: self.hive == Hive::Machine32, key: self.key.clone() })
    }
}

/// 卸载项还在不在（卸载程序结束后用来判断卸载完没有）
pub fn uninstall_key_exists(machine: bool, wow32: bool, key: &str) -> bool {
    let hive = match (machine, wow32) {
        (false, _) => Hive::User,
        (true, false) => Hive::Machine,
        (true, true) => Hive::Machine32,
    };
    win::key_exists(hive, key)
}

pub fn read_uninstall() -> Vec<RegEntry> {
    let mut out = Vec::new();
    for hive in [Hive::Machine, Hive::Machine32, Hive::User] {
        for sub in win::subkeys(hive, UNINSTALL) {
            let key = format!(r"{UNINSTALL}\{sub}");
            let Some(name) = win::get_string(hive, &key, "DisplayName") else { continue };
            if win::get_dword(hive, &key, "SystemComponent") == Some(1) || win::get_string(hive, &key, "ParentKeyName").is_some() {
                continue;
            }
            out.push(RegEntry {
                hive,
                name: name.trim().to_string(),
                version: win::get_string(hive, &key, "DisplayVersion"),
                location: win::get_string(hive, &key, "InstallLocation").map(|s| PathBuf::from(s.trim().trim_matches('"'))).filter(|p| !p.as_os_str().is_empty()),
                uninstall: win::get_string(hive, &key, "UninstallString"),
                size_kb: win::get_dword(hive, &key, "EstimatedSize"),
                key,
            });
        }
    }
    out
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Class {
    /// 官方安装包装的 Python（“Python 3.11.9 (64-bit)”）
    PythonInstaller,
    /// 安装管理器登记的卸载项，Python 本身从 pymanager 的清单里取
    PythonManaged,
    PythonLauncher,
    Node,
    Java,
    Go,
    DotnetSdk { vs: bool },
    AndroidStudio,
    VcRedist,
    VisualStudio,
    BuildTools,
    WinSdk,
}

/// 规则表：卸载项的名字 → 哪一类。不在表里的不收。
pub fn classify(name: &str, uninstall: Option<&str>) -> Option<Class> {
    let n = name.to_lowercase();
    let un = uninstall.unwrap_or("").to_lowercase();
    if let Some(rest) = n.strip_prefix("python ") {
        if let Some(v) = find_version(rest).filter(|v| rest.starts_with(v.as_str())) {
            if un.contains("pymanager") || un.contains("windowsapps") {
                return Some(Class::PythonManaged);
            }
            // 只认“Python 3.11.9 (64-bit)”；安装包带的“Core Interpreter”等子项不算
            let tail = &rest[v.len()..];
            return (tail == " (64-bit)" || tail == " (32-bit)").then_some(Class::PythonInstaller);
        }
    }
    if n == "python launcher" {
        return Some(Class::PythonLauncher);
    }
    if n == "node.js" || n.starts_with("node.js ") {
        return Some(Class::Node);
    }
    if n.starts_with("go programming language") {
        return Some(Class::Go);
    }
    if n.starts_with("microsoft .net sdk ") {
        return Some(Class::DotnetSdk { vs: n.contains("from visual studio") });
    }
    if n == "android studio" {
        return Some(Class::AndroidStudio);
    }
    if n.starts_with("microsoft visual c++") && n.contains("redistributable") {
        return Some(Class::VcRedist);
    }
    if n.starts_with("visual studio build tools") || n.starts_with("visual studio 生成工具") {
        return Some(Class::BuildTools);
    }
    if n.starts_with("visual studio ") && ["community", "professional", "enterprise"].iter().any(|e| n.contains(e)) {
        return Some(Class::VisualStudio);
    }
    if n.starts_with("windows software development kit") {
        return Some(Class::WinSdk);
    }
    let java = ["java(tm) se development kit", "java se development kit", "openjdk", "temurin", "corretto", "zulu", "liberica", "graalvm", " jdk"];
    if (java.iter().any(|k| n.contains(k)) || (n.starts_with("java ") && n.contains("update"))) && !n.contains("updater") {
        return Some(Class::Java);
    }
    None
}

/// Python 安装包的 MSI 版本号 3.11.9150.0 → 3.11.9（第三段是 micro × 1000 + 发布级别）
pub fn py_msi_version(v: &str) -> String {
    let k = version_key(v);
    if k.len() >= 3 && k[2] >= 1000 {
        format!("{}.{}.{}", k[0], k[1], k[2] / 1000)
    } else {
        v.to_string()
    }
}

/// VC++ 运行库名字里的年份范围；v14 是 2015–2022 那一代
pub fn vcredist_years(names: &[String]) -> Option<(u32, u32)> {
    let mut years = BTreeSet::new();
    for n in names {
        let b = n.as_bytes();
        for i in 0..b.len().saturating_sub(3) {
            let w = &n[i..i + 4];
            let edge = |j: usize| j >= b.len() || !b[j].is_ascii_digit();
            if w.bytes().all(|c| c.is_ascii_digit()) && (i == 0 || edge(i - 1)) && edge(i + 4) {
                if let Ok(y) = w.parse::<u32>() {
                    if (2005..=2035).contains(&y) {
                        years.insert(y);
                    }
                }
            }
        }
        if n.to_lowercase().contains("v14") {
            years.insert(2022);
        }
    }
    Some((*years.first()?, *years.last()?))
}

/// 卸载命令里的程序路径（可能带引号，也可能是没加引号、带空格的路径）
pub fn program_of(cmd: &str) -> Option<PathBuf> {
    let s = cmd.trim();
    if let Some(rest) = s.strip_prefix('"') {
        return rest.split('"').next().map(PathBuf::from);
    }
    let lower = s.to_lowercase();
    match lower.find(".exe") {
        Some(i) => Some(PathBuf::from(&s[..i + 4])),
        None => s.split_whitespace().next().map(PathBuf::from),
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PmEntry {
    pub prefix: PathBuf,
    pub version: Option<String>,
    pub tag: Option<String>,
    pub managed: bool,
    pub default: bool,
}

/// `pymanager list -f json` 的输出（前后可能夹着别的文字）
pub fn parse_pymanager(text: &str) -> Vec<PmEntry> {
    let Some(start) = text.find('{') else { return vec![] };
    let Some(Ok(v)) = serde_json::Deserializer::from_str(&text[start..]).into_iter::<serde_json::Value>().next() else { return vec![] };
    let Some(arr) = v.get("versions").and_then(|x| x.as_array()) else { return vec![] };
    arr.iter()
        .filter_map(|e| {
            let s = |k: &str| e.get(k).and_then(|x| x.as_str()).map(String::from);
            let truthy = |k: &str| e.get(k).is_some_and(|x| x.as_bool().unwrap_or(false) || x.as_i64().unwrap_or(0) != 0);
            Some(PmEntry { prefix: PathBuf::from(s("prefix")?), version: s("sort-version"), tag: s("tag"), managed: !truthy("unmanaged"), default: truthy("default") })
        })
        .collect()
}

#[derive(Clone, Debug)]
struct Pep514 {
    company: String,
    tag: String,
    prefix: PathBuf,
    version: Option<String>,
}

fn read_pep514() -> Vec<Pep514> {
    let mut out = Vec::new();
    for hive in [Hive::User, Hive::Machine, Hive::Machine32] {
        for company in win::subkeys(hive, r"Software\Python") {
            if company.eq_ignore_ascii_case("PyLauncher") {
                continue;
            }
            let ck = format!(r"Software\Python\{company}");
            for tag in win::subkeys(hive, &ck) {
                let tk = format!(r"{ck}\{tag}");
                let Some(prefix) = win::get_string(hive, &format!(r"{tk}\InstallPath"), "") else { continue };
                let version = win::get_string(hive, &tk, "Version").or_else(|| win::get_string(hive, &tk, "SysVersion"));
                out.push(Pep514 { company: company.clone(), tag, prefix: PathBuf::from(prefix.trim()), version });
            }
        }
    }
    out
}

/// 应用商店装的程序：版本号和安装目录（注册表里的包名，例如 PythonSoftwareFoundation.PythonManager_26.4.240.0_x64__...）
fn store_package(prefix: &str) -> Option<(String, PathBuf)> {
    win::subkeys(Hive::User, STORE_PACKAGES)
        .into_iter()
        .filter(|k| k.starts_with(prefix))
        .filter_map(|k| {
            let ver = k[prefix.len()..].split('_').next()?.to_string();
            let root = win::get_string(Hive::User, &format!(r"{STORE_PACKAGES}\{k}"), "PackageRootFolder")?;
            Some((ver, PathBuf::from(root)))
        })
        .max_by(|a, b| cmp_version(&a.0, &b.0))
}

/// 环境变量：用户级、系统级、本进程
pub(crate) fn env_var(name: &str) -> Option<String> {
    win::get_string(Hive::User, "Environment", name)
        .or_else(|| win::get_string(Hive::Machine, MACHINE_ENV, name))
        .or_else(|| std::env::var(name).ok())
        .map(|v| pathenv::expand_env(&v))
        .filter(|v| !v.is_empty())
}

fn env_dir(name: &str) -> PathBuf {
    std::env::var(name).map(PathBuf::from).unwrap_or_default()
}

pub(crate) fn is_reparse(meta: &std::fs::Metadata) -> bool {
    meta.file_attributes() & 0x400 != 0
}

fn file_size(p: &Path) -> u64 {
    std::fs::metadata(p).map(|m| m.len()).unwrap_or(0)
}

/// 版本号的前两段，例如 26.4.240.0 → 26.4
fn short2(v: &str) -> String {
    v.split('.').take(2).collect::<Vec<_>>().join(".")
}

/// JDK / JBR 目录里 release 文件的 JAVA_VERSION
fn java_release_version(home: &Path) -> Option<String> {
    let text = std::fs::read_to_string(home.join("release")).ok()?;
    text.lines().find_map(|l| l.strip_prefix("JAVA_VERSION=")).map(|v| v.trim().trim_matches('"').to_string())
}

/// 随哪个软件附带：路径里常见根目录（用户目录、Program Files 等）之后的第一个文件夹名
pub fn host_of_with(dir: &Path, roots: &[PathBuf]) -> Option<String> {
    let skip = match roots.iter().filter(|r| is_within(dir, r)).max_by_key(|r| r.components().count()) {
        Some(r) => r.components().count(),
        None => 2,
    };
    const GENERIC: [&str; 6] = ["programs", "microsoft", "bin", "tools", "apps", "common files"];
    const RUNTIME: [&str; 8] = ["node", "python", "java", "jdk", "jre", "openjdk", "go", "golang"];
    let name = dir
        .components()
        .skip(skip)
        .map(|c| c.as_os_str().to_string_lossy().to_string())
        .find(|n| !GENERIC.contains(&n.to_lowercase().as_str()))?;
    let lower = name.to_lowercase();
    (!RUNTIME.iter().any(|r| lower.starts_with(r))).then_some(name)
}

fn host_of(dir: &Path) -> Option<String> {
    let roots: Vec<PathBuf> = ["LOCALAPPDATA", "APPDATA", "ProgramFiles", "ProgramFiles(x86)", "USERPROFILE"]
        .iter()
        .filter_map(|v| std::env::var(v).ok())
        .map(PathBuf::from)
        .collect();
    host_of_with(dir, &roots)
}

// ---------------------------------------------------------------- 收集

pub fn collect(sys: &Sys) -> Vec<Inst> {
    let local = env_dir("LOCALAPPDATA");
    let windir = std::env::var("SystemRoot").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from(r"C:\WINDOWS"));
    let reg = read_uninstall();
    let classified: Vec<(Class, &RegEntry)> = reg.iter().filter_map(|e| classify(&e.name, e.uninstall.as_deref()).map(|c| (c, e))).collect();
    let of = |pred: &dyn Fn(Class) -> bool| classified.iter().filter(|x| pred(x.0)).map(|x| x.1).collect::<Vec<_>>();

    let pm_alias = local.join(r"Microsoft\WindowsApps\pymanager.exe");
    let cargo_home = env_var("CARGO_HOME").map(PathBuf::from).unwrap_or_else(|| env_dir("USERPROFILE").join(".cargo"));
    let (pm_list, rust_ver) = std::thread::scope(|s| {
        let pm = s.spawn(|| {
            if pm_alias.symlink_metadata().is_err() {
                return Vec::new();
            }
            let out = pathenv::run_cmd(Command::new(&pm_alias).args(["list", "-f", "json"]).env_remove("PYTHON_MANAGER_DEFAULT"), Duration::from_secs(20));
            out.map(|t| parse_pymanager(&t)).unwrap_or_default()
        });
        let rust = s.spawn(|| {
            let rustc = cargo_home.join("bin").join("rustc.exe");
            rustc.exists().then(|| pathenv::run_capture(&rustc, &["--version"], Duration::from_secs(10))).flatten().and_then(|t| find_version(&t))
        });
        (pm.join().unwrap_or_default(), rust.join().ok().flatten())
    });

    let mut out = Vec::new();
    python(&mut out, &pm_list, &of(&|c| c == Class::PythonInstaller), of(&|c| c == Class::PythonLauncher).first().copied(), &local, &windir, &pm_alias);
    node(&mut out, &of(&|c| c == Class::Node));
    java(&mut out, &of(&|c| c == Class::Java));
    go(&mut out, of(&|c| c == Class::Go).first().copied());
    rust(&mut out, &cargo_home, rust_ver);
    dotnet(&mut out, &of(&|c| matches!(c, Class::DotnetSdk { .. })));
    android(&mut out, &of(&|c| c == Class::AndroidStudio), &local);
    system(&mut out, &of(&|c| c == Class::VcRedist), &of(&|c| c == Class::VisualStudio), &of(&|c| c == Class::BuildTools), &of(&|c| c == Class::WinSdk), &windir);
    found_in_path(&mut out, sys);
    finish(out)
}

fn py_runtime(prefix: &Path, version: Option<String>) -> Inst {
    let version = version.filter(|v| !v.is_empty());
    let store = norm_key(prefix).contains(r"\windowsapps\");
    Inst {
        rule: "python",
        kind: Kind::Python,
        name: format!("Python {}", version.as_deref().unwrap_or("（版本未知）")),
        version,
        path: prefix.to_path_buf(),
        source: if store { "应用商店" } else { "未知来源" }.into(),
        sizes: vec![prefix.to_path_buf()],
        owns: vec![prefix.to_path_buf()],
        bins: vec![prefix.join("Scripts"), prefix.to_path_buf()],
        py: Some(PyInfo::default()),
        ..Default::default()
    }
}

fn python(out: &mut Vec<Inst>, pm: &[PmEntry], installers: &[&RegEntry], launcher: Option<&RegEntry>, local: &Path, windir: &Path, pm_alias: &Path) {
    let mut rts: Vec<Inst> = Vec::new();
    let pos = |rts: &[Inst], p: &Path| rts.iter().position(|i| norm_key(&i.path) == norm_key(p));
    for e in pm.iter().filter(|e| e.prefix.is_dir()) {
        let mut i = py_runtime(&e.prefix, e.version.clone());
        let info = i.py.get_or_insert_with(PyInfo::default);
        info.tag = e.tag.clone();
        info.managed = e.managed;
        info.pm_default = e.default;
        if e.managed {
            i.source = "Python 安装管理器".into();
            i.uninstall = e.tag.clone().map(|tag| Route::Pymanager { tag });
        }
        rts.push(i);
    }
    for p in read_pep514() {
        match pos(&rts, &p.prefix) {
            Some(k) => {
                let i = &mut rts[k];
                i.py.get_or_insert_with(PyInfo::default).pep514 = true;
                if i.version.is_none() {
                    i.version = p.version.clone();
                }
            }
            None if p.prefix.join("python.exe").exists() => {
                let mut i = py_runtime(&p.prefix, p.version.clone().or_else(|| Some(p.tag.clone())));
                let info = i.py.get_or_insert_with(PyInfo::default);
                info.pep514 = true;
                info.tag = Some(p.tag.clone());
                if !p.company.eq_ignore_ascii_case("PythonCore") {
                    i.source = p.company.clone();
                }
                rts.push(i);
            }
            None => {}
        }
    }
    for i in rts.iter_mut().filter(|i| i.uninstall.is_none()) {
        let v = i.version.clone().unwrap_or_default();
        if let Some(e) = installers.iter().find(|e| find_version(&e.name).as_deref() == Some(v.as_str())) {
            i.source = "官方安装包".into();
            i.uninstall = e.route();
        }
    }
    // uv 下载的 Python；cpython-3.13-... 这种是指向具体版本的目录联接，跳过
    let roaming = env_dir("APPDATA");
    if let Ok(rd) = std::fs::read_dir(roaming.join("uv").join("python")) {
        for d in rd.flatten() {
            let p = d.path();
            let Ok(meta) = p.symlink_metadata() else { continue };
            let name = d.file_name().to_string_lossy().to_string();
            if !meta.is_dir() || is_reparse(&meta) || !name.starts_with("cpython-") || !p.join("python.exe").exists() || pos(&rts, &p).is_some() {
                continue;
            }
            let mut i = py_runtime(&p, find_version(&name));
            i.rule = "python-uv";
            i.source = "uv".into();
            i.bins = vec![p.clone()];
            rts.push(i);
        }
    }
    rts.sort_by(|a, b| cmp_version(b.version.as_deref().unwrap_or(""), a.version.as_deref().unwrap_or("")));
    out.extend(rts);

    let exe = match launcher {
        Some(e) if e.hive == Hive::User => local.join(r"Programs\Python\Launcher\py.exe"),
        _ => windir.join("py.exe"),
    };
    if exe.exists() {
        let version = launcher.and_then(|e| e.version.as_deref()).map(py_msi_version).or_else(|| win::file_version(&exe));
        let pyw = exe.with_file_name("pyw.exe");
        out.push(Inst {
            id: "pylauncher".into(),
            rule: "pylauncher",
            kind: Kind::Python,
            name: "Python 启动器（旧版）".into(),
            source: match &version {
                Some(v) => format!("随 Python {v} 安装包"),
                None => "未知来源".into(),
            },
            version,
            bytes: Some(file_size(&exe) + file_size(&pyw)),
            owns: vec![exe.clone(), pyw],
            path: exe,
            uninstall: launcher.and_then(|e| e.route()),
            py: Some(PyInfo { launcher: true, ..Default::default() }),
            ..Default::default()
        });
    }

    if pm_alias.symlink_metadata().is_ok() {
        let pkg = store_package("PythonSoftwareFoundation.PythonManager_");
        let version = pkg.as_ref().map(|p| short2(&p.0)).or_else(|| {
            pathenv::run_capture(pm_alias, &["help"], Duration::from_secs(10)).and_then(|t| t.lines().next().and_then(find_version))
        });
        out.push(Inst {
            id: "pymanager".into(),
            rule: "pymanager",
            kind: Kind::Python,
            name: match &version {
                Some(v) => format!("Python 安装管理器 {v}"),
                None => "Python 安装管理器".into(),
            },
            version,
            path: pkg.as_ref().map(|p| p.1.clone()).unwrap_or_else(|| pm_alias.to_path_buf()),
            source: "应用商店".into(),
            sizes: pkg.map(|p| vec![p.1]).unwrap_or_default(),
            owns: vec![pm_alias.to_path_buf(), pm_alias.with_file_name("pywmanager.exe")],
            py: Some(PyInfo { manager: true, ..Default::default() }),
            ..Default::default()
        });
    }
}

fn node(out: &mut Vec<Inst>, entries: &[&RegEntry]) {
    for e in entries {
        let dir = e
            .location
            .clone()
            .filter(|p| p.join("node.exe").exists())
            .or_else(|| win::get_string(Hive::Machine, r"SOFTWARE\Node.js", "InstallPath").map(PathBuf::from))
            .unwrap_or_else(|| PathBuf::from(r"C:\Program Files\nodejs"));
        if !dir.join("node.exe").exists() || out.iter().any(|i| norm_key(&i.path) == norm_key(&dir)) {
            continue;
        }
        out.push(Inst {
            rule: "node",
            kind: Kind::Node,
            name: format!("Node.js {}", e.version.as_deref().unwrap_or("")).trim().to_string(),
            version: e.version.clone(),
            source: "官方安装包".into(),
            sizes: vec![dir.clone()],
            owns: vec![dir.clone()],
            bins: vec![dir.clone()],
            path: dir,
            uninstall: e.route(),
            ..Default::default()
        });
    }
}

fn java(out: &mut Vec<Inst>, entries: &[&RegEntry]) {
    let jdk = |home: PathBuf, name: String, version: Option<String>, source: &str, uninstall: Option<Route>| Inst {
        rule: "java",
        kind: Kind::Java,
        name,
        version,
        source: source.into(),
        sizes: vec![home.clone()],
        owns: vec![home.clone()],
        bins: vec![home.join("bin")],
        path: home,
        uninstall,
        ..Default::default()
    };
    for e in entries {
        let Some(home) = e.location.clone().filter(|p| p.join("bin").join("java.exe").exists()) else { continue };
        let version = java_release_version(&home).or_else(|| e.version.clone());
        out.push(jdk(home, e.name.clone(), version, "安装包", e.route()));
    }
    if let Some(home) = env_var("JAVA_HOME").map(PathBuf::from).filter(|h| h.join("bin").join("java.exe").exists()) {
        if !out.iter().any(|i| is_within(&home, &i.path)) {
            let version = java_release_version(&home);
            let name = format!("Java {}", version.as_deref().unwrap_or("")).trim().to_string();
            out.push(jdk(home, name, version, "JAVA_HOME 指向的目录", None));
        }
    }
}

fn go(out: &mut Vec<Inst>, entry: Option<&RegEntry>) {
    let root = entry
        .and_then(|e| e.location.clone())
        .filter(|r| r.join("bin").join("go.exe").exists())
        .or_else(|| Some(PathBuf::from(r"C:\Program Files\Go")).filter(|r| r.join("bin").join("go.exe").exists()));
    let Some(root) = root else { return };
    let version = entry
        .and_then(|e| find_version(&e.name))
        .or_else(|| std::fs::read_to_string(root.join("VERSION")).ok().and_then(|t| t.lines().next().and_then(find_version)));
    out.push(Inst {
        id: "go".into(),
        rule: "go",
        kind: Kind::Go,
        name: format!("Go {}", version.as_deref().unwrap_or("")).trim().to_string(),
        version,
        source: if entry.is_some() { "官方安装包" } else { "未知来源" }.into(),
        sizes: vec![root.clone()],
        owns: vec![root.clone()],
        bins: vec![root.join("bin")],
        path: root,
        uninstall: entry.and_then(|e| e.route()),
        ..Default::default()
    });
}

fn rust(out: &mut Vec<Inst>, cargo_home: &Path, version: Option<String>) {
    let bin = cargo_home.join("bin");
    let rustup = bin.join("rustup.exe");
    if !bin.join("cargo.exe").exists() && !rustup.exists() {
        return;
    }
    let rustup_home = env_var("RUSTUP_HOME").map(PathBuf::from).unwrap_or_else(|| env_dir("USERPROFILE").join(".rustup"));
    let path = if rustup_home.is_dir() { rustup_home.clone() } else { cargo_home.to_path_buf() };
    out.push(Inst {
        id: "rust".into(),
        rule: "rust",
        kind: Kind::Rust,
        name: format!("Rust {}", version.as_deref().unwrap_or("")).trim().to_string(),
        version,
        source: if rustup.exists() { "rustup" } else { "未知来源" }.into(),
        sizes: vec![path.clone()],
        owns: vec![bin.clone(), rustup_home],
        bins: vec![bin],
        path,
        uninstall: rustup.exists().then_some(Route::Rustup),
        ..Default::default()
    });
}

fn dotnet(out: &mut Vec<Inst>, sdk_entries: &[&RegEntry]) {
    let key = r"SOFTWARE\dotnet\Setup\InstalledVersions\x64";
    let root = win::get_string(Hive::Machine32, key, "InstallLocation")
        .or_else(|| win::get_string(Hive::Machine, key, "InstallLocation"))
        .map(PathBuf::from)
        .filter(|p| p.is_dir())
        .unwrap_or_else(|| PathBuf::from(r"C:\Program Files\dotnet"));
    let vs = Path::new(VS_INSTALLER).exists();
    let mut sdks: Vec<(String, PathBuf)> = std::fs::read_dir(root.join("sdk"))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|d| d.path().join("dotnet.dll").exists())
        .map(|d| (d.file_name().to_string_lossy().to_string(), d.path()))
        .collect();
    sdks.sort_by(|a, b| cmp_version(&b.0, &a.0));
    for (ver, dir) in sdks {
        let entry = sdk_entries.iter().find(|e| find_version(&e.name).as_deref() == Some(ver.as_str()));
        let from_vs = entry.is_some_and(|e| e.name.to_lowercase().contains("from visual studio"));
        out.push(Inst {
            rule: "dotnet-sdk",
            kind: Kind::Dotnet,
            name: format!(".NET SDK {ver}"),
            version: Some(ver),
            source: if from_vs {
                "Visual Studio"
            } else if entry.is_some() {
                "官方安装包"
            } else {
                "未知来源"
            }
            .into(),
            sizes: vec![dir.clone()],
            owns: vec![dir.clone()],
            path: dir,
            uninstall: if from_vs && vs { Some(Route::VsInstaller) } else { entry.and_then(|e| e.route()) },
            ..Default::default()
        });
    }

    let shared = root.join("shared");
    let mut count = 0u32;
    let mut majors: Vec<String> = Vec::new();
    for fw in std::fs::read_dir(&shared).into_iter().flatten().flatten() {
        for v in std::fs::read_dir(fw.path()).into_iter().flatten().flatten() {
            count += 1;
            let m = short2(&v.file_name().to_string_lossy());
            if !majors.contains(&m) {
                majors.push(m);
            }
        }
    }
    if count > 0 {
        majors.sort_by(|a, b| cmp_version(a, b));
        out.push(Inst {
            id: "dotnet-rt".into(),
            rule: "dotnet-rt",
            kind: Kind::Dotnet,
            name: format!(".NET 运行库 {}", majors.join(" / ")),
            source: "随各种软件安装".into(),
            count: Some(count),
            sizes: vec![shared.clone()],
            path: shared,
            ..Default::default()
        });
    }

    const MOBILE: [&str; 6] = ["microsoft.android", "microsoft.ios", "microsoft.maccatalyst", "microsoft.maui", "microsoft.tvos", "microsoft.macos"];
    let packs: Vec<PathBuf> = std::fs::read_dir(root.join("packs"))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|d| MOBILE.iter().any(|m| d.file_name().to_string_lossy().to_lowercase().starts_with(m)))
        .map(|d| d.path())
        .collect();
    if !packs.is_empty() {
        out.push(Inst {
            id: "dotnet-workloads".into(),
            rule: "dotnet-workloads",
            kind: Kind::Android,
            name: ".NET MAUI / 移动开发工作负载".into(),
            source: if vs { "Visual Studio" } else { "dotnet workload" }.into(),
            count: Some(packs.len() as u32),
            path: root.join("packs"),
            sizes: packs,
            uninstall: vs.then_some(Route::VsInstaller),
            ..Default::default()
        });
    }
}

fn android(out: &mut Vec<Inst>, studios: &[&RegEntry], local: &Path) {
    let mut has_studio = false;
    for e in studios {
        let dir = e
            .location
            .clone()
            .filter(|p| p.is_dir())
            .or_else(|| e.uninstall.as_deref().and_then(program_of).and_then(|p| p.parent().map(|d| d.to_path_buf())))
            .filter(|p| p.is_dir());
        let Some(dir) = dir else { continue };
        has_studio = true;
        let jbr = dir.join("jbr");
        let jbr_ver = java_release_version(&jbr);
        out.push(Inst {
            rule: "android-studio",
            kind: Kind::Android,
            name: format!("Android Studio {}", e.version.as_deref().unwrap_or("")).trim().to_string(),
            version: e.version.clone(),
            source: "官方安装包".into(),
            sizes: vec![dir.clone()],
            size_skip: if jbr_ver.is_some() { vec![jbr.clone()] } else { vec![] },
            owns: vec![dir.clone()],
            path: dir.clone(),
            uninstall: e.route(),
            ..Default::default()
        });
        if let Some(v) = jbr_ver {
            let major = v.split('.').next().unwrap_or(&v).to_string();
            out.push(Inst {
                rule: "jbr",
                kind: Kind::Java,
                name: format!("Java {major}（Android Studio 自带）"),
                version: Some(v),
                source: "随 Android Studio 附带".into(),
                host: Some("Android Studio".into()),
                sizes: vec![jbr.clone()],
                owns: vec![jbr.clone()],
                bins: vec![jbr.join("bin")],
                path: jbr,
                ..Default::default()
            });
        }
    }
    let from_env = env_var("ANDROID_HOME").or_else(|| env_var("ANDROID_SDK_ROOT")).map(PathBuf::from).filter(|p| p.is_dir());
    let sdk = from_env.clone().or_else(|| Some(local.join(r"Android\Sdk")).filter(|p| p.is_dir()));
    if let Some(sdk) = sdk {
        out.push(Inst {
            id: "android-sdk".into(),
            rule: "android-sdk",
            kind: Kind::Android,
            name: "Android SDK".into(),
            source: if from_env.is_some() {
                "ANDROID_HOME 指向的目录"
            } else if has_studio {
                "Android Studio"
            } else {
                "未知来源"
            }
            .into(),
            sizes: vec![sdk.clone()],
            owns: vec![sdk.clone()],
            bins: vec![sdk.join("platform-tools")],
            path: sdk,
            ..Default::default()
        });
    }
    let uwp = PathBuf::from(r"C:\Program Files (x86)\Microsoft SDKs\UWPNuGetPackages");
    if uwp.is_dir() {
        out.push(Inst {
            id: "netnative".into(),
            rule: "netnative",
            kind: Kind::Android,
            name: ".NET Native / UWP 编译工具".into(),
            source: "Visual Studio".into(),
            sizes: vec![uwp.clone()],
            path: uwp,
            uninstall: Path::new(VS_INSTALLER).exists().then_some(Route::VsInstaller),
            ..Default::default()
        });
    }
}

fn system(out: &mut Vec<Inst>, vcr: &[&RegEntry], vs: &[&RegEntry], bt: &[&RegEntry], sdks: &[&RegEntry], windir: &Path) {
    if !vcr.is_empty() {
        let names: Vec<String> = vcr.iter().map(|e| e.name.clone()).collect();
        let kb: u64 = vcr.iter().filter_map(|e| e.size_kb).map(u64::from).sum();
        out.push(Inst {
            id: "vcredist".into(),
            rule: "vcredist",
            kind: Kind::System,
            name: match vcredist_years(&names) {
                Some((a, b)) if a != b => format!("Microsoft Visual C++ 运行库 {a}–{b}"),
                Some((a, _)) => format!("Microsoft Visual C++ 运行库 {a}"),
                None => "Microsoft Visual C++ 运行库".into(),
            },
            source: "随各种软件安装".into(),
            count: Some(vcr.len() as u32),
            bytes: Some(kb * 1024),
            path: windir.join("System32"),
            ..Default::default()
        });
    }
    for (rule, list) in [("vs", vs), ("buildtools", bt)] {
        for e in list {
            let Some(dir) = e.location.clone().filter(|p| p.is_dir()) else { continue };
            out.push(Inst {
                rule,
                kind: Kind::System,
                name: e.name.clone(),
                version: e.version.clone(),
                source: "Visual Studio Installer".into(),
                sizes: vec![dir.clone()],
                owns: vec![dir.clone()],
                path: dir,
                uninstall: Some(Route::VsInstaller),
                ..Default::default()
            });
        }
    }
    let kits = win::get_string(Hive::Machine32, r"SOFTWARE\Microsoft\Windows Kits\Installed Roots", "KitsRoot10")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Program Files (x86)\Windows Kits\10"));
    for e in sdks {
        let Some(full) = find_version(&e.name) else { continue };
        let v3 = full.split('.').take(3).collect::<Vec<_>>().join(".");
        let dirs: Vec<PathBuf> = ["Include", "Lib", "bin", "Source"].iter().map(|d| kits.join(d).join(format!("{v3}.0"))).filter(|p| p.is_dir()).collect();
        out.push(Inst {
            rule: "winsdk",
            kind: Kind::System,
            name: format!("Windows SDK {v3}"),
            version: Some(full),
            source: "安装包".into(),
            bytes: dirs.is_empty().then_some(e.size_kb.map(|k| u64::from(k) * 1024).unwrap_or(0)),
            sizes: dirs,
            path: kits.clone(),
            uninstall: e.route(),
            ..Default::default()
        });
    }
    let pv = win::get_string(Hive::Machine32, WEBVIEW2_CLIENT, "pv").or_else(|| win::get_string(Hive::User, WEBVIEW2_CLIENT, "pv"));
    if let Some(pv) = pv.filter(|v| v != "0.0.0.0") {
        let pf86 = std::env::var("ProgramFiles(x86)").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from(r"C:\Program Files (x86)"));
        let dir = pf86.join(r"Microsoft\EdgeWebView\Application").join(&pv);
        out.push(Inst {
            id: "webview2".into(),
            rule: "webview2",
            kind: Kind::System,
            name: "Microsoft Edge WebView2 运行时".into(),
            version: Some(short2(&pv)),
            source: "Windows 自带".into(),
            sizes: if dir.is_dir() { vec![dir.clone()] } else { vec![] },
            bytes: (!dir.is_dir()).then_some(0),
            path: dir,
            ..Default::default()
        });
    }
}

/// PATH 里能找到、但前面都没认出来的 node / python / java / go（例如别的软件自带的一份）
fn found_in_path(out: &mut Vec<Inst>, sys: &Sys) {
    let idx = PathIndex::build(sys, &mut DirCache::default());
    for (cmd, kind, label) in [("node", Kind::Node, "Node.js"), ("python", Kind::Python, "Python"), ("java", Kind::Java, "Java"), ("go", Kind::Go, "Go")] {
        for (_, file) in idx.find_all(cmd) {
            let is_exe = file.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe"));
            if !is_exe || pathenv::in_windows_apps(&file) || pathenv::shim_target(&file).is_some() || pathenv::owner(&file, out).is_some() {
                continue;
            }
            let Some(dir) = file.parent().map(|d| d.to_path_buf()) else { continue };
            let home = match (kind, dir.file_name()) {
                (Kind::Java | Kind::Go, Some(n)) if n.eq_ignore_ascii_case("bin") => dir.parent().map(|p| p.to_path_buf()).unwrap_or_else(|| dir.clone()),
                _ => dir.clone(),
            };
            let version = pathenv::spec(cmd).and_then(|s| pathenv::run_version(s, &file));
            let host = host_of(&home);
            let name = match (&version, &host) {
                (Some(v), Some(h)) => format!("{label} {v}（{h} 自带）"),
                (Some(v), None) => format!("{label} {v}"),
                (None, Some(h)) => format!("{label}（{h} 自带）"),
                (None, None) => label.to_string(),
            };
            out.push(Inst {
                rule: "found",
                kind,
                name,
                version,
                source: host.as_ref().map(|h| format!("随 {h} 附带")).unwrap_or_else(|| "在 PATH 里找到".into()),
                host,
                sizes: vec![home.clone()],
                owns: vec![home.clone()],
                bins: vec![dir],
                path: home,
                py: (kind == Kind::Python).then(PyInfo::default),
                ..Default::default()
            });
        }
    }
}

/// 补上 id（规则名 + 版本或目录名，重复时加序号），按类别排序（同类里保持收集顺序）
fn finish(mut out: Vec<Inst>) -> Vec<Inst> {
    let mut seen: HashMap<String, usize> = HashMap::new();
    for i in &mut out {
        let trimmed = {
            let s = i.path.to_string_lossy();
            let t = s.trim_end_matches(['\\', '/']);
            (t.len() < s.len() && !t.ends_with(':') && !t.is_empty()).then(|| PathBuf::from(t))
        };
        if let Some(p) = trimmed {
            i.path = p;
        }
        if i.id.is_empty() {
            let slug = i.version.clone().unwrap_or_else(|| i.path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default());
            i.id = format!("{}:{}", i.rule, slug);
        }
        let n = seen.entry(i.id.clone()).or_default();
        *n += 1;
        if *n > 1 {
            i.id = format!("{}#{}", i.id, n);
        }
    }
    out.sort_by_key(|i| i.kind);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_by_rule_table() {
        let c = |n: &str| classify(n, None);
        assert_eq!(c("Python 3.11.9 (64-bit)"), Some(Class::PythonInstaller));
        assert_eq!(classify("Python 3.14.6", Some(r#""C:\Users\me\AppData\Local\Microsoft\WindowsApps\PythonSoftwareFoundation.PythonManager\pymanager.exe" uninstall"#)), Some(Class::PythonManaged));
        assert_eq!(c("Python 3.11.9 Core Interpreter (64-bit)"), None);
        assert_eq!(c("Python Launcher"), Some(Class::PythonLauncher));
        assert_eq!(c("Node.js"), Some(Class::Node));
        assert_eq!(c("Microsoft .NET SDK 9.0.317 (x64) from Visual Studio"), Some(Class::DotnetSdk { vs: true }));
        assert_eq!(c("Microsoft .NET SDK 8.0.415 (x64)"), Some(Class::DotnetSdk { vs: false }));
        assert_eq!(c("Visual Studio 生成工具 2022 (2)"), Some(Class::BuildTools));
        assert_eq!(c("Visual Studio Build Tools 2022"), Some(Class::BuildTools));
        assert_eq!(c("Visual Studio Community 2022"), Some(Class::VisualStudio));
        assert_eq!(c("Microsoft Visual C++ 2010  x64 Redistributable - 10.0.40219"), Some(Class::VcRedist));
        assert_eq!(c("Windows Software Development Kit - Windows 10.0.26100.7705"), Some(Class::WinSdk));
        assert_eq!(c("Eclipse Temurin JDK with Hotspot 21.0.5+11 (x64)"), Some(Class::Java));
        assert_eq!(c("Java 8 Update 401 (64-bit)"), Some(Class::Java));
        assert_eq!(c("Go Programming Language amd64 go1.25.3"), Some(Class::Go));
        assert_eq!(c("Android Studio"), Some(Class::AndroidStudio));
        // 名字里带关键字但不是开发环境的不收
        for n in ["RipGrep MSVC", "Microsoft Visual Studio Code (User)", "Microsoft Visual Studio Installer", "Java Auto Updater", "Windows SDK AddOn", "Microsoft .NET Framework 4.6.2 SDK"] {
            assert_eq!(c(n), None, "{n}");
        }
    }

    #[test]
    fn parses_pymanager_json() {
        let text = r#"note before
{"versions": [{"schema": 1, "id": "pythoncore-3.14-64", "sort-version": "3.14.6", "tag": "3.14-64", "prefix": "C:\\Py\\pythoncore-3.14-64", "default": true},
 {"schema": 1, "unmanaged": 1, "id": "__unmanaged-PythonCore-3.11", "sort-version": "3.11.9", "tag": "3.11", "prefix": "C:\\Py311"},
 {"id": "broken"}]}
trailing"#;
        let v = parse_pymanager(text);
        assert_eq!(v.len(), 2);
        assert_eq!(v[0], PmEntry { prefix: PathBuf::from(r"C:\Py\pythoncore-3.14-64"), version: Some("3.14.6".into()), tag: Some("3.14-64".into()), managed: true, default: true });
        assert!(!v[1].managed && !v[1].default);
        assert!(parse_pymanager("not json").is_empty());
    }

    #[test]
    fn small_parsers() {
        assert_eq!(py_msi_version("3.11.9150.0"), "3.11.9");
        assert_eq!(py_msi_version("3.14.6"), "3.14.6");
        let names = ["Microsoft Visual C++ 2005 Redistributable", "Microsoft Visual C++ 2013 Redistributable (x64) - 12.0.40664", "Microsoft Visual C++ v14 Redistributable (x64) - 14.51.36247"].map(String::from);
        assert_eq!(vcredist_years(&names), Some((2005, 2022)));
        assert_eq!(vcredist_years(&[]), None);
        assert_eq!(program_of(r"D:\Android-studio\uninstall.exe"), Some(PathBuf::from(r"D:\Android-studio\uninstall.exe")));
        assert_eq!(program_of(r#""C:\Program Files (x86)\Microsoft Visual Studio\Installer\setup.exe" uninstall --installPath "D:\vs""#), Some(PathBuf::from(r"C:\Program Files (x86)\Microsoft Visual Studio\Installer\setup.exe")));
        assert_eq!(program_of(r"C:\Program Files\App\unins000.exe /SILENT"), Some(PathBuf::from(r"C:\Program Files\App\unins000.exe")));
        assert_eq!(program_of("MsiExec.exe /X{5F01B3C4}"), Some(PathBuf::from("MsiExec.exe")));
    }

    #[test]
    fn host_from_path() {
        let roots = [PathBuf::from(r"C:\Users\me\AppData\Local"), PathBuf::from(r"C:\Users\me"), PathBuf::from(r"C:\Program Files")];
        assert_eq!(host_of_with(Path::new(r"C:\Users\me\AppData\Local\hermes\node"), &roots).as_deref(), Some("hermes"));
        assert_eq!(host_of_with(Path::new(r"C:\Users\me\AppData\Local\Programs\cursor\resources\node"), &roots).as_deref(), Some("cursor"));
        assert_eq!(host_of_with(Path::new(r"D:\tools\Kiro\node"), &roots).as_deref(), Some("Kiro"));
        // 运行环境自己的安装目录不算“附带”
        assert_eq!(host_of_with(Path::new(r"C:\Program Files\nodejs"), &roots), None);
        assert_eq!(host_of_with(Path::new(r"D:\Python312"), &roots), None);
    }

    #[test]
    #[ignore = "读本机注册表和文件，手动运行：cargo test --lib real_inventory -- --ignored --nocapture"]
    fn real_inventory() {
        let t = std::time::Instant::now();
        let inv = collect(&Sys::read());
        println!("用时 {:?}", t.elapsed());
        for i in &inv {
            println!(
                "{:<26} {:?} {} | {:?} | {} | {} | bytes={:?} sizes={} skip={} count={:?} host={:?} uninstall={:?} py={:?}",
                i.id, i.kind, i.name, i.version, i.path.display(), i.source, i.bytes, i.sizes.len(), i.size_skip.len(), i.count, i.host, i.uninstall, i.py
            );
        }
        println!();
        for i in &inv {
            let (desc, advice, why) = crate::envs::rules::describe(i, &[], &[], &inv);
            println!("{} | {desc} | {advice:?} | {why}", i.name);
        }
    }
}
