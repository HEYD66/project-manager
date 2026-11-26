//! 项目根目录下的测试副本。名称只用于发现候选，不证明内容重复或已经废弃。
//! 整份目录默认不选；进程、脚本引用和同组最新副本受保护。浏览器缓存另列。

use std::collections::HashMap;
use std::fs;
use std::io::Read;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use super::cleanup::{Project, Rule, Target};
use super::inventory::is_reparse;
use super::{EnvStale, EnvTestDir, StaleKind};
use crate::util::{display_path, is_within, mtime_string, CREATE_NO_WINDOW};

const CACHE_NAMES: &[&str] = &["Cache", "Code Cache", "GPUCache", "DawnGraphiteCache", "DawnWebGPUCache"];
const MAX_SOURCE_FILES: usize = 2000;
const MAX_SOURCE_DIRS: usize = 300;
const MAX_SOURCE_BYTES: u64 = 16 * 1024 * 1024;

#[derive(Default)]
pub struct Scan {
    pub dirs: Vec<EnvTestDir>,
    pub stale: Vec<EnvStale>,
    pub targets: Vec<Target>,
}

/// 只保留内存中的进程路径/命令行，不记录命令内容（可能含凭据）。
pub struct Usage {
    commands: Vec<String>,
    complete: bool,
}

impl Usage {
    pub fn read() -> Self {
        let file = PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into()))
            .join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
        let script = "[Console]::OutputEncoding=[Text.UTF8Encoding]::new(); $ErrorActionPreference='Stop'; @(Get-CimInstance Win32_Process | Where-Object { $_.CommandLine -or $_.ExecutablePath } | ForEach-Object { [string]$_.ExecutablePath; [string]$_.CommandLine }) | ConvertTo-Json -Compress";
        let spawn = Command::new(file).args(["-NoProfile", "-NonInteractive", "-Command", script])
            .stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).creation_flags(CREATE_NO_WINDOW).spawn();
        let Ok(mut child) = spawn else { return Self { commands: vec![], complete: false } };
        // 同时读管道，避免进程命令行很多时写满管道、子进程永远不退出。
        let stdout = child.stdout.take().unwrap();
        let reader = std::thread::spawn(move || {
            let mut bytes = Vec::new();
            stdout.take(4 * 1024 * 1024 + 1).read_to_end(&mut bytes).map(|_| bytes)
        });
        let start = Instant::now();
        let ok = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status.success(),
                Ok(None) if start.elapsed() < Duration::from_secs(6) => std::thread::sleep(Duration::from_millis(25)),
                _ => { let _ = child.kill(); let _ = child.wait(); break false; }
            }
        };
        let bytes = reader.join().ok().and_then(Result::ok).unwrap_or_default();
        let parsed = if ok && bytes.len() <= 4 * 1024 * 1024 { serde_json::from_slice::<Vec<String>>(&bytes).ok() } else { None };
        match parsed {
            Some(commands) => Self { commands: commands.into_iter().map(|s| normalize(&s)).collect(), complete: true },
            None => Self { commands: vec![], complete: false },
        }
    }

    fn active(&self, dir: &Path) -> bool {
        let path = normalize(&display_path(dir));
        let name = dir.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
        self.commands.iter().any(|s| mentions(s, &path) || mentions(s, &name))
    }
}

fn normalize(s: &str) -> String {
    s.to_lowercase().replace('/', "\\").replace("\\\\", "\\")
}

/// 必须匹配完整目录名，v2 不能匹配 v20；允许路径分隔符、引号、脚本插值等边界。
fn mentions(text: &str, needle: &str) -> bool {
    let word = |c: char| c.is_alphanumeric() || matches!(c, '-' | '_' | '.');
    text.match_indices(needle).any(|(i, _)| {
        !text[..i].chars().next_back().is_some_and(word)
            && !text[i + needle.len()..].chars().next().is_some_and(word)
    })
}

fn plain_dir(p: &Path) -> bool {
    fs::symlink_metadata(p).is_ok_and(|m| m.is_dir() && !is_reparse(&m))
}

/// 只认带独立 test 词段的 profile / tool / regression，并复核结构；不把普通源码当测试垃圾。
pub fn kind(p: &Path) -> Option<&'static str> {
    if !plain_dir(p) || p.join(".git").exists() { return None; }
    let name = p.file_name()?.to_string_lossy().to_lowercase();
    let words: Vec<_> = name.split(['-', '_', '.']).collect();
    if !words.contains(&"test") && !words.contains(&"tests") { return None; }
    if words.contains(&"profile") && is_profile_data(p) {
        return Some("profile");
    }
    if (words.contains(&"tool") || words.contains(&"regression")) && p.join("package.json").is_file() && p.join("main.js").is_file() {
        return Some("tool");
    }
    None
}

fn is_profile_data(p: &Path) -> bool {
    let indexed = plain_dir(&p.join("IndexedDB"));
    let local = plain_dir(&p.join("Local Storage"));
    (indexed || local) && (indexed && local || p.join("Preferences").is_file())
}

fn group_key(name: &str) -> (String, u64, u64) {
    let mut base = name.to_lowercase();
    let mut revision = 1;
    if let Some((left, right)) = base.rsplit_once("-v") {
        if let Ok(n) = right.parse::<u64>() { revision = n; base = left.to_string(); }
    }
    let mut date = 0;
    if let Some((left, right)) = base.rsplit_once('-') {
        if right.len() == 8 && right.bytes().all(|b| b.is_ascii_digit()) {
            date = right.parse().unwrap_or(0); base = left.to_string();
        }
    }
    (base, date, revision)
}

fn candidates(p: &Project) -> Vec<PathBuf> {
    if !plain_dir(&p.root) { return vec![]; }
    let mut paths: Vec<_> = fs::read_dir(&p.root).into_iter().flatten().flatten().map(|e| e.path())
        .filter(|path| !p.exclude.iter().any(|x| is_within(path, x) || is_within(x, path)) && kind(path).is_some()).collect();
    paths.sort();
    paths
}

/// 有限范围内查本项目的脚本引用；不读 profile 内容，也不扫描依赖、仓库历史或二进制。
fn references(root: &Path, dirs: &[PathBuf]) -> (HashMap<PathBuf, String>, bool) {
    let mut found = HashMap::new();
    let mut stack = vec![(root.to_path_buf(), 0)];
    let (mut files, mut visited, mut bytes) = (0, 0, 0);
    while let Some((dir, depth)) = stack.pop() {
        visited += 1;
        if visited > MAX_SOURCE_DIRS { return (found, false); }
        let Ok(rd) = fs::read_dir(&dir) else { return (found, false) };
        for entry in rd {
            let Ok(e) = entry else { return (found, false) };
            let Ok(m) = e.metadata() else { return (found, false) };
            if is_reparse(&m) { continue; }
            let path = e.path();
            let name = e.file_name().to_string_lossy().to_lowercase();
            if m.is_dir() {
                if name.starts_with('.') || ["node_modules", "target", "dist", "out", "build", "resources", "locales"].contains(&name.as_str())
                    || is_profile_data(&path) { continue; }
                if depth >= 3 { return (found, false); }
                stack.push((path, depth + 1));
                continue;
            }
            let ext = path.extension().and_then(|s| s.to_str()).unwrap_or("").to_lowercase();
            if !["js", "cjs", "mjs", "ts", "tsx", "json", "ps1", "cmd", "bat", "py"].contains(&ext.as_str()) { continue; }
            files += 1; bytes += m.len();
            if files > MAX_SOURCE_FILES || bytes > MAX_SOURCE_BYTES || m.len() > 1024 * 1024 { return (found, false); }
            let Ok(file) = fs::File::open(&path) else { return (found, false) };
            let mut content = Vec::new();
            if file.take(1024 * 1024 + 1).read_to_end(&mut content).is_err() || content.len() > 1024 * 1024 { return (found, false); }
            // 不猜测无法解码脚本里的引用。
            let Ok(content) = std::str::from_utf8(&content) else { return (found, false) };
            let text = normalize(content);
            for candidate in dirs {
                let name = candidate.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
                if mentions(&text, &name) { found.entry(candidate.clone()).or_insert_with(|| display_path(&path)); }
            }
        }
    }
    (found, true)
}

pub fn scan_with_usage(p: &Project, usage: &Usage) -> Scan {
    let paths = candidates(p);
    let (refs, complete) = references(&p.root, &paths);
    let mut latest: HashMap<String, ((u64, u64), PathBuf)> = HashMap::new();
    for path in &paths {
        let (group, date, revision) = group_key(&path.file_name().unwrap().to_string_lossy());
        let value = latest.entry(group).or_insert(((date, revision), path.clone()));
        if (date, revision) > value.0 { *value = ((date, revision), path.clone()); }
    }
    let mut out = Scan::default();
    for path in paths {
        let Some(dir_kind) = kind(&path) else { continue };
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let (group, _, _) = group_key(&name);
        let active = usage.active(&path);
        let (status, reason) = if active {
            ("inUse", "运行中的程序正在使用这个目录，先关闭对应程序".to_string())
        } else if let Some(source) = refs.get(&path) {
            ("referenced", format!("本项目脚本仍引用它：{source}"))
        } else if !usage.complete || !complete {
            ("unknown", "进程或脚本检查未完成，无法判断使用情况，本次不提供整份删除".into())
        } else if latest.get(&group).is_some_and(|(_, latest)| latest == &path) {
            ("latest", "按目录名的日期和 v 序号保留同组最新一份".into())
        } else {
            ("candidate", "未发现运行占用或本项目脚本直接引用；未检查其他项目和动态路径，不代表内容重复，请确认数据已不需要".into())
        };
        let id = format!("test-{}-{}", p.id, name.to_lowercase());
        out.dirs.push(EnvTestDir {
            id: id.clone(), project_id: p.id, name: name.clone(), path: display_path(&path), group,
            kind: dir_kind.into(), modified_at: fs::metadata(&path).ok().and_then(|m| mtime_string(&m)),
            bytes: None, status: status.into(), reason,
        });
        // 保护项也保留目标，以便“打开位置”和后台算大小；删除入口再次复核。
        out.targets.push(Target { id, rule: Rule::TestDir, project: Some(p.id), root: p.root.clone(), paths: vec![path.clone()], command: None });
        if dir_kind == "profile" && !active && usage.complete {
            let caches: Vec<_> = CACHE_NAMES.iter().map(|n| path.join(n)).filter(|p| plain_dir(p)).collect();
            if !caches.is_empty() {
                let id = format!("test-cache-{}-{}", p.id, name.to_lowercase());
                out.stale.push(EnvStale { id: id.clone(), kind: StaleKind::Tool, project_id: Some(p.id), name: format!("浏览器缓存（{name}）"),
                    path: display_path(&path), files: caches.iter().map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect(),
                    bytes: None, reason: "只清浏览器缓存，保留登录、设置、IndexedDB 和 Local Storage；下次运行会重建缓存".into() });
                out.targets.push(Target { id, rule: Rule::TestCache, project: Some(p.id), root: p.root.clone(), paths: caches, command: None });
            }
        }
    }
    out
}

pub fn scan_projects(ps: &[Project]) -> Scan {
    if !ps.iter().any(|p| !candidates(p).is_empty()) { return Scan::default(); }
    let usage = Usage::read();
    let mut out = Scan::default();
    for p in ps {
        if candidates(p).is_empty() { continue; }
        let s = scan_with_usage(p, &usage);
        out.dirs.extend(s.dirs); out.stale.extend(s.stale); out.targets.extend(s.targets);
    }
    out
}

pub fn valid_cache(p: &Path) -> bool {
    let Some(profile) = p.parent() else { return false };
    kind(profile) == Some("profile") && CACHE_NAMES.iter().any(|n| p.file_name().is_some_and(|s| s.eq_ignore_ascii_case(n)))
}

/// 删除前使用新快照重新查占用、引用和最新副本；不能用打开弹窗时的旧状态授权删除。
pub fn guard(t: &Target, usage: &Usage) -> Result<(), String> {
    if !usage.complete { return Err("无法检查运行中的程序，本次没有删除，请稍后重新扫描".into()); }
    let p = Project { id: t.project.unwrap_or(0), name: String::new(), root: t.root.clone(), exclude: vec![] };
    if t.rule == Rule::TestDir {
        let fresh = scan_with_usage(&p, usage);
        if let Some(dir) = fresh.dirs.iter().find(|d| d.id == t.id && t.paths == [PathBuf::from(&d.path)]) {
            if dir.status == "candidate" { return Ok(()); }
            return Err(format!("{}：{}，没有删", dir.name, dir.reason));
        }
        return Err("测试目录与扫描时不一致，请重新扫描".into());
    }
    for cache in &t.paths {
        let profile = cache.parent().ok_or("缓存路径不正确")?;
        if usage.active(profile) { return Err("这个测试目录正在使用，先关闭对应程序再清缓存".into()); }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::clean::{check, clean_with_usage};
    use super::super::sizes::{size_of, tests::{junction, put}};

    fn idle() -> Usage { Usage { commands: vec![], complete: true } }
    fn project(root: &Path) -> Project { Project { id: 7, name: "项目".into(), root: root.into(), exclude: vec![] } }
    fn profile(root: &Path, name: &str) -> PathBuf {
        let p = root.join(name);
        put(&p.join(r"Cache\data"), 100);
        put(&p.join(r"Code Cache\data"), 50);
        put(&p.join(r"IndexedDB\mail"), 300);
        put(&p.join(r"Local Storage\account"), 40);
        put(&p.join("Preferences"), 20);
        p
    }

    #[test]
    fn finds_test_copies_and_keeps_latest_without_claiming_duplicates() {
        let tmp = tempfile::tempdir().unwrap();
        profile(tmp.path(), "mailbox-local-api-test-profile-20261015");
        profile(tmp.path(), "mailbox-local-api-test-profile-20261015-v2");
        profile(tmp.path(), "mailbox-local-api-test-profile-20261015-v5");
        profile(tmp.path(), "normal-profile");
        let s = scan_with_usage(&project(tmp.path()), &idle());
        assert_eq!(s.dirs.len(), 3);
        assert_eq!(s.dirs.iter().filter(|d| d.status == "candidate").count(), 2);
        assert!(s.dirs.iter().any(|d| d.name.ends_with("-v5") && d.status == "latest"));
        assert_eq!(s.stale.len(), 3, "每份数据的缓存可以单独清理");
        assert!(s.stale.iter().all(|s| s.files == ["Cache", "Code Cache"]));
    }

    #[test]
    fn name_alone_cannot_turn_source_or_unrelated_data_into_cleanup_targets() {
        let tmp = tempfile::tempdir().unwrap();
        put(&tmp.path().join(r"app-test-profile-v1\source.ts"), 20);
        let repo = profile(tmp.path(), "app-test-profile-v2");
        put(&repo.join(".git"), 1);
        assert!(scan_with_usage(&project(tmp.path()), &idle()).dirs.is_empty());
    }

    #[test]
    fn detects_exact_process_path_and_rechecks_before_delete() {
        let tmp = tempfile::tempdir().unwrap();
        let old = profile(tmp.path(), "app-test-profile-20261015-v2");
        profile(tmp.path(), "app-test-profile-20261015-v20");
        let initial = scan_with_usage(&project(tmp.path()), &idle());
        let target = initial.targets.iter().find(|t| t.rule == Rule::TestDir && t.paths == [old.clone()]).unwrap();
        let active = Usage { commands: vec![normalize(&format!("electron.exe --user-data-dir=\"{}\"", old.display()))], complete: true };
        let scan = scan_with_usage(&project(tmp.path()), &active);
        assert!(scan.dirs.iter().any(|d| d.name.ends_with("-v2") && d.status == "inUse"));
        assert!(scan.dirs.iter().any(|d| d.name.ends_with("-v20") && d.status == "latest"));
        let r = clean_with_usage(target, &|_| false, &[], Some(&active));
        assert!(!r.ok && r.freed == 0 && old.join(r"IndexedDB\mail").exists());
    }

    #[test]
    fn newly_added_script_reference_blocks_deletion_of_old_candidate() {
        let tmp = tempfile::tempdir().unwrap();
        let old = profile(tmp.path(), "app-test-profile-20261015-v2");
        profile(tmp.path(), "app-test-profile-20261015-v5");
        let initial = scan_with_usage(&project(tmp.path()), &idle());
        let target = initial.targets.iter().find(|t| t.rule == Rule::TestDir && t.paths == [old.clone()]).unwrap();
        fs::write(tmp.path().join("start.js"), "const dir = 'app-test-profile-20261015-v2';").unwrap();
        assert!(guard(target, &idle()).unwrap_err().contains("脚本"));
        assert!(old.is_dir());
        fs::write(tmp.path().join("start.js"), "const dir = 'app-test-profile-20261015-v20';").unwrap();
        assert!(guard(target, &idle()).is_ok(), "v2 不能被 v20 的引用误判");
    }

    #[test]
    fn failed_usage_or_reference_checks_never_enable_whole_directory_deletion() {
        let tmp = tempfile::tempdir().unwrap();
        profile(tmp.path(), "app-test-profile-20261015-v2");
        profile(tmp.path(), "app-test-profile-20261015-v5");
        let unknown = Usage { commands: vec![], complete: false };
        assert!(scan_with_usage(&project(tmp.path()), &unknown).dirs.iter().all(|d| d.status == "unknown"));
        fs::write(tmp.path().join("legacy.js"), [0xff, 0xfe, 0x00]).unwrap();
        assert!(scan_with_usage(&project(tmp.path()), &idle()).dirs.iter().all(|d| d.status == "unknown"));
    }

    #[test]
    fn deep_source_truncation_is_unknown_instead_of_unused() {
        let tmp = tempfile::tempdir().unwrap();
        profile(tmp.path(), "app-test-profile-20261015-v2");
        profile(tmp.path(), "app-test-profile-20261015-v5");
        let deep = tmp.path().join(r"scripts\a\b\c");
        fs::create_dir_all(&deep).unwrap();
        fs::write(deep.join("launch.js"), "'app-test-profile-20261015-v2'").unwrap();
        assert!(scan_with_usage(&project(tmp.path()), &idle()).dirs.iter().all(|d| d.status == "unknown"));
    }

    #[test]
    fn clearing_browser_cache_preserves_accounts_and_mail() {
        let tmp = tempfile::tempdir().unwrap();
        let p = profile(tmp.path(), "app-test-profile-20261015-v2");
        let scan = scan_with_usage(&project(tmp.path()), &idle());
        let cache = scan.targets.iter().find(|t| t.rule == Rule::TestCache).unwrap();
        let result = clean_with_usage(cache, &|_| false, &[], Some(&idle()));
        assert!(result.ok && result.freed == 150, "{result:?}");
        assert!(p.join(r"IndexedDB\mail").is_file());
        assert!(p.join(r"Local Storage\account").is_file());
        assert!(p.join("Preferences").is_file());
        assert!(!p.join("Cache").exists());
        let rescanned = scan_with_usage(&project(tmp.path()), &idle());
        assert_eq!(rescanned.dirs.len(), 1, "缓存删完后，整份测试数据仍须出现在清单中");
        assert!(rescanned.stale.is_empty());
    }

    #[test]
    fn whole_directory_deletion_refuses_latest_and_changed_markers() {
        let tmp = tempfile::tempdir().unwrap();
        let old = profile(tmp.path(), "app-test-profile-20261015-v2");
        profile(tmp.path(), "app-test-profile-20261015-v5");
        let scan = scan_with_usage(&project(tmp.path()), &idle());
        let latest = scan.targets.iter().find(|t| t.rule == Rule::TestDir && t.paths[0] != old).unwrap();
        assert!(guard(latest, &idle()).is_err());
        let target = scan.targets.iter().find(|t| t.rule == Rule::TestDir && t.paths[0] == old).unwrap();
        let result = clean_with_usage(target, &|_| false, &[], Some(&idle()));
        assert!(result.ok && result.freed == 510 && !old.exists());
        profile(tmp.path(), "app-test-profile-20261015-v2");
        fs::remove_dir_all(old.join("IndexedDB")).unwrap();
        fs::remove_dir_all(old.join("Local Storage")).unwrap();
        assert!(check(target, &old).is_err());
    }

    #[test]
    fn skips_junctions_and_nested_registered_projects() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("root"); fs::create_dir(&root).unwrap();
        let other = profile(tmp.path(), "external-test-profile-20261015");
        junction(&root.join("linked-test-profile-20261015"), &other);
        let nested = profile(&root, "nested-test-profile-20261015");
        let mut p = project(&root); p.exclude.push(nested.join("subproject"));
        assert!(scan_with_usage(&p, &idle()).dirs.is_empty());
        assert!(other.join(r"IndexedDB\mail").is_file());
    }

    #[test]
    #[ignore = "只读检查指定的真实项目目录"]
    fn real_history_scan() {
        let root = PathBuf::from(std::env::var("PM_HISTORY_ROOT").expect("设置 PM_HISTORY_ROOT"));
        let scan = scan_projects(&[project(&root)]);
        assert!(!scan.dirs.is_empty());
        for d in &scan.dirs { println!("{} | {} | {}", d.name, d.status, d.reason); }
        let cache_bytes: u64 = scan.targets.iter().filter(|t| t.rule == Rule::TestCache).flat_map(|t| &t.paths).map(|p| size_of(p, &[], &|| false)).sum();
        println!("测试目录 {}，可确认的旧副本 {}，可清浏览器缓存 {} 字节", scan.dirs.len(), scan.dirs.iter().filter(|d| d.status == "candidate").count(), cache_bytes);
    }
}
