//! 项目关联：从项目里的虚拟环境和版本声明文件判断它用电脑上的哪个运行环境。
//! 只读项目根目录和几个固定子目录（src-tauri、android 等）里的小文件，不递归整个项目。

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::thread;

use super::pathenv::Resolved;
use super::{cmp_version, version_key, EnvUsage, Inst};
use crate::util::is_within;

/// （组件 id, 判断依据）
pub type Use = (String, String);

pub struct Ctx<'a> {
    pub inv: &'a [Inst],
    /// 项目没写版本时用哪个：命令名 → 敲这个命令时实际运行的组件 id（python 填解释器的 id）
    pub defaults: HashMap<&'static str, String>,
    pub java_home: Option<PathBuf>,
    /// 带 C++ 链接器的生成工具 / Visual Studio，Rust 用其中任意一套
    msvc: Vec<String>,
    winsdk: Option<String>,
}

impl<'a> Ctx<'a> {
    pub fn new(inv: &'a [Inst], defaults: HashMap<&'static str, String>, java_home: Option<PathBuf>) -> Self {
        let msvc = inv.iter().filter(|i| matches!(i.rule, "buildtools" | "vs") && has_linker(&i.path)).map(|i| i.id.clone()).collect();
        let winsdk = newest(inv.iter().filter(|i| i.rule == "winsdk")).map(|i| i.id.clone());
        Ctx { inv, defaults, java_home, msvc, winsdk }
    }

    fn by_id(&self, id: &str) -> Option<&'a Inst> {
        self.inv.iter().find(|i| i.id == id)
    }

    fn by_rule(&self, rule: &str) -> Option<&'a Inst> {
        self.inv.iter().find(|i| i.rule == rule)
    }

    /// 命令实际运行的那个；找不到时用这一类里最新的
    fn default_of(&self, cmd: &str, cands: &[&'a Inst]) -> Option<&'a Inst> {
        self.defaults.get(cmd).and_then(|id| self.by_id(id)).or_else(|| newest(cands.iter().copied()))
    }

    /// 按项目里写的版本要求挑一个；没有满足的就是默认那个，并注明
    fn pick(&self, cmd: &str, cands: &[&'a Inst], spec: Option<&str>) -> Option<(&'a Inst, String)> {
        let def = self.default_of(cmd, cands)?;
        let Some(spec) = spec.map(str::trim).filter(|s| !s.is_empty()) else { return Some((def, String::new())) };
        let ok = |i: &Inst| i.version.as_deref().and_then(|v| satisfies(spec, v));
        match ok(def) {
            None | Some(true) => Some((def, String::new())),
            Some(false) => {
                if let Some(i) = newest(cands.iter().copied().filter(|&i| ok(i) == Some(true))) {
                    return Some((i, String::new()));
                }
                let dv = def.version.as_deref().unwrap_or("");
                let note = if is_plain(spec) {
                    format!("（没装 {}，会用 {}）", spec.trim_start_matches(['v', 'V']), short(dv, version_key(spec).len()))
                } else {
                    format!("（没有满足要求的版本，会用 {dv}）")
                };
                Some((def, note))
            }
        }
    }
}

fn newest<'a>(it: impl Iterator<Item = &'a Inst>) -> Option<&'a Inst> {
    it.max_by(|a, b| cmp_version(a.version.as_deref().unwrap_or(""), b.version.as_deref().unwrap_or("")))
}

fn has_linker(vs: &Path) -> bool {
    fs::read_dir(vs.join("VC").join("Tools").join("MSVC"))
        .map(|rd| rd.flatten().any(|e| e.path().join("bin").join("Hostx64").join("x64").join("link.exe").is_file()))
        .unwrap_or(false)
}

/// 版本号只取前 n 段，例如 (24.18.0, 1) → 24
fn short(v: &str, n: usize) -> String {
    v.split('.').take(n.max(1)).collect::<Vec<_>>().join(".")
}

fn is_plain(spec: &str) -> bool {
    let s = spec.trim().trim_start_matches(['v', 'V']);
    !s.is_empty() && s.chars().all(|c| c.is_ascii_digit() || c == '.')
}

// ---------------------------------------------------------------- 版本要求

fn cmp_keys(a: &[u64], b: &[u64]) -> std::cmp::Ordering {
    let n = a.len().max(b.len());
    (0..n).map(|i| a.get(i).copied().unwrap_or(0).cmp(&b.get(i).copied().unwrap_or(0))).find(|o| o.is_ne()).unwrap_or(std::cmp::Ordering::Equal)
}

fn has_prefix(v: &[u64], p: &[u64]) -> bool {
    p.iter().enumerate().all(|(i, x)| v.get(i).copied().unwrap_or(0) == *x)
}

fn clause(op: &str, ver: &str, v: &[u64]) -> Option<bool> {
    use std::cmp::Ordering::*;
    let ver = ver.trim_start_matches(['v', 'V']);
    if matches!(ver, "*" | "x" | "X" | "latest" | "lts" | "node" | "stable") {
        return Some(true);
    }
    let base = version_key(ver);
    if base.is_empty() {
        return None;
    }
    Some(match op {
        "" | "=" | "==" | "===" => has_prefix(v, &base),
        "!=" => !has_prefix(v, &base),
        ">=" => cmp_keys(v, &base) != Less,
        ">" => cmp_keys(v, &base) == Greater,
        "<" => cmp_keys(v, &base) == Less,
        "<=" => cmp_keys(&v[..base.len().min(v.len())], &base) != Greater,
        "^" => {
            let i = base.iter().position(|x| *x != 0).unwrap_or(base.len() - 1);
            has_prefix(v, &base[..=i]) && cmp_keys(v, &base) != Less
        }
        "~" => has_prefix(v, &base[..base.len().min(2)]) && cmp_keys(v, &base) != Less,
        "~=" if base.len() >= 2 => has_prefix(v, &base[..base.len() - 1]) && cmp_keys(v, &base) != Less,
        _ => return None,
    })
}

/// 版本 `v` 是否满足项目里写的要求：3.11、22、>=20、^18.2、~=3.10、>=3.9,<3.13、^18 || ^20。
/// None 表示看不懂这个写法。
pub fn satisfies(spec: &str, v: &str) -> Option<bool> {
    let v = version_key(v);
    if v.is_empty() {
        return None;
    }
    let mut any = false;
    for alt in spec.split("||") {
        let mut ok = true;
        let mut n = 0;
        let mut rest = alt.trim();
        while !rest.is_empty() {
            rest = rest.trim_start_matches([' ', ',', '\t']);
            if rest.is_empty() {
                break;
            }
            let op_len = rest.find(|c: char| !"<>=!~^".contains(c)).unwrap_or(rest.len());
            let (op, after) = rest.split_at(op_len);
            let after = after.trim_start();
            let ver_len = after.find([' ', ',', '\t']).unwrap_or(after.len());
            let (ver, tail) = after.split_at(ver_len);
            ok &= clause(op, ver, &v)?;
            n += 1;
            rest = tail;
        }
        if n == 0 {
            return None;
        }
        any |= ok;
    }
    Some(any)
}

// ---------------------------------------------------------------- 读文件

fn read(p: &Path) -> Option<String> {
    let meta = fs::metadata(p).ok()?;
    if !meta.is_file() || meta.len() > 1 << 20 {
        return None;
    }
    fs::read_to_string(p).ok().map(|s| s.trim_start_matches('\u{feff}').to_string())
}

fn first_line(s: &str) -> Option<String> {
    s.lines().map(str::trim).find(|l| !l.is_empty() && !l.starts_with('#')).map(String::from)
}

/// TOML 里的 `key = "value"`（只认单行字符串，够读 requires-python、channel）
fn toml_str(text: &str, key: &str) -> Option<String> {
    text.lines().find_map(|l| {
        let (k, v) = l.split_once('=')?;
        (k.trim() == key).then(|| v.trim().trim_matches(['"', '\'']).to_string()).filter(|v| !v.is_empty())
    })
}

fn kv(text: &str) -> HashMap<String, String> {
    text.lines()
        .filter_map(|l| l.split_once('='))
        .map(|(k, v)| (k.trim().to_lowercase(), v.trim().to_string()))
        .collect()
}

fn rel(root: &Path, p: &Path) -> String {
    p.strip_prefix(root).unwrap_or(p).display().to_string()
}

/// 在 `dir` 里找，依据里的文件名相对项目根目录 `base` 写（代码在下一层时带上子文件夹名）
#[derive(Clone, Copy)]
struct At<'p> {
    dir: &'p Path,
    base: &'p Path,
}

impl At<'_> {
    fn path(&self, name: &str) -> PathBuf {
        self.dir.join(name)
    }

    fn label(&self, name: &str) -> String {
        rel(self.base, &self.dir.join(name))
    }
}

// ---------------------------------------------------------------- 各语言

fn python(at: At, cx: &Ctx, out: &mut Vec<Use>) {
    let root = at.dir;
    let cands: Vec<&Inst> = cx.inv.iter().filter(|i| i.is_py_runtime() && i.host.is_none()).collect();
    let mut venv = false;
    if let Ok(rd) = fs::read_dir(root) {
        for e in rd.flatten() {
            let Some(cfg) = read(&e.path().join("pyvenv.cfg")) else { continue };
            let cfg = kv(&cfg);
            let ver = cfg.get("version_info").or_else(|| cfg.get("version"));
            let base = cfg
                .get("home")
                .and_then(|h| cands.iter().find(|i| is_within(Path::new(h), &i.path)))
                .or_else(|| ver.and_then(|v| cands.iter().find(|i| i.version.as_deref() == Some(v.as_str()))));
            if let Some(i) = base {
                let v = i.version.as_deref().or(ver.map(String::as_str)).unwrap_or("");
                out.push((i.id.clone(), format!("{}（基于 {}）", rel(at.base, &e.path()), short(v, 2))));
                venv = true;
            }
        }
    }
    if venv {
        return;
    }
    if let Some(spec) = read(&at.path(".python-version")).as_deref().and_then(first_line) {
        let s = spec.trim_start_matches("cpython-").trim_start_matches("python");
        if let Some((i, note)) = cx.pick("python", &cands, Some(s)) {
            out.push((i.id.clone(), format!("{}：{spec}{note}", at.label(".python-version"))));
        }
        return;
    }
    if let Some(t) = read(&at.path("pyproject.toml")) {
        let rp = toml_str(&t, "requires-python");
        if let Some((i, note)) = cx.pick("python", &cands, rp.as_deref()) {
            let f = at.label("pyproject.toml");
            let via = match &rp {
                Some(rp) => format!("{f} 的 requires-python：{rp}{note}"),
                None => f,
            };
            out.push((i.id.clone(), via));
        }
        return;
    }
    let via = if let Some(f) = ["requirements.txt", "setup.py", "Pipfile"].into_iter().find(|f| at.path(f).is_file()) {
        at.label(f)
    } else {
        // 只有散的脚本，跑的是默认的 python
        let n = fs::read_dir(root)
            .map(|rd| rd.flatten().filter(|e| e.path().extension().is_some_and(|x| x.eq_ignore_ascii_case("py")) && e.path().is_file()).count())
            .unwrap_or(0);
        if n == 0 {
            return;
        }
        let sub = if at.dir == at.base { String::new() } else { format!("{}\\", rel(at.base, at.dir)) };
        format!("{sub}{n} 个 .py 脚本")
    };
    if let Some((i, _)) = cx.pick("python", &cands, None) {
        out.push((i.id.clone(), via));
    }
}

fn node(at: At, cx: &Ctx, out: &mut Vec<Use>) {
    let cands: Vec<&Inst> = cx.inv.iter().filter(|i| i.rule == "node").collect();
    let rc = [".nvmrc", ".node-version"].into_iter().find_map(|f| read(&at.path(f)).as_deref().and_then(first_line).map(|s| (f, s)));
    let pkg = read(&at.path("package.json"));
    let (spec, label) = if let Some((f, s)) = rc {
        (Some(s.clone()), format!("{}：{s}", at.label(f)))
    } else if let Some(p) = &pkg {
        let j: serde_json::Value = serde_json::from_str(p).unwrap_or_default();
        let f = at.label("package.json");
        let pinned = |path: [&str; 2], what: &str| j.get(path[0]).and_then(|x| x.get(path[1])).and_then(|x| x.as_str()).map(|s| (Some(s.to_string()), format!("{f} 的 {what}：{s}")));
        pinned(["volta", "node"], "volta").or_else(|| pinned(["engines", "node"], "engines")).unwrap_or((None, f.clone()))
    } else {
        return;
    };
    if let Some((i, note)) = cx.pick("node", &cands, spec.as_deref()) {
        out.push((i.id.clone(), format!("{label}{note}")));
    }
}

fn rust_toolchain(dir: &Path) -> Option<(String, String)> {
    for f in ["rust-toolchain.toml", "rust-toolchain"] {
        if let Some(t) = read(&dir.join(f)) {
            let ch = toml_str(&t, "channel").or_else(|| (!t.contains('[')).then(|| first_line(&t)).flatten())?;
            return Some((f.to_string(), ch));
        }
    }
    None
}

fn rust(at: At, cx: &Ctx, out: &mut Vec<Use>) {
    let dirs = [at.dir.to_path_buf(), at.path("src-tauri")];
    let Some(dir) = dirs.iter().find(|d| d.join("Cargo.toml").is_file()) else { return };
    let Some(r) = cx.by_rule("rust") else { return };
    let tc = dirs.iter().find_map(|d| rust_toolchain(d).map(|(f, ch)| (rel(at.base, &d.join(f)), ch)));
    let via = match &tc {
        Some((f, ch)) => format!("{f}：{ch}"),
        None => rel(at.base, &dir.join("Cargo.toml")),
    };
    out.push((r.id.clone(), via));
    if tc.as_ref().is_some_and(|(_, ch)| ch.contains("gnu")) {
        return;
    }
    let via = match cx.msvc.len() {
        0 | 1 => "Rust 的 MSVC 工具链".to_string(),
        n => format!("Rust 的 MSVC 工具链（{n} 套里任意一套都行）"),
    };
    for id in &cx.msvc {
        out.push((id.clone(), via.clone()));
    }
    if let Some(id) = &cx.winsdk {
        out.push((id.clone(), "Rust 的 MSVC 工具链".into()));
    }
}

fn go(at: At, cx: &Ctx, out: &mut Vec<Use>) {
    let Some(t) = read(&at.path("go.mod")) else { return };
    let cands: Vec<&Inst> = cx.inv.iter().filter(|i| i.rule == "go").collect();
    let Some((i, _)) = cx.pick("go", &cands, None) else { return };
    let f = at.label("go.mod");
    let via = t.lines().map(str::trim).find(|l| l.starts_with("go ")).map(|l| format!("{f}：{l}")).unwrap_or(f);
    out.push((i.id.clone(), via));
}

const SKIP_DIRS: &[&str] = &["node_modules", "bin", "obj", "target", "dist", "build", "packages"];

fn dotnet_projects(root: &Path) -> Vec<PathBuf> {
    let is_proj = |p: &Path| p.extension().is_some_and(|e| ["csproj", "fsproj", "vbproj"].iter().any(|x| e.eq_ignore_ascii_case(x)));
    let mut out = Vec::new();
    let Ok(rd) = fs::read_dir(root) else { return out };
    for e in rd.flatten() {
        let p = e.path();
        let name = e.file_name().to_string_lossy().to_lowercase();
        if p.is_file() && is_proj(&p) {
            out.push(p);
        } else if p.is_dir() && !name.starts_with('.') && !SKIP_DIRS.contains(&name.as_str()) {
            if let Ok(sub) = fs::read_dir(&p) {
                out.extend(sub.flatten().map(|e| e.path()).filter(|p| p.is_file() && is_proj(p)));
            }
        }
        if out.len() >= 20 {
            break;
        }
    }
    out
}

fn dotnet(at: At, cx: &Ctx, out: &mut Vec<Use>) {
    let pinned = read(&at.path("global.json"))
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        .and_then(|j| j.get("sdk")?.get("version")?.as_str().map(String::from));
    let projs = dotnet_projects(at.dir);
    let gj = at.label("global.json");
    if pinned.is_none() && projs.is_empty() {
        return;
    }
    let cands: Vec<&Inst> = cx.inv.iter().filter(|i| i.rule == "dotnet-sdk").collect();
    if let Some(v) = &pinned {
        // global.json 默认允许同一功能段（8.0.4xx）里更新的补丁版本
        let band = |x: &str| {
            let k = version_key(x);
            (k.first().copied(), k.get(1).copied(), k.get(2).map(|p| p / 100))
        };
        let exact = cands.iter().find(|i| i.version.as_deref() == Some(v.as_str())).copied();
        let same_band = || newest(cands.iter().copied().filter(|i| i.version.as_deref().is_some_and(|x| band(x) == band(v) && cmp_version(x, v).is_ge())));
        if let Some(i) = exact.or_else(same_band) {
            out.push((i.id.clone(), format!("{gj}：{v}")));
        } else if let Some(d) = cx.default_of("dotnet", &cands) {
            out.push((d.id.clone(), format!("{gj}：{v}（没装 {v}，会用 {}）", d.version.as_deref().unwrap_or(""))));
        }
    } else if let Some(d) = cx.default_of("dotnet", &cands) {
        out.push((d.id.clone(), rel(at.base, &projs[0])));
    }
    for p in &projs {
        let Some(t) = read(p) else { continue };
        let name = rel(at.base, p);
        let mobile = ["-android", "-ios", "-maccatalyst"].iter().find_map(|m| {
            let at = t.find(m)?;
            let start = t[..at].rfind(['>', ';']).map_or(0, |s| s + 1);
            let end = at + t[at..].find(['<', ';']).unwrap_or(t.len() - at);
            Some(t[start..end].trim().to_string())
        });
        if let (Some(tf), Some(w)) = (mobile, cx.by_rule("dotnet-workloads")) {
            out.push((w.id.clone(), format!("{name}：{tf}")));
        }
        if t.contains("<TargetPlatformIdentifier>UAP") {
            if let Some(n) = cx.by_rule("netnative") {
                out.push((n.id.clone(), format!("{name}：UWP 项目")));
            }
        }
    }
}

fn gradle_file(dir: &Path) -> Option<PathBuf> {
    ["build.gradle", "build.gradle.kts", "settings.gradle", "settings.gradle.kts"].iter().map(|f| dir.join(f)).find(|p| p.is_file())
}

fn jvm(at: At, cx: &Ctx, out: &mut Vec<Use>) {
    let root = at.dir;
    let android_dir = [root.join("android"), root.join("src-tauri").join("gen").join("android")].into_iter().find(|d| gradle_file(d).is_some());
    let root_android = || {
        [root.to_path_buf(), root.join("app")]
            .iter()
            .flat_map(|d| ["build.gradle", "build.gradle.kts"].map(|f| d.join(f)))
            .find(|p| read(p).is_some_and(|t| t.contains("com.android")))
    };
    let android_via = match &android_dir {
        Some(d) => Some(format!("{} 目录", rel(at.base, d))),
        None => root_android().map(|p| format!("{}（安卓）", rel(at.base, &p))),
    };
    if let Some(via) = android_via {
        for rule in ["android-sdk", "android-studio"] {
            if let Some(i) = cx.by_rule(rule) {
                out.push((i.id.clone(), via.clone()));
            }
        }
        if let Some(j) = cx.by_rule("jbr") {
            let uses_jbr = match &cx.java_home {
                Some(h) => is_within(h, &j.path),
                None => !cx.defaults.contains_key("java"),
            };
            if uses_jbr {
                out.push((j.id.clone(), format!("{via}（Gradle）")));
            }
        }
        return;
    }
    let Some(f) = gradle_file(root).or_else(|| Some(root.join("pom.xml")).filter(|p| p.is_file())) else { return };
    let by_home = cx.java_home.as_ref().and_then(|h| cx.inv.iter().find(|i| i.kind == super::Kind::Java && is_within(h, &i.path)));
    if let Some(i) = by_home.or_else(|| cx.defaults.get("java").and_then(|id| cx.by_id(id))) {
        out.push((i.id.clone(), rel(at.base, &f)));
    }
}

/// 命令解析结果 → 项目没写版本时用哪个（python 取实际跑的解释器）
pub fn defaults_from(resolved: &[Resolved]) -> HashMap<&'static str, String> {
    resolved
        .iter()
        .filter_map(|r| {
            let id = if r.name == "python" { r.runtime.clone().or_else(|| r.inst.clone()) } else { r.inst.clone() };
            Some((r.name, id?))
        })
        .collect()
}

fn detect(at: At, cx: &Ctx, out: &mut Vec<Use>) {
    python(at, cx, out);
    node(at, cx, out);
    rust(at, cx, out);
    go(at, cx, out);
    dotnet(at, cx, out);
    jvm(at, cx, out);
}

/// 一个项目用到的运行环境；同一个组件只留第一条依据。
/// 根目录什么都认不出时看下一层：有的项目文件夹只是个外壳，代码在里面的子文件夹。
pub fn uses(root: &Path, cx: &Ctx) -> Vec<Use> {
    let mut out = Vec::new();
    if !root.is_dir() {
        return out;
    }
    detect(At { dir: root, base: root }, cx, &mut out);
    if out.is_empty() {
        let mut subs: Vec<PathBuf> = fs::read_dir(root)
            .map(|rd| {
                rd.flatten()
                    .filter(|e| {
                        let n = e.file_name().to_string_lossy().to_lowercase();
                        !n.starts_with('.') && !n.starts_with('_') && !SKIP_DIRS.contains(&n.as_str()) && e.file_type().is_ok_and(|t| t.is_dir())
                    })
                    .map(|e| e.path())
                    .collect()
            })
            .unwrap_or_default();
        subs.sort();
        for sub in subs.iter().take(30) {
            detect(At { dir: sub, base: root }, cx, &mut out);
        }
    }
    let mut seen = std::collections::HashSet::new();
    out.retain(|(id, _)| seen.insert(id.clone()));
    out
}

/// 所有项目：组件 id → 用到它的项目
pub fn collect(projects: &[(i64, PathBuf)], cx: &Ctx) -> HashMap<String, Vec<EnvUsage>> {
    let chunk = projects.len().div_ceil(8).max(1);
    let found: Vec<(i64, Vec<Use>)> = thread::scope(|s| {
        let jobs: Vec<_> = projects.chunks(chunk).map(|part| s.spawn(move || part.iter().map(|(id, p)| (*id, uses(p, cx))).collect::<Vec<_>>())).collect();
        jobs.into_iter().flat_map(|j| j.join().unwrap_or_default()).collect()
    });
    let mut map: HashMap<String, Vec<EnvUsage>> = HashMap::new();
    for (project_id, list) in found {
        for (id, via) in list {
            map.entry(id).or_default().push(EnvUsage { project_id, via });
        }
    }
    map
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::envs::{Kind, PyInfo};

    fn put(p: &Path, text: &str) {
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, text).unwrap();
    }

    fn inst(id: &str, rule: &'static str, kind: Kind, version: &str, path: &Path) -> Inst {
        let py = (kind == Kind::Python).then(PyInfo::default);
        Inst { id: id.into(), rule, kind, version: Some(version.into()), path: path.to_path_buf(), py, ..Default::default() }
    }

    /// 按用户电脑搭：两个 Python + uv 的 3.13、Node 24 + hermes 的 22、Rust、两套生成工具（一套有链接器）、SDK、安卓
    fn machine(t: &Path) -> Vec<Inst> {
        let bt1 = t.join("BuildTools");
        put(&bt1.join(r"VC\Tools\MSVC\14.44.35207\bin\Hostx64\x64\link.exe"), "");
        let mut hermes = inst("found:22", "found", Kind::Node, "22.23.2", &t.join("hermes"));
        hermes.host = Some("hermes".into());
        vec![
            inst("py311", "python", Kind::Python, "3.11.9", &t.join("Python311")),
            inst("py314", "python", Kind::Python, "3.14.6", &t.join("pythoncore-3.14-64")),
            inst("uv313", "python-uv", Kind::Python, "3.13.15", &t.join("cpython-3.13.15-windows-x86_64-none")),
            inst("node24", "node", Kind::Node, "24.18.0", &t.join("nodejs")),
            hermes,
            inst("rust", "rust", Kind::Rust, "1.99.1", &t.join(".rustup")),
            inst("bt1", "buildtools", Kind::System, "17.14", &bt1),
            inst("bt2", "buildtools", Kind::System, "17.14", &t.join("VSBuildTools")),
            inst("sdk-old", "winsdk", Kind::System, "10.0.22621.0", &t.join("Kits")),
            inst("sdk-new", "winsdk", Kind::System, "10.0.26100.7705", &t.join("Kits")),
            inst("sdk9", "dotnet-sdk", Kind::Dotnet, "9.0.317", &t.join(r"dotnet\sdk\9.0.317")),
            inst("sdk8", "dotnet-sdk", Kind::Dotnet, "8.0.415", &t.join(r"dotnet\sdk\8.0.415")),
            inst("maui", "dotnet-workloads", Kind::Android, "", &t.join(r"dotnet\packs")),
            inst("asdk", "android-sdk", Kind::Android, "", &t.join("Sdk")),
            inst("astudio", "android-studio", Kind::Android, "2026.1", &t.join("Android-studio")),
            inst("jbr", "jbr", Kind::Java, "21.0.10", &t.join(r"Android-studio\jbr")),
        ]
    }

    fn defaults() -> HashMap<&'static str, String> {
        HashMap::from([("python", "py311".to_string()), ("node", "node24".to_string()), ("dotnet", "sdk9".to_string())])
    }

    #[test]
    fn version_requirements() {
        let s = |spec: &str, v: &str| satisfies(spec, v);
        assert_eq!(s("3.11", "3.11.9"), Some(true));
        assert_eq!(s("3.1", "3.11.9"), Some(false));
        assert_eq!(s("22", "24.18.0"), Some(false));
        assert_eq!(s("v24", "24.18.0"), Some(true));
        assert_eq!(s(">=20", "24.18.0"), Some(true));
        assert_eq!(s(">= 20.0.0 <22", "24.18.0"), Some(false));
        assert_eq!(s("^18.2 || ^24", "24.18.0"), Some(true));
        assert_eq!(s("^18.2", "18.1.0"), Some(false));
        assert_eq!(s("~=3.10", "3.14.6"), Some(true));
        assert_eq!(s("~=3.10.2", "3.11.0"), Some(false));
        assert_eq!(s(">=3.9,<3.13", "3.14.6"), Some(false));
        assert_eq!(s(">=3.9,<3.13", "3.11.9"), Some(true));
        assert_eq!(s("<=3.11", "3.11.9"), Some(true));
        assert_eq!(s("20.x", "20.5.1"), Some(true));
        assert_eq!(s("lts/*", "24.18.0"), None);
        assert_eq!(s("*", "24.18.0"), Some(true));
    }

    #[test]
    fn python_declarations() {
        let t = tempfile::tempdir().unwrap();
        let inv = machine(t.path());
        let cx = Ctx::new(&inv, defaults(), None);

        // 虚拟环境按 home 认解释器，优先于 .python-version
        let a = t.path().join("a");
        put(&a.join(".venv").join("pyvenv.cfg"), &format!("home = {}\ninclude-system-site-packages = false\nversion = 3.11.9\n", t.path().join("Python311").display()));
        put(&a.join(".python-version"), "3.14\n");
        assert_eq!(uses(&a, &cx), [("py311".to_string(), ".venv（基于 3.11）".to_string())]);

        // uv 建的虚拟环境写 version_info，home 指向 uv 的 Python
        let b = t.path().join("b");
        put(&b.join("venv").join("pyvenv.cfg"), &format!("home = {}\nimplementation = CPython\nuv = 0.12.9\nversion_info = 3.13.15\n", t.path().join("cpython-3.13.15-windows-x86_64-none").display()));
        assert_eq!(uses(&b, &cx), [("uv313".to_string(), "venv（基于 3.13）".to_string())]);

        let c = t.path().join("c");
        put(&c.join(".python-version"), "# pinned\n3.14\n");
        assert_eq!(uses(&c, &cx), [("py314".to_string(), ".python-version：3.14".to_string())]);

        let d = t.path().join("d");
        put(&d.join(".python-version"), "3.9\n");
        assert_eq!(uses(&d, &cx), [("py311".to_string(), ".python-version：3.9（没装 3.9，会用 3.11）".to_string())]);

        let e = t.path().join("e");
        put(&e.join("pyproject.toml"), "[project]\nname = \"x\"\nrequires-python = \">=3.12\"\n");
        assert_eq!(uses(&e, &cx), [("py314".to_string(), "pyproject.toml 的 requires-python：>=3.12".to_string())]);

        let f = t.path().join("f");
        put(&f.join("requirements.txt"), "requests\n");
        assert_eq!(uses(&f, &cx), [("py311".to_string(), "requirements.txt".to_string())]);

        let g = t.path().join("g");
        put(&g.join("recon.py"), "");
        put(&g.join("export.PY"), "");
        put(&g.join("notes.md"), "");
        assert_eq!(uses(&g, &cx), [("py311".to_string(), "2 个 .py 脚本".to_string())]);
    }

    #[test]
    fn looks_one_level_down_when_root_is_a_shell() {
        let t = tempfile::tempdir().unwrap();
        let inv = machine(t.path());
        let cx = Ctx::new(&inv, defaults(), None);

        let a = t.path().join("a");
        put(&a.join("AI Script Storyboard").join("package.json"), "{}");
        put(&a.join("AI Script Storyboard").join(".nvmrc"), "24\n");
        put(&a.join("tools").join("run.py"), "");
        put(&a.join(".claude").join("package.json"), "{}");
        put(&a.join("node_modules").join("x").join("package.json"), "{}");
        assert_eq!(
            uses(&a, &cx),
            [("node24".to_string(), r"AI Script Storyboard\.nvmrc：24".to_string()), ("py311".to_string(), r"tools\1 个 .py 脚本".to_string())]
        );

        // 根目录认出了东西就不往下看
        let b = t.path().join("b");
        put(&b.join("package.json"), "{}");
        put(&b.join("scripts").join("build.py"), "");
        assert_eq!(uses(&b, &cx), [("node24".to_string(), "package.json".to_string())]);
    }

    #[test]
    fn node_declarations() {
        let t = tempfile::tempdir().unwrap();
        let inv = machine(t.path());
        let cx = Ctx::new(&inv, defaults(), None);

        let a = t.path().join("a");
        put(&a.join("package.json"), r#"{"name":"a","engines":{"node":">=20"}}"#);
        assert_eq!(uses(&a, &cx), [("node24".to_string(), "package.json 的 engines：>=20".to_string())]);

        // 不会挑 hermes 自带的 22
        let b = t.path().join("b");
        put(&b.join("package.json"), "{}");
        put(&b.join(".nvmrc"), "22\n");
        assert_eq!(uses(&b, &cx), [("node24".to_string(), ".nvmrc：22（没装 22，会用 24）".to_string())]);

        let c = t.path().join("c");
        put(&c.join("package.json"), "{ broken");
        assert_eq!(uses(&c, &cx), [("node24".to_string(), "package.json".to_string())]);
    }

    #[test]
    fn rust_go_dotnet_android() {
        let t = tempfile::tempdir().unwrap();
        let mut inv = machine(t.path());
        inv.push(inst("go", "go", Kind::Go, "1.25.3", &t.path().join("Go")));
        let cx = Ctx::new(&inv, defaults(), None);

        // Tauri 项目：src-tauri 里的 Cargo.toml，带 Node；生成工具只算有链接器的那套，SDK 只算最新的
        let a = t.path().join("a");
        put(&a.join("package.json"), "{}");
        put(&a.join("src-tauri").join("Cargo.toml"), "[package]\n");
        let got = uses(&a, &cx);
        assert_eq!(
            got,
            [
                ("node24".to_string(), "package.json".to_string()),
                ("rust".to_string(), r"src-tauri\Cargo.toml".to_string()),
                ("bt1".to_string(), "Rust 的 MSVC 工具链".to_string()),
                ("sdk-new".to_string(), "Rust 的 MSVC 工具链".to_string()),
            ]
        );

        let b = t.path().join("b");
        put(&b.join("Cargo.toml"), "[package]\n");
        put(&b.join("rust-toolchain.toml"), "[toolchain]\nchannel = \"stable-x86_64-pc-windows-gnu\"\n");
        assert_eq!(uses(&b, &cx), [("rust".to_string(), "rust-toolchain.toml：stable-x86_64-pc-windows-gnu".to_string())]);

        let c = t.path().join("c");
        put(&c.join("go.mod"), "module x\n\ngo 1.22\n");
        assert_eq!(uses(&c, &cx), [("go".to_string(), "go.mod：go 1.22".to_string())]);

        // global.json 允许同一功能段里更新的补丁版本；MAUI 项目连带工作负载
        let d = t.path().join("d");
        put(&d.join("global.json"), r#"{"sdk":{"version":"8.0.400"}}"#);
        put(&d.join("App").join("App.csproj"), "<Project><PropertyGroup><TargetFrameworks>net8.0-android;net8.0-ios</TargetFrameworks></PropertyGroup></Project>");
        assert_eq!(
            uses(&d, &cx),
            [("sdk8".to_string(), "global.json：8.0.400".to_string()), ("maui".to_string(), r"App\App.csproj：net8.0-android".to_string())]
        );

        let e = t.path().join("e");
        put(&e.join("global.json"), r#"{"sdk":{"version":"7.0.100"}}"#);
        assert_eq!(uses(&e, &cx), [("sdk9".to_string(), "global.json：7.0.100（没装 7.0.100，会用 9.0.317）".to_string())]);

        // Flutter：android 目录；终端里没有 java，Gradle 用 Android Studio 自带的
        let f = t.path().join("f");
        put(&f.join("pubspec.yaml"), "name: f\n");
        put(&f.join("android").join("build.gradle.kts"), "");
        assert_eq!(
            uses(&f, &cx),
            [
                ("asdk".to_string(), "android 目录".to_string()),
                ("astudio".to_string(), "android 目录".to_string()),
                ("jbr".to_string(), "android 目录（Gradle）".to_string()),
            ]
        );

        assert!(uses(&t.path().join("missing"), &cx).is_empty());
    }

    #[test]
    fn collects_by_install() {
        let t = tempfile::tempdir().unwrap();
        let inv = machine(t.path());
        let cx = Ctx::new(&inv, defaults(), None);
        let (a, b) = (t.path().join("a"), t.path().join("b"));
        put(&a.join("package.json"), "{}");
        put(&b.join("package.json"), "{}");
        put(&b.join("requirements.txt"), "");
        let map = collect(&[(1, a), (2, b), (3, t.path().join("gone"))], &cx);
        let ids = |k: &str| map.get(k).map(|v| v.iter().map(|u| u.project_id).collect::<Vec<_>>()).unwrap_or_default();
        assert_eq!(ids("node24"), [1, 2]);
        assert_eq!(ids("py311"), [2]);
        assert_eq!(map.len(), 2);
    }

    /// 手动运行：$env:PM_DB 指向 projects.db（只读打开），列出每个项目用到的运行环境
    #[test]
    #[ignore]
    fn real_projects() {
        use crate::envs::{fixes::Ctx as FixCtx, inventory, pathenv};
        let db = std::env::var("PM_DB").expect("设置 PM_DB");
        let conn = rusqlite::Connection::open_with_flags(&db, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        let mut st = conn.prepare("SELECT id, name, path FROM projects ORDER BY id").unwrap();
        let rows: Vec<(i64, String, PathBuf)> = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, PathBuf::from(r.get::<_, String>(2)?)))).unwrap().flatten().collect();
        let sys = pathenv::Sys::read();
        let inv = inventory::collect(&sys);
        let t = std::time::Instant::now();
        let fx = FixCtx::new(&sys, &inv, &pathenv::run_version);
        let defaults = defaults_from(&fx.before());
        println!("默认 {defaults:?}");
        let cx = Ctx::new(&inv, defaults, std::env::var_os("JAVA_HOME").map(PathBuf::from));
        println!("带链接器 {:?} SDK {:?}", cx.msvc, cx.winsdk);
        let projects: Vec<(i64, PathBuf)> = rows.iter().map(|(id, _, p)| (*id, p.clone())).collect();
        let t2 = std::time::Instant::now();
        let map = collect(&projects, &cx);
        println!("命令解析 {:?}，项目关联 {:?}（{} 个项目）", t2 - t, t2.elapsed(), rows.len());
        for (id, name, path) in &rows {
            let list: Vec<String> = map.iter().flat_map(|(iid, us)| us.iter().filter(|u| u.project_id == *id).map(move |u| format!("{iid} ← {}", u.via))).collect();
            println!("{id:>3} {name} | {} | {list:?}", path.display());
        }
    }
}
