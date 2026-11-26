//! 项目迁移：按模板生成目标路径、风险检查、复制 → 校验 → 原目录移入回收站，失败回滚。

use std::collections::HashMap;
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex};

use rusqlite::Connection;
use serde::Serialize;
use sha2::{Digest, Sha256};
use walkdir::WalkDir;

use crate::db;
use crate::util::{display_path, is_within, long_path, normalize_lexical};

// ---------------------------------------------------------------- 路径模板

#[derive(Debug, Clone, Default)]
pub struct Vars {
    pub name: String,
    pub category: String,
    pub status: String,
    pub stack: String,
    pub host: String,
    pub owner: String,
}

pub fn status_label(s: &str) -> &'static str {
    match s {
        "paused" => "暂停",
        "archived" => "归档",
        _ => "进行中",
    }
}

const RESERVED: &[&str] = &[
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8", "COM9", "LPT1",
    "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

/// 把一段目录名清理成 Windows 允许的名字。
pub fn sanitize_segment(s: &str) -> String {
    let mut out: String = s
        .chars()
        .map(|c| if matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') || (c as u32) < 32 { '_' } else { c })
        .collect();
    out = out.trim().trim_end_matches(['.', ' ']).to_string();
    if out.is_empty() {
        out = "_".into();
    }
    let stem = out.split('.').next().unwrap_or("").to_uppercase();
    if RESERVED.contains(&stem.as_str()) {
        out.push('_');
    }
    out
}

/// 按模板生成目标路径。模板用 `\` 或 `/` 分隔，`{root}` 只能出现在开头（省略时自动加上）。
/// `{category}` 和 `{owner}` 中的 `/` 会生成多级目录。
pub fn render_target(root: &str, template: &str, v: &Vars) -> Result<PathBuf, String> {
    let root = root.trim();
    if root.is_empty() {
        return Err("请先在 设置 → 迁移 中填写迁移根目录".into());
    }
    let root_path = normalize_lexical(root)?;
    let or = |s: &str, d: &str| if s.trim().is_empty() { d.to_string() } else { s.trim().to_string() };
    let name = or(&v.name, "未命名").replace(['/', '\\'], "_");
    let vals: [(&str, String); 6] = [
        ("{name}", name),
        ("{category}", or(&db::normalize_category(&v.category), "未分类")),
        ("{status}", status_label(&v.status).to_string()),
        ("{stack}", or(&v.stack, "其他")),
        ("{host}", or(&v.host, "本地")),
        ("{owner}", or(&v.owner, "本地")),
    ];
    let mut out = root_path.clone();
    let mut first = true;
    for seg in template.split(['\\', '/']) {
        let seg = seg.trim();
        if seg.is_empty() {
            continue;
        }
        if seg == "{root}" {
            if !first {
                return Err("{root} 只能放在模板开头".into());
            }
            first = false;
            continue;
        }
        first = false;
        let mut rendered = seg.to_string();
        for (k, val) in &vals {
            rendered = rendered.replace(k, val);
        }
        if rendered.contains('{') && rendered.contains('}') {
            return Err(format!("模板中有未知的占位符：{seg}"));
        }
        for sub in rendered.split('/') {
            if !sub.trim().is_empty() {
                out.push(sanitize_segment(sub));
            }
        }
    }
    if out == root_path {
        return Err("模板没有生成任何子目录".into());
    }
    Ok(out)
}

// ---------------------------------------------------------------- 风险检查

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Risk {
    /// `error` 会阻止迁移；`warn` 只是提示。
    pub level: String,
    pub code: String,
    pub message: String,
}

fn risk(level: &str, code: &str, message: impl Into<String>) -> Risk {
    Risk { level: level.into(), code: code.into(), message: message.into() }
}

#[derive(Debug, Default, Clone)]
pub struct TreeStats {
    pub files: u64,
    pub bytes: u64,
    pub links: u64,
    pub node_modules_bytes: u64,
    pub unreadable: u64,
}

pub fn tree_stats(src: &Path) -> TreeStats {
    let mut s = TreeStats::default();
    for e in WalkDir::new(long_path(src)).follow_links(false).min_depth(1) {
        let Ok(e) = e else {
            s.unreadable += 1;
            continue;
        };
        let ft = e.file_type();
        if ft.is_symlink() {
            s.links += 1;
        } else if ft.is_file() {
            let len = e.metadata().map(|m| m.len()).unwrap_or(0);
            s.files += 1;
            s.bytes += len;
            if e.path().components().any(|c| c.as_os_str().eq_ignore_ascii_case("node_modules")) {
                s.node_modules_bytes += len;
            }
        }
    }
    s
}

pub fn human_size(b: u64) -> String {
    let units = ["B", "KB", "MB", "GB", "TB"];
    let mut v = b as f64;
    let mut i = 0;
    while v >= 1024.0 && i < units.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    if i == 0 {
        format!("{b} B")
    } else {
        format!("{v:.1} {}", units[i])
    }
}

/// IDE 配置文件中是否写死了旧路径。
fn ide_files_with_path(src: &Path) -> Vec<String> {
    let needles: Vec<String> = {
        let s = display_path(src).to_lowercase();
        vec![s.clone(), s.replace('\\', "/"), s.replace('\\', "\\\\")]
    };
    let mut hits = vec![];
    for dir in [".vscode", ".idea"] {
        let d = src.join(dir);
        if !d.is_dir() {
            continue;
        }
        for e in WalkDir::new(&d).max_depth(2).into_iter().flatten() {
            if !e.file_type().is_file() || e.metadata().map(|m| m.len()).unwrap_or(0) > 1_000_000 {
                continue;
            }
            let mut buf = String::new();
            if std::fs::File::open(e.path()).and_then(|mut f| f.read_to_string(&mut buf)).is_err() {
                continue;
            }
            let lower = buf.to_lowercase();
            if needles.iter().any(|n| lower.contains(n.as_str())) {
                if let Ok(rel) = e.path().strip_prefix(src) {
                    hits.push(rel.to_string_lossy().into_owned());
                }
            }
        }
    }
    hits
}

/// 检查单个项目的迁移风险（不含磁盘空间，空间按批次统一计算）。
pub fn check_risks(src: &Path, dst: &Path, stats: &TreeStats) -> Vec<Risk> {
    let mut r = vec![];
    if !src.is_dir() {
        r.push(risk("error", "src_missing", "原路径不存在"));
        return r;
    }
    if is_within(src, dst) && is_within(dst, src) {
        r.push(risk("error", "same", "已经在目标位置，无需迁移"));
        return r;
    }
    if dst.symlink_metadata().is_ok() {
        r.push(risk("error", "dst_exists", "目标路径已存在"));
    }
    if is_within(dst, src) {
        r.push(risk("error", "dst_inside_src", "目标路径位于原目录内部"));
    }
    if is_within(src, dst) {
        r.push(risk("error", "src_inside_dst", "原目录位于目标路径内部"));
    }
    if src.symlink_metadata().map(|m| m.file_type().is_symlink()).unwrap_or(false) {
        r.push(risk("error", "src_is_link", "项目目录本身是符号链接或 junction，请直接迁移它指向的真实目录"));
    }
    if display_path(dst).chars().count() > 240 {
        r.push(risk("warn", "long_path", "目标路径很长，部分工具可能无法处理"));
    }
    for v in [".venv", "venv", "env"] {
        if src.join(v).join("pyvenv.cfg").is_file() {
            r.push(risk("warn", "venv", format!("包含 Python 虚拟环境 {v}，里面写死了绝对路径，移动后需要重建")));
        }
    }
    if src.join(".git").is_file() {
        r.push(risk("warn", "git_file", ".git 是一个文件（git worktree 或 submodule），移动后和主仓库的链接会断开"));
    }
    if stats.links > 0 {
        r.push(risk(
            "warn",
            "links",
            format!("包含 {} 个符号链接或 junction，会按新位置重建；指向项目外部的链接保持原目标", stats.links),
        ));
    }
    if stats.node_modules_bytes > 100 * 1024 * 1024 {
        r.push(risk(
            "warn",
            "node_modules",
            format!("node_modules 占 {}，复制会比较慢，可以先删除，迁移后重新安装", human_size(stats.node_modules_bytes)),
        ));
    }
    if stats.unreadable > 0 {
        r.push(risk("error", "unreadable", format!("有 {} 个文件或目录无法读取", stats.unreadable)));
    }
    let ide = ide_files_with_path(src);
    if !ide.is_empty() {
        r.push(risk("warn", "ide_paths", format!("这些配置文件中包含旧的绝对路径：{}", ide.join("、"))));
    }
    r
}

/// 路径所在磁盘的可用空间。
pub fn free_space(path: &Path) -> Option<u64> {
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let mut p = path.to_path_buf();
    while !p.exists() {
        p = p.parent()?.to_path_buf();
    }
    let wide: Vec<u16> = p.as_os_str().to_string_lossy().encode_utf16().chain(std::iter::once(0)).collect();
    let mut free: u64 = 0;
    let ok = unsafe { GetDiskFreeSpaceExW(wide.as_ptr(), &mut free, std::ptr::null_mut(), std::ptr::null_mut()) };
    if ok != 0 {
        Some(free)
    } else {
        None
    }
}

fn drive_key(p: &Path) -> String {
    match p.components().next() {
        Some(Component::Prefix(pre)) => pre.as_os_str().to_string_lossy().to_uppercase(),
        _ => String::new(),
    }
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct PlanItem {
    pub project_id: i64,
    pub name: String,
    pub src: String,
    pub dst: String,
    pub files: u64,
    pub bytes: u64,
    pub risks: Vec<Risk>,
    pub ok: bool,
}

pub struct PlanInput {
    pub project_id: i64,
    pub name: String,
    pub src: PathBuf,
    /// 目标路径；`Err` 表示模板渲染失败。
    pub dst: Result<PathBuf, String>,
}

pub fn plan_items(inputs: Vec<PlanInput>) -> Vec<PlanItem> {
    let mut items: Vec<PlanItem> = inputs
        .into_iter()
        .map(|inp| {
            let src_s = display_path(&inp.src);
            match inp.dst {
                Err(e) => PlanItem {
                    project_id: inp.project_id,
                    name: inp.name,
                    src: src_s,
                    dst: String::new(),
                    files: 0,
                    bytes: 0,
                    risks: vec![risk("error", "template", e)],
                    ok: false,
                },
                Ok(dst) => {
                    let stats = if inp.src.is_dir() { tree_stats(&inp.src) } else { TreeStats::default() };
                    let risks = check_risks(&inp.src, &dst, &stats);
                    PlanItem {
                        project_id: inp.project_id,
                        name: inp.name,
                        src: src_s,
                        dst: display_path(&dst),
                        files: stats.files,
                        bytes: stats.bytes,
                        ok: false,
                        risks,
                    }
                }
            }
        })
        .collect();

    // 本批内目标冲突
    let mut seen: HashMap<String, usize> = HashMap::new();
    for i in 0..items.len() {
        if items[i].dst.is_empty() {
            continue;
        }
        let key = items[i].dst.to_lowercase();
        if let Some(&j) = seen.get(&key) {
            let msg = format!("与“{}”的目标路径相同", items[j].name);
            items[i].risks.push(risk("error", "batch_conflict", msg));
        } else {
            seen.insert(key, i);
        }
    }
    // 磁盘空间：先复制后删除，所以每个目标盘需要容纳全部复制量
    let mut need: HashMap<String, (u64, PathBuf)> = HashMap::new();
    for it in &items {
        if it.dst.is_empty() {
            continue;
        }
        let d = PathBuf::from(&it.dst);
        let e = need.entry(drive_key(&d)).or_insert((0, d.clone()));
        e.0 += it.bytes;
    }
    for (drive, (bytes, sample)) in &need {
        if let Some(free) = free_space(sample) {
            if *bytes + 64 * 1024 * 1024 > free {
                for it in items.iter_mut().filter(|it| !it.dst.is_empty() && &drive_key(Path::new(&it.dst)) == drive) {
                    it.risks.push(risk(
                        "error",
                        "no_space",
                        format!("{drive} 可用空间 {}，本批需要 {}", human_size(free), human_size(*bytes)),
                    ));
                }
            }
        }
    }
    for it in &mut items {
        it.ok = !it.risks.iter().any(|r| r.level == "error");
    }
    items
}

// ---------------------------------------------------------------- 执行

#[derive(Serialize, Clone, Debug)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum MigEvent {
    Status { migration_id: i64, project_id: i64, status: String, error: Option<String> },
    Progress { migration_id: i64, files_done: u64, bytes_done: u64, bytes_total: u64, current: String },
    Finished { batch_id: String, done: u32, failed: u32 },
}

/// 用重命名再改回的方式检测目录是否被其他程序占用（编辑器、终端、资源管理器打开了里面的文件时会失败）。
pub fn check_not_locked(src: &Path) -> Result<(), String> {
    let tmp = PathBuf::from(format!("{}.pm-lockcheck-{}", src.display(), std::process::id()));
    if tmp.exists() {
        return Err(format!("临时路径已存在：{}", tmp.display()));
    }
    std::fs::rename(src, &tmp).map_err(|e| {
        format!("目录正被其他程序占用（可能是 VS Code、终端或资源管理器打开了其中的文件），请关闭后重试。详情：{e}")
    })?;
    for i in 0..10 {
        match std::fs::rename(&tmp, src) {
            Ok(()) => return Ok(()),
            Err(e) if i == 9 => {
                return Err(format!("严重：目录被临时改名为 {} 后无法改回，请手动改回原名。详情：{e}", tmp.display()))
            }
            Err(_) => std::thread::sleep(std::time::Duration::from_millis(200)),
        }
    }
    Ok(())
}

fn strip_prefix_ci(p: &Path, base: &Path) -> Option<PathBuf> {
    let pc: Vec<_> = dunce::simplified(p).components().collect();
    let bc: Vec<_> = dunce::simplified(base).components().collect();
    if pc.len() < bc.len() {
        return None;
    }
    for (a, b) in pc.iter().zip(bc.iter()) {
        if !a.as_os_str().eq_ignore_ascii_case(b.as_os_str()) {
            return None;
        }
    }
    Some(pc[bc.len()..].iter().collect())
}

/// 指向原目录内部的链接改为指向新目录中对应的位置。
fn retarget(target: &Path, src: &Path, dst: &Path) -> PathBuf {
    match strip_prefix_ci(target, src) {
        Some(rest) => dunce::simplified(dst).join(rest),
        None => target.to_path_buf(),
    }
}

fn copy_link(from: &Path, to: &Path, src: &Path, dst: &Path) -> Result<(), String> {
    use std::os::windows::fs::FileTypeExt;
    if junction::exists(from).unwrap_or(false) {
        let t = junction::get_target(from).map_err(|e| format!("读取 junction 失败 {}：{e}", from.display()))?;
        let t2 = retarget(&t, src, dst);
        return junction::create(&t2, to).map_err(|e| format!("创建 junction 失败 {}：{e}", to.display()));
    }
    let t = std::fs::read_link(from).map_err(|e| format!("读取符号链接失败 {}：{e}", from.display()))?;
    let t2 = if t.is_absolute() { retarget(&t, src, dst) } else { t };
    let ft = std::fs::symlink_metadata(from).map_err(|e| e.to_string())?.file_type();
    let r = if ft.is_symlink_dir() {
        std::os::windows::fs::symlink_dir(&t2, to)
    } else {
        std::os::windows::fs::symlink_file(&t2, to)
    };
    r.map_err(|e| format!("创建符号链接失败 {}（需要开启 Windows 开发者模式或以管理员身份运行）：{e}", to.display()))
}

/// 复制整个目录树到一个尚不存在的目标目录。
pub fn copy_tree(
    src: &Path,
    dst: &Path,
    mut progress: impl FnMut(u64, u64, &Path),
) -> Result<(u64, u64), String> {
    let (src_l, dst_l) = (long_path(src), long_path(dst));
    std::fs::create_dir(&dst_l).map_err(|e| format!("创建目标目录失败：{e}"))?;
    let (mut files, mut bytes) = (0u64, 0u64);
    let mut last = std::time::Instant::now();
    for e in WalkDir::new(&src_l).follow_links(false).min_depth(1) {
        let e = e.map_err(|e| format!("读取失败：{e}"))?;
        let rel = e.path().strip_prefix(&src_l).map_err(|e| e.to_string())?;
        let target = dst_l.join(rel);
        let ft = e.file_type();
        if ft.is_symlink() {
            copy_link(e.path(), &target, src, dst)?;
        } else if ft.is_dir() {
            std::fs::create_dir(&target).map_err(|er| format!("创建目录失败 {}：{er}", display_path(&target)))?;
        } else {
            let n = std::fs::copy(e.path(), &target)
                .map_err(|er| format!("复制文件失败 {}：{er}", display_path(e.path())))?;
            files += 1;
            bytes += n;
            if last.elapsed().as_millis() >= 150 {
                last = std::time::Instant::now();
                progress(files, bytes, rel);
            }
        }
    }
    progress(files, bytes, Path::new(""));
    Ok((files, bytes))
}

#[derive(PartialEq, Debug)]
enum Kind {
    Dir,
    File(u64),
    Link,
}

fn snapshot(root: &Path) -> Result<HashMap<PathBuf, Kind>, String> {
    let root_l = long_path(root);
    let mut m = HashMap::new();
    for e in WalkDir::new(&root_l).follow_links(false).min_depth(1) {
        let e = e.map_err(|e| format!("校验时读取失败：{e}"))?;
        let rel = e.path().strip_prefix(&root_l).map_err(|e| e.to_string())?.to_path_buf();
        let ft = e.file_type();
        let k = if ft.is_symlink() {
            Kind::Link
        } else if ft.is_dir() {
            Kind::Dir
        } else {
            Kind::File(e.metadata().map_err(|e| e.to_string())?.len())
        };
        m.insert(rel, k);
    }
    Ok(m)
}

fn sha256_file(p: &Path) -> Result<Vec<u8>, String> {
    let mut f = std::fs::File::open(long_path(p)).map_err(|e| format!("读取失败 {}：{e}", p.display()))?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(h.finalize().to_vec())
}

/// 校验目标目录与原目录一致：条目数、类型、每个文件大小，可选 SHA-256。
pub fn verify_tree(src: &Path, dst: &Path, hash: bool) -> Result<(), String> {
    let a = snapshot(src)?;
    let b = snapshot(dst)?;
    if a.len() != b.len() {
        return Err(format!("条目数量不一致：原目录 {}，目标 {}", a.len(), b.len()));
    }
    for (rel, ka) in &a {
        match b.get(rel) {
            None => return Err(format!("目标缺少：{}", rel.display())),
            Some(kb) if kb != ka => return Err(format!("类型或大小不一致：{}", rel.display())),
            _ => {}
        }
        if hash {
            if let Kind::File(_) = ka {
                if sha256_file(&src.join(rel))? != sha256_file(&dst.join(rel))? {
                    return Err(format!("内容不一致：{}", rel.display()));
                }
            }
        }
    }
    Ok(())
}

fn remove_tree(p: &Path) -> Result<(), String> {
    let l = long_path(p);
    if l.symlink_metadata().is_ok() {
        std::fs::remove_dir_all(&l).map_err(|e| format!("清理目标目录失败 {}：{e}", p.display()))?;
    }
    Ok(())
}

pub type Db = Arc<Mutex<Connection>>;

fn with_db<T>(db: &Db, f: impl FnOnce(&Connection) -> Result<T, String>) -> Result<T, String> {
    let c = db.lock().map_err(|_| "数据库锁异常".to_string())?;
    f(&c)
}

pub struct RunOpts {
    pub hash_verify: bool,
    /// 从“校验”阶段开始（用于恢复中断的迁移：目标已复制完）。
    pub from_verify: bool,
}

/// 执行一条迁移记录。成功后项目路径更新为 `dst`。失败时删除本次创建的目标目录，原目录保持不动。
pub fn run_one(db: &Db, mig_id: i64, opts: &RunOpts, emit: &dyn Fn(MigEvent)) -> Result<(), String> {
    let row = with_db(db, |c| db::get_migration(c, mig_id))?;
    let project_id = row.project_id.unwrap_or(0);
    let (src, dst) = (PathBuf::from(&row.src), PathBuf::from(&row.dst));
    let set = |status: &str, err: Option<&str>| -> Result<(), String> {
        with_db(db, |c| db::set_migration_status(c, mig_id, status, err))?;
        emit(MigEvent::Status {
            migration_id: mig_id,
            project_id,
            status: status.into(),
            error: err.map(String::from),
        });
        Ok(())
    };
    let fail = |msg: String, created: bool| -> Result<(), String> {
        let mut msg = msg;
        if created {
            if let Err(e) = remove_tree(&dst) {
                msg = format!("{msg}；{e}");
            }
        }
        set(if created { "rolled_back" } else { "failed" }, Some(&msg))?;
        Err(msg)
    };

    set("copying", None)?;
    if !opts.from_verify {
        if !src.is_dir() {
            return fail("原路径不存在".into(), false);
        }
        if dst.symlink_metadata().is_ok() {
            return fail("目标路径已存在".into(), false);
        }
        if let Err(e) = check_not_locked(&src) {
            return fail(e, false);
        }
        if let Some(parent) = dst.parent() {
            if let Err(e) = std::fs::create_dir_all(long_path(parent)) {
                return fail(format!("创建目标上级目录失败：{e}"), false);
            }
        }
        let total = tree_stats(&src).bytes;
        let r = copy_tree(&src, &dst, |files, bytes, cur| {
            emit(MigEvent::Progress {
                migration_id: mig_id,
                files_done: files,
                bytes_done: bytes,
                bytes_total: total,
                current: cur.to_string_lossy().into_owned(),
            })
        });
        match r {
            Ok((files, bytes)) => with_db(db, |c| db::set_migration_counts(c, mig_id, files, bytes))?,
            Err(e) => return fail(e, dst.symlink_metadata().is_ok()),
        }
    }

    set("verifying", None)?;
    if let Err(e) = verify_tree(&src, &dst, opts.hash_verify) {
        return fail(format!("校验失败：{e}"), true);
    }

    set("deleting_source", None)?;
    if let Err(e) = trash::delete(dunce::simplified(&src)) {
        // 回收站可能已经收走了一部分；只有原目录完整时才删除副本
        if src.is_dir() && verify_tree(&src, &dst, false).is_ok() {
            return fail(format!("无法把原目录移入回收站（可能被占用）：{e}"), true);
        }
        let msg = format!("原目录移入回收站时出错，已保留新位置的副本，请检查回收站：{e}");
        set("failed", Some(&msg))?;
        return Err(msg);
    }

    let stacks = crate::scanner::detect_stacks(&dst, &with_db(db, |c| db::get_settings(c))?.markers);
    with_db(db, |c| db::set_project_path(c, project_id, &display_path(&dst), Some(&stacks)))?;
    set("done", None)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn vars() -> Vars {
        Vars {
            name: "shop".into(),
            category: "工作/客户A".into(),
            status: "active".into(),
            stack: "Node".into(),
            host: "github.com".into(),
            owner: "me".into(),
        }
    }

    #[test]
    fn template_render() {
        let p = render_target(r"D:\Projects\", r"{root}\{category}\{name}", &vars()).unwrap();
        assert_eq!(p, PathBuf::from(r"D:\Projects\工作\客户A\shop"));
        let p = render_target(r"D:\P", "{host}/{owner}/{name}", &vars()).unwrap();
        assert_eq!(p, PathBuf::from(r"D:\P\github.com\me\shop"));
        let empty = Vars { name: "x".into(), ..Default::default() };
        let p = render_target(r"D:\P", r"{root}\{status}\{category}\{owner}\{stack}\{name}", &empty).unwrap();
        assert_eq!(p, PathBuf::from(r"D:\P\进行中\未分类\本地\其他\x"));
        assert!(render_target("", "{name}", &vars()).is_err());
        assert!(render_target(r"D:\P", r"{name}\{root}", &vars()).is_err());
        assert!(render_target(r"D:\P", r"{unknown}", &vars()).is_err());
        let bad = Vars { name: "a:b?c/d".into(), ..vars() };
        let p = render_target(r"D:\P", "{name}", &bad).unwrap();
        assert_eq!(p, PathBuf::from(r"D:\P\a_b_c_d"));
    }

    #[test]
    fn sanitize() {
        assert_eq!(sanitize_segment("CON"), "CON_");
        assert_eq!(sanitize_segment("nul.txt"), "nul.txt_");
        assert_eq!(sanitize_segment("a<b>|"), "a_b__");
        assert_eq!(sanitize_segment("trail. "), "trail");
        assert_eq!(sanitize_segment("  "), "_");
        assert_eq!(sanitize_segment("console"), "console");
    }

    fn make_project(root: &Path) {
        fs::create_dir_all(root.join("src/deep")).unwrap();
        fs::write(root.join("package.json"), "{}").unwrap();
        fs::write(root.join("src/a.txt"), "hello").unwrap();
        fs::write(root.join("src/deep/b.bin"), vec![7u8; 4096]).unwrap();
        fs::create_dir_all(root.join("empty")).unwrap();
    }

    #[test]
    fn risks_detected() {
        let t = tempfile::tempdir().unwrap();
        let src = t.path().join("proj");
        make_project(&src);
        fs::create_dir_all(src.join(".venv")).unwrap();
        fs::write(src.join(".venv/pyvenv.cfg"), "home = x").unwrap();
        fs::create_dir_all(src.join(".vscode")).unwrap();
        fs::write(
            src.join(".vscode/settings.json"),
            format!("{{\"p\": \"{}\"}}", display_path(&src).replace('\\', "\\\\")),
        )
        .unwrap();
        let stats = tree_stats(&src);
        let codes = |r: Vec<Risk>| r.into_iter().map(|x| x.code).collect::<Vec<_>>();
        let c = codes(check_risks(&src, &t.path().join("new"), &stats));
        assert!(c.contains(&"venv".to_string()));
        assert!(c.contains(&"ide_paths".to_string()));
        let c = codes(check_risks(&src, &src.join("sub"), &stats));
        assert!(c.contains(&"dst_inside_src".to_string()));
        fs::create_dir_all(t.path().join("taken")).unwrap();
        let c = codes(check_risks(&src, &t.path().join("taken"), &stats));
        assert!(c.contains(&"dst_exists".to_string()));
        let c = codes(check_risks(&t.path().join("nope"), &t.path().join("x"), &stats));
        assert_eq!(c, vec!["src_missing"]);
    }

    #[test]
    fn plan_batch_conflict() {
        let t = tempfile::tempdir().unwrap();
        let (a, b) = (t.path().join("a"), t.path().join("b"));
        make_project(&a);
        make_project(&b);
        let dst = t.path().join("out/x");
        let items = plan_items(vec![
            PlanInput { project_id: 1, name: "a".into(), src: a, dst: Ok(dst.clone()) },
            PlanInput { project_id: 2, name: "b".into(), src: b, dst: Ok(dst) },
        ]);
        assert!(items[0].ok);
        assert!(!items[1].ok);
        assert_eq!(items[0].files, 3);
        assert!(items[1].risks.iter().any(|r| r.code == "batch_conflict"));
    }

    #[test]
    fn copy_and_verify_with_junction_and_long_path() {
        let t = tempfile::tempdir().unwrap();
        let src = t.path().join("proj");
        make_project(&src);
        // 内部 junction：复制后应指向新位置
        junction::create(src.join("src"), src.join("link_to_src")).unwrap();
        // 超长路径
        let mut deep = src.clone();
        for i in 0..12 {
            deep = deep.join(format!("very_long_directory_name_number_{i:02}"));
        }
        fs::create_dir_all(long_path(&deep)).unwrap();
        fs::write(long_path(&deep.join("f.txt")), "deep").unwrap();
        assert!(display_path(&deep).len() > 260);

        let dst = t.path().join("out").join("proj2");
        fs::create_dir_all(dst.parent().unwrap()).unwrap();
        let (files, bytes) = copy_tree(&src, &dst, |_, _, _| {}).unwrap();
        assert_eq!(files, 4);
        assert_eq!(bytes, 2 + 5 + 4096 + 4);
        verify_tree(&src, &dst, true).unwrap();
        let jt = junction::get_target(dst.join("link_to_src")).unwrap();
        assert!(is_within(&jt, &dst), "junction 应指向新位置：{}", jt.display());

        // 篡改后校验失败
        fs::write(dst.join("src/a.txt"), "HELLO").unwrap();
        assert!(verify_tree(&src, &dst, true).is_err());
        fs::write(dst.join("src/a.txt"), "hello!").unwrap();
        assert!(verify_tree(&src, &dst, false).is_err());
    }

    #[test]
    fn lock_check_detects_open_file() {
        let t = tempfile::tempdir().unwrap();
        let src = t.path().join("proj");
        make_project(&src);
        check_not_locked(&src).unwrap();
        assert!(src.is_dir());
        let _cwd_like = fs::OpenOptions::new().read(true).open(src.join("src/a.txt")).unwrap();
        assert!(check_not_locked(&src).is_err());
        assert!(src.is_dir());
    }

    fn test_db() -> Db {
        let c = Connection::open_in_memory().unwrap();
        db::init(&c).unwrap();
        Arc::new(Mutex::new(c))
    }

    fn add(dbh: &Db, path: &Path) -> i64 {
        let c = dbh.lock().unwrap();
        db::insert_project(&c, &db::NewProject { name: "p", path: &display_path(path), stacks: &[] }).unwrap()
    }

    #[test]
    fn run_one_rolls_back_when_locked() {
        let t = tempfile::tempdir().unwrap();
        let src = t.path().join("proj");
        make_project(&src);
        let dbh = test_db();
        let pid = add(&dbh, &src);
        let dst = t.path().join("out/proj");
        let mid = {
            let c = dbh.lock().unwrap();
            db::insert_migration(&c, "b1", "migrate", pid, "p", &display_path(&src), &display_path(&dst), None).unwrap()
        };
        let _h = fs::File::open(src.join("src/a.txt")).unwrap();
        let r = run_one(&dbh, mid, &RunOpts { hash_verify: false, from_verify: false }, &|_| {});
        assert!(r.is_err());
        assert!(!dst.exists());
        assert!(src.join("src/a.txt").exists());
        let row = db::get_migration(&dbh.lock().unwrap(), mid).unwrap();
        assert_eq!(row.status, "failed");
    }

    #[test]
    fn run_one_fails_when_dst_exists_and_keeps_both() {
        let t = tempfile::tempdir().unwrap();
        let src = t.path().join("proj");
        make_project(&src);
        let dst = t.path().join("taken");
        fs::create_dir_all(&dst).unwrap();
        fs::write(dst.join("keep.txt"), "mine").unwrap();
        let dbh = test_db();
        let pid = add(&dbh, &src);
        let mid = {
            let c = dbh.lock().unwrap();
            db::insert_migration(&c, "b", "migrate", pid, "p", &display_path(&src), &display_path(&dst), None).unwrap()
        };
        assert!(run_one(&dbh, mid, &RunOpts { hash_verify: false, from_verify: false }, &|_| {}).is_err());
        assert!(dst.join("keep.txt").exists(), "不能删除不是本次创建的目录");
        assert!(src.is_dir());
    }

    #[test]
    fn verify_failure_rolls_back_copy() {
        // 模拟“复制完成但内容被改动”：from_verify 阶段校验失败应删除副本、保留原目录
        let t = tempfile::tempdir().unwrap();
        let src = t.path().join("proj");
        make_project(&src);
        let dst = t.path().join("out");
        copy_tree(&src, &dst, |_, _, _| {}).unwrap();
        fs::write(dst.join("extra.txt"), "x").unwrap();
        let dbh = test_db();
        let pid = add(&dbh, &src);
        let mid = {
            let c = dbh.lock().unwrap();
            db::insert_migration(&c, "b", "migrate", pid, "p", &display_path(&src), &display_path(&dst), None).unwrap()
        };
        assert!(run_one(&dbh, mid, &RunOpts { hash_verify: false, from_verify: true }, &|_| {}).is_err());
        assert!(!dst.exists());
        assert!(src.is_dir());
        assert_eq!(db::get_migration(&dbh.lock().unwrap(), mid).unwrap().status, "rolled_back");
    }
}
