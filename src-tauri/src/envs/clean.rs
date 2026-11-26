//! 删除清理项。删之前按 `Target` 重新核对每个路径，有一个不对就整项不删；删的时候不跟随符号链接和目录联接。

use std::fs;
use std::io;
use std::os::windows::fs::MetadataExt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use super::cleanup::{self, Rule, Target};
use super::inventory::is_reparse;
use super::sizes::size_of;
use super::EnvCleanResult;
use crate::util::{display_path, is_within};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const DIRECTORY: u32 = 0x10;
const TOOL_TIMEOUT: Duration = Duration::from_secs(600);

fn same(a: &Path, b: &Path) -> bool {
    is_within(a, b) && is_within(b, a)
}

/// 删除前核对一个（存在的）路径：在 `root` 里面且不是 root 本身、从 root 到它一路上没有链接、名字和标志文件还符合规则。
pub fn check(t: &Target, p: &Path) -> Result<(), String> {
    let shown = display_path(p);
    let outside = || format!("{shown} 不在允许清理的位置，没有删");
    if !is_within(p, &t.root) || same(p, &t.root) {
        return Err(outside());
    }
    // 链接指向的地方可能在项目外面
    let meta = fs::symlink_metadata(p).map_err(|e| format!("{shown} 读不到：{e}"))?;
    let mut a = p;
    loop {
        let m = fs::symlink_metadata(a).map_err(|e| format!("{} 读不到：{e}", display_path(a)))?;
        if is_reparse(&m) {
            return Err(format!("{} 是链接，没有删", display_path(a)));
        }
        if same(a, &t.root) {
            break;
        }
        a = a.parent().ok_or_else(outside)?;
    }
    let name = p.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
    let parent = p.parent().unwrap_or(p);
    let ok = match t.rule {
        Rule::TestDir => meta.is_dir() && same(parent, &t.root) && super::testdirs::kind(p).is_some(),
        Rule::TestCache => meta.is_dir() && super::testdirs::valid_cache(p),
        Rule::Artifact => meta.is_dir() && cleanup::artifact_rule(&name, parent, p).is_some(),
        Rule::Package => meta.is_file() && cleanup::is_package_file(&name),
        Rule::Incremental => meta.is_dir() && parent.file_name().is_some_and(|n| n.eq_ignore_ascii_case("incremental")),
        Rule::Tool => meta.is_dir() && cleanup::is_tool_dir(&name, parent),
        Rule::Global => same(parent, &t.root),
        Rule::Cache => meta.is_dir() && t.paths.iter().any(|q| same(q, p)),
    };
    if ok {
        Ok(())
    } else {
        Err(format!("{shown} 和扫描时不一样了，没有删。请重新扫描"))
    }
}

fn retry(f: impl Fn() -> io::Result<()>) -> io::Result<()> {
    let mut r = f();
    for _ in 0..3 {
        if r.is_ok() {
            break;
        }
        thread::sleep(Duration::from_millis(50));
        r = f();
    }
    r
}

/// 删文件或文件夹：遇到链接只删链接本身，只读文件先去掉只读，`keep` 里的东西留着。删不掉的记进 `failed`。
fn remove(p: &Path, keep: &[PathBuf], failed: &mut Vec<(PathBuf, io::Error)>) {
    if keep.iter().any(|k| is_within(p, k)) {
        return;
    }
    let Ok(m) = fs::symlink_metadata(p) else { return };
    let dir = m.file_attributes() & DIRECTORY != 0;
    if dir && !is_reparse(&m) {
        let before = failed.len();
        match fs::read_dir(p) {
            Ok(rd) => rd.flatten().for_each(|e| remove(&e.path(), keep, failed)),
            Err(e) => return failed.push((p.into(), e)),
        }
        if failed.len() == before && !keep.iter().any(|k| is_within(k, p)) {
            if let Err(e) = retry(|| fs::remove_dir(p)) {
                failed.push((p.into(), e));
            }
        }
        return;
    }
    let del = || if dir { fs::remove_dir(p) } else { fs::remove_file(p) };
    let mut r = del();
    if r.is_err() && m.permissions().readonly() {
        let mut perm = m.permissions();
        perm.set_readonly(false);
        if fs::set_permissions(p, perm).is_ok() {
            r = del();
        }
    }
    if r.is_err() {
        r = retry(del);
    }
    if let Err(e) = r {
        failed.push((p.into(), e));
    }
}

fn failure_text(failed: &[(PathBuf, io::Error)]) -> String {
    let (p, e) = &failed[0];
    let why = match e.raw_os_error() {
        Some(32 | 33) => "被其他程序占用".to_string(),
        Some(5) => "被占用或没有权限".to_string(),
        _ => e.to_string(),
    };
    if failed.len() == 1 {
        format!("{} 删不掉（{why}）", display_path(p))
    } else {
        format!("有 {} 项删不掉，例如 {}（{why}）", failed.len(), display_path(p))
    }
}

/// 运行缓存的官方清理命令，不开窗口，最多等 10 分钟
fn run_tool(prog: &Path, args: &[String]) -> Result<(), String> {
    let name = prog.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let mut child = Command::new(prog)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|e| format!("运行 {name} 失败：{e}"))?;
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(st)) if st.success() => return Ok(()),
            Ok(Some(st)) => return Err(format!("{name} {} 出错了（返回 {}）", args.join(" "), st.code().unwrap_or(-1))),
            Ok(None) if start.elapsed() > TOOL_TIMEOUT => {
                let _ = child.kill();
                return Err(format!("{name} {} 10 分钟还没结束", args.join(" ")));
            }
            Ok(None) => thread::sleep(Duration::from_millis(200)),
            Err(e) => return Err(e.to_string()),
        }
    }
}

/// 清理一项。`busy(项目 id)` 为真（项目正在迁移）时不动；`keep` 里的东西（本程序的数据目录）不删。
pub fn clean(t: &Target, busy: &dyn Fn(i64) -> bool, keep: &[PathBuf]) -> EnvCleanResult {
    let usage = matches!(t.rule, Rule::TestDir | Rule::TestCache).then(super::testdirs::Usage::read);
    clean_with_usage(t, busy, keep, usage.as_ref())
}

pub fn clean_with_usage(t: &Target, busy: &dyn Fn(i64) -> bool, keep: &[PathBuf], usage: Option<&super::testdirs::Usage>) -> EnvCleanResult {
    let result = |freed: u64, error: Option<String>| EnvCleanResult { id: t.id.clone(), ok: error.is_none(), freed, error };
    if t.project.is_some_and(busy) {
        return result(0, Some("这个项目正在迁移，等迁移结束再清理".into()));
    }
    let paths: Vec<&PathBuf> = t.paths.iter().filter(|p| fs::symlink_metadata(p).is_ok()).collect();
    if paths.is_empty() {
        return result(0, None);
    }
    if let Some(e) = paths.iter().find_map(|p| check(t, p).err()) {
        return result(0, Some(e));
    }
    if matches!(t.rule, Rule::TestDir | Rule::TestCache) {
        let checked = usage.ok_or_else(|| "没有运行状态快照，本次没有删除".to_string()).and_then(|u| super::testdirs::guard(t, u));
        if let Err(e) = checked { return result(0, Some(e)); }
    }
    let never = || false;
    let measure = || paths.iter().map(|p| size_of(p, &[], &never)).sum::<u64>();
    let before = measure();
    let mut tool_error = None;
    if let Some((prog, args)) = &t.command {
        match run_tool(prog, args) {
            Ok(()) => return result(before.saturating_sub(measure()), None),
            // 命令不好使就直接删文件夹
            Err(e) => tool_error = Some(e),
        }
    }
    let mut failed = Vec::new();
    for p in &paths {
        remove(p, keep, &mut failed);
    }
    let freed = before.saturating_sub(measure());
    if failed.is_empty() {
        return result(freed, None);
    }
    let text = failure_text(&failed);
    result(freed, Some(match tool_error {
        Some(e) => format!("{e}；改为直接删除，{text}"),
        None => text,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::envs::sizes::tests::{junction, put};
    use std::os::windows::fs::OpenOptionsExt;

    fn target(rule: Rule, root: &Path, paths: &[PathBuf]) -> Target {
        Target { id: "x".into(), rule, project: Some(1), root: root.into(), paths: paths.to_vec(), command: None }
    }

    fn idle(_: i64) -> bool {
        false
    }

    fn run(t: &Target) -> EnvCleanResult {
        clean(t, &idle, &[])
    }

    #[test]
    fn deletes_folder_without_following_links() {
        let tmp = tempfile::tempdir().unwrap();
        let (proj, outside) = (tmp.path().join("proj"), tmp.path().join("outside"));
        put(&proj.join("package.json"), 2);
        let nm = proj.join("node_modules");
        put(&nm.join("a.js"), 100);
        put(&nm.join("sub").join("b.js"), 20);
        put(&nm.join("ro.txt"), 5);
        let mut perm = fs::metadata(nm.join("ro.txt")).unwrap().permissions();
        perm.set_readonly(true);
        fs::set_permissions(nm.join("ro.txt"), perm).unwrap();
        put(&outside.join("keep.txt"), 1000);
        junction(&nm.join("linked"), &outside);

        let r = run(&target(Rule::Artifact, &proj, &[nm.clone()]));
        assert_eq!(r, EnvCleanResult { id: "x".into(), ok: true, freed: 125, error: None });
        assert!(!nm.exists());
        assert!(outside.join("keep.txt").is_file(), "联接指向的文件不能被删");
        assert!(proj.join("package.json").is_file());
    }

    #[test]
    fn refuses_paths_outside_root_or_the_root_itself() {
        let tmp = tempfile::tempdir().unwrap();
        let (proj, other) = (tmp.path().join("proj"), tmp.path().join("other"));
        put(&proj.join("package.json"), 1);
        put(&proj.join("node_modules").join("a"), 1);
        put(&other.join("package.json"), 1);
        put(&other.join("node_modules").join("a"), 1);
        for p in [other.join("node_modules"), proj.clone(), tmp.path().to_path_buf()] {
            let r = run(&target(Rule::Artifact, &proj, &[proj.join("node_modules"), p.clone()]));
            assert!(!r.ok && r.error.as_deref().unwrap().contains("不在允许清理的位置"), "{p:?} {r:?}");
        }
        assert!(proj.join("node_modules").join("a").is_file(), "有一个路径不对，整项都不删");
        assert!(other.join("node_modules").join("a").is_file());
    }

    #[test]
    fn refuses_links_on_the_way() {
        let tmp = tempfile::tempdir().unwrap();
        let (proj, outside) = (tmp.path().join("proj"), tmp.path().join("outside"));
        put(&outside.join("package.json"), 1);
        put(&outside.join("node_modules").join("x.js"), 10);
        put(&proj.join("package.json"), 1);
        junction(&proj.join("linked"), &outside);
        let r = run(&target(Rule::Artifact, &proj, &[proj.join("linked").join("node_modules")]));
        assert!(r.error.as_deref().unwrap().contains("是链接"), "{r:?}");
        assert!(outside.join("node_modules").join("x.js").is_file());

        // 要删的东西本身是链接也不行
        junction(&proj.join("node_modules"), &outside.join("node_modules"));
        let r = run(&target(Rule::Artifact, &proj, &[proj.join("node_modules")]));
        assert!(r.error.as_deref().unwrap().contains("是链接"), "{r:?}");
        assert!(outside.join("node_modules").join("x.js").is_file());

        // root 本身是链接也不行
        let r = run(&target(Rule::Global, &proj.join("linked"), &[proj.join("linked").join("package.json")]));
        assert!(r.error.as_deref().unwrap().contains("是链接"), "{r:?}");
        assert!(outside.join("package.json").is_file());
    }

    #[test]
    fn refuses_when_things_no_longer_match_the_rule() {
        let tmp = tempfile::tempdir().unwrap();
        let p = tmp.path().join("proj");
        put(&p.join("node_modules").join("a"), 1); // 没有 package.json
        put(&p.join("dist").join("说明.txt"), 1);
        put(&p.join("dist").join("app-1.0.0.exe"), 1);
        put(&p.join("target").join("debug").join("deps").join("x-1").join("f"), 1);
        put(&p.join("cache").join("sub").join("v1").join("f"), 1);
        let cases = [
            target(Rule::Artifact, &p, &[p.join("node_modules")]),
            target(Rule::Package, &p.join("dist"), &[p.join("dist").join("说明.txt")]),
            target(Rule::Package, &p, &[p.join("dist")]),
            target(Rule::Incremental, &p.join("target"), &[p.join("target").join("debug").join("deps").join("x-1")]),
            target(Rule::Tool, &p, &[p.join("dist")]),
            target(Rule::Global, &p.join("cache"), &[p.join("cache").join("sub").join("v1")]),
        ];
        for t in &cases {
            let r = run(t);
            assert!(r.error.as_deref().unwrap().contains("和扫描时不一样了"), "{t:?} {r:?}");
            assert!(t.paths[0].exists());
        }
        // 对的那个能删
        assert!(run(&target(Rule::Package, &p.join("dist"), &[p.join("dist").join("app-1.0.0.exe")])).ok);
        assert!(!p.join("dist").join("app-1.0.0.exe").exists());
    }

    #[test]
    fn refuses_while_project_is_migrating() {
        let tmp = tempfile::tempdir().unwrap();
        let p = tmp.path().join("proj");
        put(&p.join("package.json"), 1);
        put(&p.join("node_modules").join("a"), 1);
        let r = clean(&target(Rule::Artifact, &p, &[p.join("node_modules")]), &|id| id == 1, &[]);
        assert!(r.error.as_deref().unwrap().contains("正在迁移"), "{r:?}");
        assert!(p.join("node_modules").join("a").is_file());
    }

    #[test]
    fn reports_locked_files_and_deletes_the_rest() {
        let tmp = tempfile::tempdir().unwrap();
        let p = tmp.path().join("proj");
        put(&p.join("package.json"), 1);
        let nm = p.join("node_modules");
        put(&nm.join("free.js"), 100);
        put(&nm.join("busy.node"), 7);
        let _lock = fs::OpenOptions::new().read(true).share_mode(0).open(nm.join("busy.node")).unwrap();
        let r = run(&target(Rule::Artifact, &p, &[nm.clone()]));
        assert!(!r.ok);
        assert_eq!(r.freed, 100);
        let e = r.error.unwrap();
        assert!(e.contains("busy.node 删不掉（被其他程序占用）"), "{e}");
        assert!(!nm.join("free.js").exists());
    }

    #[test]
    fn keeps_app_data() {
        let tmp = tempfile::tempdir().unwrap();
        let p = tmp.path().join("proj").join("src-tauri");
        put(&p.join("Cargo.toml"), 1);
        let t = p.join("target");
        put(&t.join("debug").join("app.exe"), 50);
        put(&t.join("debug").join("data").join("projects.db"), 9);
        put(&t.join("release").join("x"), 5);
        let r = clean(&target(Rule::Artifact, &p, &[t.clone()]), &idle, &[t.join("debug").join("data")]);
        assert_eq!((r.ok, r.freed), (true, 55), "{r:?}");
        assert!(t.join("debug").join("data").join("projects.db").is_file());
        assert!(!t.join("debug").join("app.exe").exists() && !t.join("release").exists());
    }

    #[test]
    fn cache_command_or_fallback() {
        let tmp = tempfile::tempdir().unwrap();
        let c = tmp.path().join("npm-cache");
        put(&c.join("_cacache").join("x"), 30);
        let mut t = Target { id: "c-npm".into(), rule: Rule::Cache, project: None, root: tmp.path().into(), paths: vec![c.clone()], command: None };

        // 命令成功：交给命令，不自己删
        let cmd = PathBuf::from(std::env::var("ComSpec").unwrap_or_else(|_| r"C:\Windows\System32\cmd.exe".into()));
        t.command = Some((cmd, vec!["/c".into(), "exit".into(), "0".into()]));
        assert_eq!(run(&t), EnvCleanResult { id: "c-npm".into(), ok: true, freed: 0, error: None });
        assert!(c.join("_cacache").join("x").is_file());

        // 命令跑不起来：直接删文件夹
        t.command = Some((tmp.path().join("no-such-npm.exe"), vec!["cache".into()]));
        assert_eq!(run(&t), EnvCleanResult { id: "c-npm".into(), ok: true, freed: 30, error: None });
        assert!(!c.exists());

        // 已经不在了：什么也不做
        assert_eq!(run(&t), EnvCleanResult { id: "c-npm".into(), ok: true, freed: 0, error: None });
    }
}
