//! 诊断 PATH 和默认版本的问题，计算修复动作改完以后的样子（只改用户级 PATH 和用户变量）。
//! 每个修复动作都先模拟一遍：改完以后命令确实指向目标版本才提供。

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use super::pathenv::{self, norm_key, CmdSpec, DirCache, PathIndex, Probe, Resolved, Sys, COMMANDS, PY_VARS};
use super::{EnvEffect, EnvFixOption, EnvFixPreview, EnvIssue, EnvVarChange, Inst, Level};
use crate::util::display_path;

pub const COMMON_NOTES: [&str; 3] = [
    "只改你这个账户的设置，不需要管理员。",
    "改之前会自动备份，可以在“命令与 PATH”最下面恢复。",
    "已经打开的终端和编辑器不会变，重新打开以后才生效。",
];

#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    pub id: String,
    pub title: String,
    /// 改完以后的用户级 PATH（原文）
    pub user_path: Vec<String>,
    /// 要改的用户变量；None 表示删掉
    pub vars: Vec<(String, Option<String>)>,
    pub notes: Vec<String>,
}

/// 一次诊断 / 预览用到的数据。目录列表和读版本的结果在多次模拟之间共用。
pub struct Ctx<'a> {
    pub sys: &'a Sys,
    pub inv: &'a [Inst],
    probe: Probe<'a>,
    cache: RefCell<DirCache>,
    memo: Mutex<HashMap<(&'static str, String), Option<String>>>,
    before: RefCell<Option<Vec<Resolved>>>,
}

impl<'a> Ctx<'a> {
    pub fn new(sys: &'a Sys, inv: &'a [Inst], probe: Probe<'a>) -> Self {
        Ctx { sys, inv, probe, cache: RefCell::default(), memo: Mutex::default(), before: RefCell::default() }
    }

    pub fn index(&self, sys: &Sys) -> PathIndex {
        PathIndex::build(sys, &mut self.cache.borrow_mut())
    }

    pub fn resolve(&self, sys: &Sys) -> Vec<Resolved> {
        let idx = self.index(sys);
        let (memo, inner) = (&self.memo, self.probe);
        let probe = move |s: &CmdSpec, f: &Path| {
            let key = (s.name, norm_key(f));
            if let Some(v) = memo.lock().ok().and_then(|m| m.get(&key).cloned()) {
                return v;
            }
            let v = inner(s, f);
            if let Ok(mut m) = memo.lock() {
                m.insert(key, v.clone());
            }
            v
        };
        pathenv::resolve(sys, &idx, self.inv, &probe)
    }

    /// 当前状态下各命令的解析结果
    pub fn before(&self) -> Vec<Resolved> {
        if let Some(b) = self.before.borrow().as_ref() {
            return b.clone();
        }
        let b = self.resolve(self.sys);
        *self.before.borrow_mut() = Some(b.clone());
        b
    }

    fn inst(&self, id: &str) -> Option<&'a Inst> {
        self.inv.iter().find(|i| i.id == id)
    }
}

fn get<'r>(rs: &'r [Resolved], name: &str) -> &'r Resolved {
    rs.iter().find(|r| r.name == name).expect("COMMANDS 里的命令")
}

/// 把 `front` 里的目录排到用户 PATH 最前面（已有的条目沿用原文，其他条目顺序不变）
fn move_to_front(sys: &Sys, front: &[PathBuf]) -> Vec<String> {
    let keys: Vec<String> = front.iter().map(|d| norm_key(d)).collect();
    let mut out: Vec<String> = front
        .iter()
        .zip(&keys)
        .map(|(d, k)| sys.user.iter().find(|e| &norm_key(&e.dir) == k).map(|e| e.raw.clone()).unwrap_or_else(|| display_path(d)))
        .collect();
    out.extend(sys.user.iter().filter(|e| !keys.contains(&norm_key(&e.dir))).map(|e| e.raw.clone()));
    out
}

// ---------------------------------------------------------------- 修复动作

pub fn plan(ctx: &Ctx, id: &str) -> Option<Plan> {
    if let Some(inst) = id.strip_prefix("default:") {
        let t = ctx.inst(inst)?;
        return if t.is_py_runtime() { plan_py_default(ctx, t) } else { plan_generic_default(ctx, t) };
    }
    if let Some(inst) = id.strip_prefix("add-path:") {
        return plan_add_path(ctx, ctx.inst(inst)?);
    }
    let idx = ctx.index(ctx.sys);
    let (dead, dups) = idx.user_dead_and_dups();
    let (drop, title) = match id {
        "remove-dead" => (dead, "从 PATH 里删掉不存在的目录"),
        "remove-dup" => (dups, "从 PATH 里删掉重复的目录"),
        _ => return None,
    };
    if drop.is_empty() {
        return None;
    }
    // 重复的只删后面那一条：按出现次数删
    let mut left: HashMap<&str, usize> = HashMap::new();
    for d in &drop {
        *left.entry(d.as_str()).or_default() += 1;
    }
    let mut user_path = Vec::new();
    for e in ctx.sys.user.iter().rev() {
        match left.get_mut(e.raw.as_str()) {
            Some(n) if *n > 0 => *n -= 1,
            _ => user_path.push(e.raw.clone()),
        }
    }
    user_path.reverse();
    Some(Plan { id: id.into(), title: title.into(), user_path, vars: vec![], notes: COMMON_NOTES.map(String::from).to_vec() })
}

fn plan_py_default(ctx: &Ctx, t: &Inst) -> Option<Plan> {
    let sys = ctx.sys;
    let info = t.py.as_ref()?;
    // uv 下载的、别的软件自带的 Python 不提供“设为默认”
    if t.rule != "python" {
        return None;
    }
    let minor = t.minor()?;
    let before = ctx.before();
    let python_like = ["python", "pip", "py"];
    if python_like.iter().all(|n| {
        let r = get(&before, n);
        r.file.is_none() || r.runtime.as_deref() == Some(t.id.as_str())
    }) && get(&before, "python").runtime.as_deref() == Some(t.id.as_str())
    {
        return None;
    }

    // 安装管理器的默认版本：用它的全局启动器目录（Python\bin），这是安装管理器推荐的用法
    let shim_dir = info.pm_default.then(|| shim_dir_for(ctx, t)).flatten();
    let front = match shim_dir {
        Some(d) => vec![d],
        None => {
            let scripts = t.path.join("Scripts");
            let mut v = Vec::new();
            if scripts.is_dir() {
                v.push(scripts);
            }
            v.push(t.path.clone());
            v
        }
    };
    let user_path = move_to_front(sys, &front);

    let mut vars = Vec::new();
    let has = |f: fn(&super::PyInfo) -> bool| ctx.inv.iter().any(|i| i.py.as_ref().is_some_and(f));
    let mut want = |name: &str, default_is_target: bool| {
        let mut v = if default_is_target { None } else { Some(minor.clone()) };
        if v.is_none() && sys.machine_vars.contains_key(name) {
            v = Some(minor.clone());
        }
        if sys.user_vars.get(name) != v.as_ref() {
            vars.push((name.to_string(), v));
        }
    };
    if has(|p| p.manager) {
        want(PY_VARS[0], info.pm_default);
    }
    if has(|p| p.launcher) {
        let mut plain = sys.clone();
        plain.user_vars.remove(PY_VARS[1]);
        plain.machine_vars.remove(PY_VARS[1]);
        let newest = pathenv::launcher_choice(&plain, ctx.inv).map(|i| i.id.as_str());
        want(PY_VARS[1], newest == Some(t.id.as_str()));
    }

    let sim = sys.with_changes(&user_path, &vars);
    let after = ctx.resolve(&sim);
    let ok = get(&after, "python").runtime.as_deref() == Some(t.id.as_str())
        && ["pip", "py"].iter().all(|n| {
            let r = get(&after, n);
            r.file.is_none() || r.runtime.as_deref() == Some(t.id.as_str())
        });
    if !ok {
        return None;
    }
    let mut notes: Vec<String> = COMMON_NOTES.map(String::from).to_vec();
    notes.push("项目里的 .venv 不受影响：它们记着自己是用哪个 Python 建的。".into());
    if vars.len() == 2 {
        notes.push("PYTHON_MANAGER_DEFAULT 给新的安装管理器看，PY_PYTHON 给旧版 py 启动器看，两个都设上才一致。".into());
    }
    notes.push(format!("以后用 pip 装的包会装进 {minor}；已经装在别的版本里的包还在原来的地方。"));
    Some(Plan { id: format!("default:{}", t.id), title: format!("统一用 Python {minor}"), user_path, vars, notes })
}

/// 指向这个 Python 的全局启动器所在的目录（安装管理器的 `Python\bin`）
fn shim_dir_for(ctx: &Ctx, t: &Inst) -> Option<PathBuf> {
    let candidates = ctx
        .sys
        .user
        .iter()
        .map(|e| e.dir.clone())
        .chain(std::env::var("LOCALAPPDATA").ok().map(|l| Path::new(&l).join("Python").join("bin")));
    for d in candidates {
        if let Some(target) = pathenv::shim_target(&d.join("python.exe")) {
            if pathenv::owner(&target, ctx.inv).is_some_and(|i| i.id == t.id) {
                return Some(d);
            }
        }
    }
    None
}

/// 这个组件提供的常用命令（它的 bins 目录里有的）
fn commands_of(ctx: &Ctx, t: &Inst) -> Vec<&'static CmdSpec> {
    let sys = Sys { user: t.bins.iter().map(|d| pathenv::Entry { raw: display_path(d), dir: d.clone() }).collect(), pathext: ctx.sys.pathext.clone(), ..Default::default() };
    let idx = ctx.index(&sys);
    COMMANDS.iter().filter(|c| c.kind == t.kind && !idx.find_all(c.name).is_empty()).collect()
}

fn plan_generic_default(ctx: &Ctx, t: &Inst) -> Option<Plan> {
    if t.host.is_some() || t.bins.is_empty() || t.py.is_some() {
        return None;
    }
    let cmds = commands_of(ctx, t);
    if cmds.is_empty() {
        return None;
    }
    let before = ctx.before();
    let is_t = |rs: &[Resolved], c: &CmdSpec| get(rs, c.name).inst.as_deref() == Some(t.id.as_str());
    if cmds.iter().all(|c| is_t(&before, c)) {
        return None;
    }
    let user_path = move_to_front(ctx.sys, &t.bins);
    let after = ctx.resolve(&ctx.sys.with_changes(&user_path, &[]));
    if !cmds.iter().all(|c| is_t(&after, c)) {
        return None;
    }
    Some(Plan { id: format!("default:{}", t.id), title: format!("把 {} 设为默认", t.name), user_path, vars: vec![], notes: COMMON_NOTES.map(String::from).to_vec() })
}

fn plan_add_path(ctx: &Ctx, t: &Inst) -> Option<Plan> {
    let dir = t.bins.first().filter(|d| d.is_dir())?;
    let key = norm_key(dir);
    if ctx.sys.machine.iter().chain(&ctx.sys.user).any(|e| norm_key(&e.dir) == key) {
        return None;
    }
    let mut user_path = ctx.sys.user_raw();
    user_path.push(display_path(dir));
    Some(Plan { id: format!("add-path:{}", t.id), title: format!("把 {} 加进 PATH", short_dir(dir)), user_path, vars: vec![], notes: COMMON_NOTES.map(String::from).to_vec() })
}

/// 目录的最后两段，例如 C:\Users\me\.cargo\bin → .cargo\bin
fn short_dir(d: &Path) -> String {
    let parts: Vec<String> = d.components().rev().take(2).map(|c| c.as_os_str().to_string_lossy().to_string()).collect();
    parts.into_iter().rev().collect::<Vec<_>>().join("\\")
}

// ---------------------------------------------------------------- 预览

/// 命令在一组解析结果里的白话版本
fn label(ctx: &Ctx, r: &Resolved) -> String {
    if r.file.is_none() {
        return "找不到".into();
    }
    if r.store_stub {
        return "应用商店占位程序".into();
    }
    let rt = r.runtime.as_deref().and_then(|id| ctx.inst(id));
    match (r.name, rt) {
        ("pip", Some(rt)) => format!("{} 的 pip", rt.minor().unwrap_or_else(|| "?".into())),
        ("python" | "py", Some(rt)) => rt.version.clone().unwrap_or_else(|| "未知版本".into()),
        _ => r.version.clone().unwrap_or_else(|| "未知版本".into()),
    }
}

pub fn preview(ctx: &Ctx, p: &Plan) -> EnvFixPreview {
    let before = ctx.before();
    let sim = ctx.sys.with_changes(&p.user_path, &p.vars);
    let after = ctx.resolve(&sim);
    let focus = p.id.strip_prefix("default:").and_then(|id| ctx.inst(id));
    let mut effects = Vec::new();
    for (b, a) in before.iter().zip(&after) {
        let (lb, la) = (label(ctx, b), label(ctx, a));
        let same_file = b.file == a.file;
        let shown = match focus {
            Some(t) if t.is_py_runtime() => ["python", "pip", "py"].contains(&b.name),
            Some(t) => pathenv::spec(b.name).is_some_and(|s| s.kind == t.kind) && b.file.is_some(),
            None => false,
        };
        if lb != la || !same_file || shown {
            let after = if lb == la && same_file { format!("{la}（不变）") } else { la };
            effects.push(EnvEffect { command: b.name.to_string(), before: lb, after });
        }
    }
    if focus.is_some_and(|t| t.is_py_runtime()) && ctx.inv.iter().any(|i| i.py.as_ref().is_some_and(|p| p.manager)) {
        let v = |s: &Sys| pathenv::manager_choice(s, ctx.inv).and_then(|i| i.version.clone()).unwrap_or_else(|| "没有".into());
        let (b, a) = (v(ctx.sys), v(&sim));
        let a = if a == b { format!("{a}（不变）") } else { a };
        effects.push(EnvEffect { command: "pymanager 的默认版本".into(), before: b, after: a });
    }
    EnvFixPreview {
        fix_id: p.id.clone(),
        title: p.title.clone(),
        path_before: ctx.sys.user_raw(),
        path_after: p.user_path.clone(),
        vars: p.vars.iter().map(|(n, v)| EnvVarChange { name: n.clone(), before: ctx.sys.user_vars.get(n).cloned(), after: v.clone() }).collect(),
        effects,
        notes: p.notes.clone(),
    }
}

// ---------------------------------------------------------------- 诊断

/// “设为默认”的修复动作 id（改完确实生效、而且现在还不是默认时才有）
pub fn default_fix(ctx: &Ctx, t: &Inst) -> Option<String> {
    plan(ctx, &format!("default:{}", t.id)).map(|p| p.id)
}

fn join_cn(items: &[String]) -> String {
    match items.len() {
        0 => String::new(),
        1 => items[0].clone(),
        n => format!("{} 和 {}", items[..n - 1].join("、"), items[n - 1]),
    }
}

fn first_n(items: &[String], n: usize) -> String {
    let mut s = items.iter().take(n).cloned().collect::<Vec<_>>().join("、");
    if items.len() > n {
        s.push_str(&format!(" 等 {} 个", items.len()));
    }
    s
}

pub fn diagnose(ctx: &Ctx) -> Vec<EnvIssue> {
    let before = ctx.before();
    let mut out = Vec::new();
    let has_manager = ctx.inv.iter().any(|i| i.py.as_ref().is_some_and(|p| p.manager));
    let py_fix = |t: &Inst, recommended: bool| -> Option<EnvFixOption> {
        let p = plan(ctx, &format!("default:{}", t.id))?;
        let minor = t.minor()?;
        let hint = if t.py.as_ref().is_some_and(|i| i.pm_default) {
            format!("把安装管理器的目录排到最前面，python、pip 都改用 {minor}。其他版本保留，项目里的 .venv 不受影响。")
        } else if p.vars.iter().any(|(_, v)| v.is_some()) {
            format!("把 {minor} 的目录排到最前面，并把默认版本设成 {minor}，py 也改用 {minor}。")
        } else {
            format!("把 {minor} 的目录排到最前面，python、pip 都改用 {minor}。")
        };
        Some(EnvFixOption { id: p.id, label: p.title, hint, recommended })
    };
    let runtimes: Vec<&Inst> = ctx.inv.iter().filter(|i| i.is_py_runtime()).collect();
    let preferred = runtimes
        .iter()
        .find(|i| i.py.as_ref().is_some_and(|p| p.pm_default))
        .or_else(|| runtimes.iter().max_by(|a, b| super::cmp_version(a.version.as_deref().unwrap_or(""), b.version.as_deref().unwrap_or(""))))
        .map(|i| i.id.clone());
    let fixes_for = |ids: &[&Inst]| -> Vec<EnvFixOption> {
        let mut v: Vec<EnvFixOption> = ids.iter().filter_map(|t| py_fix(t, Some(&t.id) == preferred.as_ref())).collect();
        v.sort_by_key(|f| !f.recommended);
        v
    };

    // python、pip、py 跑的不是同一个 Python
    let used: Vec<(&str, &Inst)> = ["python", "pip", "py"]
        .iter()
        .filter_map(|n| get(&before, n).runtime.as_deref().and_then(|id| ctx.inst(id)).map(|i| (*n, i)))
        .collect();
    let distinct: Vec<&Inst> = {
        let mut seen = HashSet::new();
        used.iter().filter(|(_, i)| seen.insert(i.id.clone())).map(|x| x.1).collect()
    };
    if distinct.len() > 1 {
        let names: Vec<String> = used.iter().map(|x| x.0.to_string()).collect();
        let groups: Vec<String> = distinct
            .iter()
            .map(|rt| {
                let cmds: Vec<&str> = used.iter().filter(|x| x.1.id == rt.id).map(|x| x.0).collect();
                format!("{} 用的是 {}", cmds.join("、"), rt.minor().unwrap_or_else(|| rt.name.clone()))
            })
            .collect();
        let mut detail = format!("{}。", groups.join("，"));
        if let Some((_, pip_rt)) = used.iter().find(|x| x.0 == "pip") {
            let others: Vec<&str> = used.iter().filter(|x| x.1.id != pip_rt.id).map(|x| x.0).collect();
            if !others.is_empty() {
                detail.push_str(&format!(
                    "pip 装的包进了 {}，用 {} 运行脚本时会找不到。",
                    pip_rt.minor().unwrap_or_default(),
                    others.join("、")
                ));
            }
        }
        let mut cands: Vec<&Inst> = distinct.clone();
        if let Some(p) = runtimes.iter().find(|i| Some(&i.id) == preferred.as_ref()) {
            if !cands.iter().any(|c| c.id == p.id) {
                cands.push(*p);
            }
        }
        out.push(EnvIssue {
            id: "python-mismatch".into(),
            level: Level::Warn,
            title: format!("{} 用的不是同一个 Python", join_cn(&names)),
            detail,
            fixes: fixes_for(&cands),
            install_id: None,
        });
    }

    // 敲 python 会打开应用商店
    let python = get(&before, "python");
    if python.store_stub {
        let file = python.file.as_deref().map(display_path).unwrap_or_default();
        let mut detail = format!("{file} 是 Windows 自带的占位程序。PATH 里排在它前面的目录没有真正的 Python，所以敲 python 会打开应用商店。");
        if runtimes.is_empty() {
            detail.push_str("电脑上没有找到装好的 Python。");
        }
        out.push(EnvIssue { id: "store-python".into(), level: Level::Warn, title: "敲 python 会打开应用商店".into(), detail, fixes: fixes_for(&runtimes), install_id: None });
    }

    // 旧版 py 启动器挡住了安装管理器的新版 py
    let py = get(&before, "py");
    if has_manager {
        if let Some(l) = py.inst.as_deref().and_then(|id| ctx.inst(id)).filter(|i| i.py.as_ref().is_some_and(|p| p.launcher)) {
            let file = py.file.as_deref().map(display_path).unwrap_or_default();
            out.push(EnvIssue {
                id: "old-launcher".into(),
                level: Level::Info,
                title: "旧版 py 启动器挡住了新版".into(),
                detail: format!("{file} 是旧版 Python 安装包带的启动器，排在安装管理器的新版 py 前面，py list、py install 这些新命令用不了。它在系统目录里，这里不改；卸载它就好。"),
                fixes: vec![],
                install_id: Some(l.id.clone()),
            });
        }
    }

    // 装了但终端里找不到
    for (rule, cmd, title, more) in [("rust", "cargo", "Rust 装了，但终端里找不到 cargo", "cargo、rustc"), ("go", "go", "Go 装了，但终端里找不到 go", "go")] {
        let Some(t) = ctx.inv.iter().find(|i| i.rule == rule) else { continue };
        if get(&before, cmd).file.is_some() {
            continue;
        }
        let Some(p) = plan_add_path(ctx, t) else { continue };
        let dir = t.bins.first().map(|d| display_path(d)).unwrap_or_default();
        out.push(EnvIssue {
            id: format!("{cmd}-missing"),
            level: Level::Info,
            title: title.into(),
            detail: format!("{} 装在 {dir}，这个目录不在 PATH 里，终端里敲 {more} 会提示找不到。", t.name),
            fixes: vec![EnvFixOption { id: p.id, label: p.title, hint: "加在你账户 PATH 的最后，不影响其他命令。".into(), recommended: true }],
            install_id: None,
        });
    }

    // 不存在、重复的目录
    let idx = ctx.index(ctx.sys);
    let (dead, dups) = idx.user_dead_and_dups();
    let machine_dead = idx.machine_dead();
    if !dead.is_empty() || !machine_dead.is_empty() {
        let n = dead.len() + machine_dead.len();
        let mut detail = String::new();
        if !dead.is_empty() {
            detail.push_str(&format!("{} 已经不存在了（可能是卸载软件时留下的），不影响使用。", first_n(&dead, 3)));
        }
        if !machine_dead.is_empty() {
            detail.push_str(&format!("系统 PATH 里的 {} 也不存在了；系统 PATH 要管理员权限才能改，这里不动。", first_n(&machine_dead, 3)));
        }
        let fixes = if dead.is_empty() {
            vec![]
        } else {
            vec![EnvFixOption { id: "remove-dead".into(), label: "从 PATH 里删掉它们".into(), hint: "只删你账户 PATH 里不存在的目录，其他不变。".into(), recommended: true }]
        };
        out.push(EnvIssue { id: "dead-path".into(), level: Level::Info, title: format!("PATH 里有 {n} 个已经不存在的目录"), detail, fixes, install_id: None });
    }
    if !dups.is_empty() {
        out.push(EnvIssue {
            id: "dup-path".into(),
            level: Level::Info,
            title: format!("PATH 里有 {} 个重复的目录", dups.len()),
            detail: format!("{} 前面已经出现过，重复的那条不起作用。", first_n(&dups, 3)),
            fixes: vec![EnvFixOption { id: "remove-dup".into(), label: "删掉重复的".into(), hint: "每个目录只留第一次出现的那条，命令解析结果不变。".into(), recommended: true }],
            install_id: None,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::envs::pathenv::tests::{py_machine, sys_of, touch};
    use crate::envs::Kind;

    const NO_PROBE: Probe = &|_, _| None;

    #[test]
    fn finds_python_mismatch_and_offers_both_versions() {
        let m = py_machine();
        let ctx = Ctx::new(&m.sys, &m.inv, NO_PROBE);
        let issues = diagnose(&ctx);
        let mm = issues.iter().find(|i| i.id == "python-mismatch").expect("应该诊断出不一致");
        assert_eq!(mm.title, "python、pip 和 py 用的不是同一个 Python");
        assert_eq!(mm.detail, "python、pip 用的是 3.11，py 用的是 3.14。pip 装的包进了 3.11，用 py 运行脚本时会找不到。");
        let ids: Vec<&str> = mm.fixes.iter().map(|f| f.id.as_str()).collect();
        assert_eq!(ids, ["default:py314", "default:py311"]);
        assert!(mm.fixes[0].recommended && !mm.fixes[1].recommended);
        let ol = issues.iter().find(|i| i.id == "old-launcher").unwrap();
        assert_eq!(ol.install_id.as_deref(), Some("pylauncher"));
    }

    #[test]
    fn default_314_uses_manager_shims_and_clears_vars() {
        let m = py_machine();
        let ctx = Ctx::new(&m.sys, &m.inv, NO_PROBE);
        let p = plan(&ctx, "default:py314").unwrap();
        assert_eq!(p.user_path[0], m.bin.display().to_string());
        assert_eq!(p.user_path.len(), m.sys.user.len());
        assert!(p.vars.is_empty(), "3.14 本来就是两边的默认版本：{:?}", p.vars);
        let pv = preview(&ctx, &p);
        let eff: Vec<(&str, &str, &str)> = pv.effects.iter().map(|e| (e.command.as_str(), e.before.as_str(), e.after.as_str())).collect();
        assert_eq!(
            eff,
            [
                ("python", "3.11.9", "3.14.6"),
                ("pip", "3.11 的 pip", "3.14 的 pip"),
                ("py", "3.14.6", "3.14.6（不变）"),
                ("pymanager 的默认版本", "3.14.6", "3.14.6（不变）"),
            ]
        );
    }

    #[test]
    fn default_311_sets_both_vars() {
        let m = py_machine();
        let ctx = Ctx::new(&m.sys, &m.inv, NO_PROBE);
        let p = plan(&ctx, "default:py311").unwrap();
        assert_eq!(&p.user_path[..2], &[m.p311.join("Scripts").display().to_string(), m.p311.display().to_string()]);
        assert_eq!(p.vars, [("PYTHON_MANAGER_DEFAULT".to_string(), Some("3.11".to_string())), ("PY_PYTHON".to_string(), Some("3.11".to_string()))]);
        // 改完以后再算：3.11 已经是默认，不再提供
        let after = m.sys.with_changes(&p.user_path, &p.vars);
        let ctx2 = Ctx::new(&after, &m.inv, NO_PROBE);
        assert!(plan(&ctx2, "default:py311").is_none());
        assert!(diagnose(&ctx2).iter().all(|i| i.id != "python-mismatch"));
        // 还能改回 3.14：把两个变量删掉
        let back = plan(&ctx2, "default:py314").unwrap();
        assert_eq!(back.vars, [("PYTHON_MANAGER_DEFAULT".to_string(), None), ("PY_PYTHON".to_string(), None)]);
    }

    #[test]
    fn machine_path_wins_so_no_default_offered() {
        let t = tempfile::tempdir().unwrap();
        let (sysnode, mine) = (t.path().join("nodejs"), t.path().join("mynode"));
        touch(&sysnode.join("node.exe"));
        touch(&mine.join("node.exe"));
        let sys = sys_of(&[&sysnode], &[&mine]);
        let node = |id: &str, dir: &Path| Inst { id: id.into(), kind: Kind::Node, name: id.into(), owns: vec![dir.to_path_buf()], bins: vec![dir.to_path_buf()], ..Default::default() };
        let inv = vec![node("sys", &sysnode), node("mine", &mine)];
        let ctx = Ctx::new(&sys, &inv, NO_PROBE);
        assert!(default_fix(&ctx, &inv[1]).is_none(), "系统 PATH 排在前面，改用户 PATH 压不过它");
        assert!(default_fix(&ctx, &inv[0]).is_none(), "已经是默认");

        // 两个都在用户 PATH 里时可以切换
        let sys = sys_of(&[], &[&sysnode, &mine]);
        let ctx = Ctx::new(&sys, &inv, NO_PROBE);
        let p = plan(&ctx, "default:mine").unwrap();
        assert_eq!(p.user_path, [mine.display().to_string(), sysnode.display().to_string()]);
    }

    #[test]
    fn add_path_dead_and_duplicates() {
        let t = tempfile::tempdir().unwrap();
        let (a, cargo, gone) = (t.path().join("a"), t.path().join(".cargo").join("bin"), t.path().join("gone"));
        touch(&a.join("x.exe"));
        touch(&cargo.join("cargo.exe"));
        let sys = sys_of(&[&a], &[&gone, &a, &a]);
        let rust = Inst { id: "rust".into(), rule: "rust", kind: Kind::Rust, name: "Rust 1.99.1".into(), bins: vec![cargo.clone()], owns: vec![cargo.clone()], ..Default::default() };
        let inv = vec![rust];
        let ctx = Ctx::new(&sys, &inv, NO_PROBE);
        let issues = diagnose(&ctx);
        let ids: Vec<&str> = issues.iter().map(|i| i.id.as_str()).collect();
        assert_eq!(ids, ["cargo-missing", "dead-path", "dup-path"]);
        assert_eq!(issues[0].fixes[0].label, r"把 .cargo\bin 加进 PATH");

        let add = plan(&ctx, "add-path:rust").unwrap();
        assert_eq!(add.user_path.last().unwrap(), &cargo.display().to_string());
        let pv = preview(&ctx, &add);
        assert_eq!(pv.effects, [EnvEffect { command: "cargo".into(), before: "找不到".into(), after: "未知版本".into() }]);

        assert_eq!(plan(&ctx, "remove-dead").unwrap().user_path, [a.display().to_string(), a.display().to_string()]);
        // 用户 PATH 里的 a 都和系统 PATH 重复；不存在的目录归 remove-dead 管
        assert_eq!(plan(&ctx, "remove-dup").unwrap().user_path, [gone.display().to_string()]);
        assert!(plan(&ctx, "nonsense").is_none());
    }
}
