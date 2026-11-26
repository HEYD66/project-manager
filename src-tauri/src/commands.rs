//! 暴露给前端的 Tauri 命令。前端只传 id 和必要参数，路径校验和外部程序启动都在这里完成。

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use tauri::ipc::Channel;
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_opener::OpenerExt;

use crate::db::{self, BatchPatch, Launcher, Project, ProjectPatch, Settings};
use std::os::windows::process::CommandExt;

use crate::fsbrowse;
use crate::git::{self, GitInfo};
use crate::github;
use crate::release;
use crate::tasks;
use crate::io;
use crate::launcher;
use crate::migration::{self, Db, MigEvent, PlanInput, PlanItem, RunOpts, Vars};
use crate::scanner::{self, ScanProgress, ScanResult};
use crate::tray;
use crate::util::{display_path, normalize_existing_dir, normalize_lexical};

type R<T> = Result<T, String>;

pub struct AppState {
    pub db: Db,
    pub db_path: PathBuf,
    pub data_dir: PathBuf,
    /// 新建 / 克隆项目的默认母文件夹
    pub projects_dir: PathBuf,
    pub git_version: Option<String>,
    pub scan_cancel: Arc<AtomicBool>,
    pub migrating: Arc<AtomicBool>,
    pub net_busy: Arc<AtomicBool>,
    pub tasks: Arc<tasks::Tasks>,
    pub unsaved: std::sync::atomic::AtomicUsize,
    pub mica: AtomicBool,
    /// 正在进行的 `gh auth login`，用于取消
    pub login: Mutex<Option<Arc<Mutex<std::process::Child>>>>,
    pub shortcut_error: Mutex<Option<String>>,
}

impl AppState {
    pub(crate) fn conn(&self) -> R<std::sync::MutexGuard<'_, Connection>> {
        self.db.lock().map_err(|_| "数据库锁异常".to_string())
    }
}

pub(crate) async fn blocking<T: Send + 'static>(f: impl FnOnce() -> R<T> + Send + 'static) -> R<T> {
    tauri::async_runtime::spawn_blocking(f).await.map_err(|e| format!("后台任务异常：{e}"))?
}

// ---------------------------------------------------------------- 基本信息

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppInfo {
    version: String,
    db_path: String,
    data_dir: String,
    schema_version: i64,
    git_version: Option<String>,
    shortcut_error: Option<String>,
}

#[tauri::command]
pub fn app_info(app: AppHandle, state: State<AppState>) -> R<AppInfo> {
    Ok(AppInfo {
        version: app.package_info().version.to_string(),
        db_path: display_path(&state.db_path),
        data_dir: display_path(&state.data_dir),
        schema_version: db::schema_version(&*state.conn()?),
        git_version: state.git_version.clone(),
        shortcut_error: state.shortcut_error.lock().ok().and_then(|g| g.clone()),
    })
}

// ---------------------------------------------------------------- 项目

/// 根目录和第一层子项中最新的修改时间（跳过 node_modules 等大目录内部）。
fn latest_mtime(dir: &Path) -> Option<String> {
    let mut best = std::fs::metadata(dir).ok()?.modified().ok()?;
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten().take(500) {
            if let Ok(m) = e.metadata() {
                if let Ok(t) = m.modified() {
                    if t > best {
                        best = t;
                    }
                }
            }
        }
    }
    let dt: chrono::DateTime<chrono::Local> = best.into();
    Some(dt.to_rfc3339_opts(chrono::SecondsFormat::Secs, false))
}

fn fill_disk(mut p: Project) -> Project {
    let path = Path::new(&p.path);
    p.exists = path.is_dir();
    p.modified_at = if p.exists { latest_mtime(path) } else { None };
    p
}

/// 对每个项目做一次磁盘检查，分到多个线程并行，保持原顺序。
/// 单个项目只是几次文件系统调用，但项目多、或路径在网络盘 / 已拔掉的移动盘上时，串行会很慢。
fn par_map(list: Vec<Project>, f: fn(Project) -> Project) -> Vec<Project> {
    let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).clamp(1, 8);
    if list.len() < 8 || threads == 1 {
        return list.into_iter().map(f).collect();
    }
    let chunk = list.len().div_ceil(threads);
    let mut chunks: Vec<Vec<Project>> = Vec::new();
    let mut it = list.into_iter().peekable();
    while it.peek().is_some() {
        chunks.push(it.by_ref().take(chunk).collect());
    }
    std::thread::scope(|s| {
        let handles: Vec<_> = chunks.into_iter().map(|c| s.spawn(move || c.into_iter().map(f).collect::<Vec<_>>())).collect();
        // 子线程 panic 时原样抛出，不能悄悄丢掉一部分项目
        handles.into_iter().flat_map(|h| h.join().unwrap_or_else(|e| std::panic::resume_unwind(e))).collect()
    })
}

#[tauri::command]
pub async fn list_projects(state: State<'_, AppState>) -> R<Vec<Project>> {
    let list = db::list_projects(&*state.conn()?)?;
    blocking(move || Ok(par_map(list, fill_disk))).await
}

/// 快速搜索小窗用：只判断目录是否存在，不读修改时间（小窗不显示它，每次呼出都会调用）。
#[tauri::command]
pub async fn list_projects_quick(state: State<'_, AppState>) -> R<Vec<Project>> {
    let list = db::list_projects(&*state.conn()?)?;
    blocking(move || {
        Ok(par_map(list, |mut p| {
            p.exists = Path::new(&p.path).is_dir();
            p
        }))
    })
    .await
}

fn get_full(conn: &Connection, id: i64) -> R<Project> {
    Ok(fill_disk(db::get_project(conn, id)?))
}

fn add_one(conn: &Connection, raw: &str) -> R<i64> {
    let path = normalize_existing_dir(raw)?;
    let markers = db::get_settings(conn)?.markers;
    let stacks = scanner::detect_stacks(&path, &markers);
    let path_s = display_path(&path);
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| path_s.clone());
    match db::insert_project(conn, &db::NewProject { name: &name, path: &path_s, stacks: &stacks }) {
        Err(e) if e.starts_with("DUPLICATE:") => Err(format!("已经登记过：{path_s}")),
        r => r,
    }
}

#[tauri::command]
pub fn add_project(state: State<AppState>, path: String) -> R<Project> {
    let conn = state.conn()?;
    let id = add_one(&conn, &path)?;
    get_full(&conn, id)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AddResult {
    added: Vec<i64>,
    failed: Vec<String>,
}

#[tauri::command]
pub fn add_projects(state: State<AppState>, paths: Vec<String>) -> R<AddResult> {
    let conn = state.conn()?;
    let mut r = AddResult { added: vec![], failed: vec![] };
    for p in paths {
        match add_one(&conn, &p) {
            Ok(id) => r.added.push(id),
            Err(e) => r.failed.push(e),
        }
    }
    Ok(r)
}

#[tauri::command]
pub fn update_project(state: State<AppState>, id: i64, patch: ProjectPatch) -> R<Project> {
    let conn = state.conn()?;
    db::update_project(&conn, id, &patch)?;
    get_full(&conn, id)
}

#[tauri::command]
pub fn batch_update(state: State<AppState>, ids: Vec<i64>, patch: BatchPatch) -> R<()> {
    db::batch_update(&*state.conn()?, &ids, &patch)
}

/// 只从列表移除，不删除磁盘上的文件。
#[tauri::command]
pub fn remove_projects(state: State<AppState>, ids: Vec<i64>) -> R<()> {
    db::remove_projects(&*state.conn()?, &ids)
}

#[tauri::command]
pub fn relocate_project(state: State<AppState>, id: i64, path: String) -> R<Project> {
    let conn = state.conn()?;
    let p = normalize_existing_dir(&path)?;
    let markers = db::get_settings(&conn)?.markers;
    let stacks = scanner::detect_stacks(&p, &markers);
    db::set_project_path(&conn, id, &display_path(&p), Some(&stacks))?;
    get_full(&conn, id)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectDetails {
    markers: Vec<String>,
    files: u64,
    bytes: u64,
}

#[tauri::command]
pub async fn project_details(state: State<'_, AppState>, id: i64) -> R<ProjectDetails> {
    let (p, markers) = {
        let c = state.conn()?;
        (db::get_project(&c, id)?, db::get_settings(&c)?.markers)
    };
    blocking(move || {
        let path = PathBuf::from(&p.path);
        let found = scanner::detect_markers(&path, &markers);
        let st = migration::tree_stats(&path);
        Ok(ProjectDetails { markers: found, files: st.files, bytes: st.bytes })
    })
    .await
}

// ---------------------------------------------------------------- 新建项目

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct CreateRequest {
    name: String,
    /// 为空时用设置里的“新建项目的位置”，再其次是迁移根目录。
    parent: Option<String>,
    category: String,
    tags: Vec<String>,
    notes: String,
    git_init: bool,
    readme: bool,
}

/// 检查项目名能否直接用作文件夹名，不能时说明原因（不悄悄改名）。
fn check_folder_name(name: &str) -> R<()> {
    if name.is_empty() {
        return Err("名称不能为空".into());
    }
    if name.ends_with('.') || name.ends_with(' ') {
        return Err("名称不能以点或空格结尾".into());
    }
    if let Some(c) = name.chars().find(|c| matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') || (*c as u32) < 32) {
        return Err(format!("名称里不能包含字符 {c}（Windows 文件夹名不允许 < > : \" / \\ | ? *）"));
    }
    if migration::sanitize_segment(name) != name {
        return Err(format!("“{name}”是 Windows 保留名，不能用作文件夹名"));
    }
    Ok(())
}

/// 新建 / 克隆项目的默认母文件夹：设置里填了就用设置，否则用程序自带的 projects 文件夹。
pub fn effective_projects_root(conn: &Connection, default_dir: &Path) -> R<String> {
    let s = db::get_settings(conn)?;
    Ok(if s.new_project_root.trim().is_empty() { display_path(default_dir) } else { s.new_project_root.trim().to_string() })
}

pub fn create_in(conn: &Connection, req: &CreateRequest, has_git: bool, default_dir: &Path) -> R<i64> {
    let name = req.name.trim();
    check_folder_name(name)?;
    let parent_raw = match req.parent.clone().filter(|p| !p.trim().is_empty()) {
        Some(p) => p,
        None => effective_projects_root(conn, default_dir)?,
    };
    let parent = normalize_lexical(&parent_raw)?;
    std::fs::create_dir_all(&parent).map_err(|e| format!("无法创建母文件夹 {}：{e}", parent.display()))?;
    let dir = parent.join(name);
    if dir.symlink_metadata().is_ok() {
        return Err(format!("文件夹已存在：{}", display_path(&dir)));
    }
    std::fs::create_dir(&dir).map_err(|e| format!("创建文件夹失败：{e}"))?;
    // 之后任何一步失败，都删除这个刚创建的文件夹
    let result = (|| -> R<i64> {
        if req.readme {
            let mut text = format!("# {name}\n");
            if !req.notes.trim().is_empty() {
                text.push_str(&format!("\n{}\n", req.notes.trim()));
            }
            std::fs::write(dir.join("README.md"), text).map_err(|e| format!("写入 README.md 失败：{e}"))?;
        }
        if req.git_init {
            if !has_git {
                return Err("未检测到 Git，无法初始化仓库".into());
            }
            git::init_repo(&dir)?;
        }
        let id = add_one(conn, &display_path(&dir))?;
        db::update_project(
            conn,
            id,
            &ProjectPatch {
                category: Some(req.category.clone()),
                tags: Some(req.tags.clone()),
                notes: Some(req.notes.clone()),
                ..Default::default()
            },
        )?;
        Ok(id)
    })();
    if result.is_err() {
        let _ = std::fs::remove_dir_all(&dir);
    }
    result
}

#[tauri::command]
pub fn create_project(state: State<AppState>, request: CreateRequest) -> R<Project> {
    let conn = state.conn()?;
    let id = create_in(&conn, &request, state.git_version.is_some(), &state.projects_dir)?;
    get_full(&conn, id)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectsRoot {
    /// 实际使用的母文件夹
    path: String,
    /// 程序自带的默认位置
    default_path: String,
    /// 迁移实际使用的根目录（迁移根目录留空时等于 path）
    migration_path: String,
}

#[tauri::command]
pub fn new_project_root(state: State<AppState>) -> R<ProjectsRoot> {
    let conn = state.conn()?;
    Ok(ProjectsRoot {
        path: effective_projects_root(&conn, &state.projects_dir)?,
        default_path: display_path(&state.projects_dir),
        migration_path: effective_migration_root(&conn, &state.projects_dir)?,
    })
}

// ---------------------------------------------------------------- 设置

#[tauri::command]
pub fn get_settings(state: State<AppState>) -> R<Settings> {
    db::get_settings(&*state.conn()?)
}

#[tauri::command]
pub fn save_settings(app: AppHandle, state: State<AppState>, settings: Settings) -> R<Settings> {
    let old = db::get_settings(&*state.conn()?)?;
    if old.global_shortcut != settings.global_shortcut {
        if let Err(e) = tray::register_shortcut(&app, &settings.global_shortcut) {
            // 恢复旧的快捷键，并把错误告诉前端
            let _ = tray::register_shortcut(&app, &old.global_shortcut);
            return Err(e);
        }
        if let Ok(mut g) = state.shortcut_error.lock() {
            *g = None;
        }
    }
    let conn = state.conn()?;
    db::save_settings(&conn, &settings)?;
    db::get_settings(&conn)
}

#[tauri::command]
pub fn get_scan_roots(state: State<AppState>) -> R<Vec<String>> {
    db::list_scan_roots(&*state.conn()?)
}

#[tauri::command]
pub fn set_scan_roots(state: State<AppState>, roots: Vec<String>) -> R<Vec<String>> {
    let mut clean = vec![];
    for r in roots {
        clean.push(display_path(&normalize_existing_dir(&r)?));
    }
    let conn = state.conn()?;
    db::set_scan_roots(&conn, &clean)?;
    db::list_scan_roots(&conn)
}

// ---------------------------------------------------------------- 扫描

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Drive {
    root: String,
    fixed: bool,
    free: Option<u64>,
}

#[tauri::command]
pub fn list_drives() -> Vec<Drive> {
    use windows_sys::Win32::Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives};
    const DRIVE_FIXED: u32 = 3;
    let mask = unsafe { GetLogicalDrives() };
    let mut v = vec![];
    for i in 0..26u32 {
        if mask & (1 << i) == 0 {
            continue;
        }
        let root = format!("{}:\\", (b'A' + i as u8) as char);
        let wide: Vec<u16> = root.encode_utf16().chain(std::iter::once(0)).collect();
        let t = unsafe { GetDriveTypeW(wide.as_ptr()) };
        v.push(Drive { free: migration::free_space(Path::new(&root)), fixed: t == DRIVE_FIXED, root });
    }
    v
}

#[tauri::command]
pub async fn scan(state: State<'_, AppState>, roots: Vec<String>, on_progress: Channel<ScanProgress>) -> R<ScanResult> {
    if roots.is_empty() {
        return Err("请先添加要扫描的目录".into());
    }
    let (settings, registered) = {
        let c = state.conn()?;
        let reg: Vec<String> = db::list_projects(&c)?.into_iter().map(|p| p.path.to_lowercase()).collect();
        (db::get_settings(&c)?, reg)
    };
    let cancel = state.scan_cancel.clone();
    cancel.store(false, Ordering::SeqCst);
    blocking(move || {
        let roots: Vec<PathBuf> = roots.iter().map(PathBuf::from).collect();
        let mut res = scanner::scan(&roots, &settings.markers, &settings.excludes, &cancel, |p| {
            let _ = on_progress.send(p.clone());
        });
        for c in &mut res.candidates {
            c.registered = registered.contains(&c.path.to_lowercase());
        }
        Ok(res)
    })
    .await
}

#[tauri::command]
pub fn cancel_scan(state: State<AppState>) {
    state.scan_cancel.store(true, Ordering::SeqCst);
}

// ---------------------------------------------------------------- Git

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GitEntry {
    id: i64,
    info: GitInfo,
}

#[tauri::command]
pub async fn refresh_git(state: State<'_, AppState>, ids: Option<Vec<i64>>) -> R<Vec<GitEntry>> {
    if state.git_version.is_none() {
        return Ok(vec![]);
    }
    let targets: Vec<(i64, String, Option<String>)> = db::list_projects(&*state.conn()?)?
        .into_iter()
        .filter(|p| ids.as_ref().map(|v| v.contains(&p.id)).unwrap_or(true))
        .map(|p| (p.id, p.path, p.git_remote))
        .collect();
    let dbh = state.db.clone();
    blocking(move || {
        let queue = Arc::new(Mutex::new(targets.clone()));
        let out = Arc::new(Mutex::new(Vec::<GitEntry>::new()));
        let workers: Vec<_> = (0..4)
            .map(|_| {
                let (q, o) = (queue.clone(), out.clone());
                std::thread::spawn(move || loop {
                    let next = q.lock().ok().and_then(|mut g| g.pop());
                    let Some((id, path, _)) = next else { break };
                    let info = git::git_info(Path::new(&path));
                    if let Ok(mut g) = o.lock() {
                        g.push(GitEntry { id, info });
                    }
                })
            })
            .collect();
        for w in workers {
            let _ = w.join();
        }
        let out = Arc::try_unwrap(out).map_err(|_| "内部错误")?.into_inner().map_err(|_| "内部错误")?;
        // 远程地址有变化时写回数据库（迁移模板的 {host}/{owner} 依赖它）
        if let Ok(c) = dbh.lock() {
            for e in &out {
                let old = targets.iter().find(|t| t.0 == e.id).and_then(|t| t.2.clone());
                if e.info.is_repo && old != e.info.remote {
                    let _ = db::set_git_remote(&c, e.id, e.info.remote.as_deref());
                }
            }
        }
        Ok(out)
    })
    .await
}

// ---------------------------------------------------------------- 打开方式

#[tauri::command]
pub fn list_launchers(state: State<AppState>) -> R<Vec<Launcher>> {
    db::list_launchers(&*state.conn()?)
}

#[tauri::command]
pub fn save_launcher(state: State<AppState>, launcher: Launcher) -> R<Launcher> {
    launcher::parse_args(&launcher.args, "x")?;
    db::save_launcher(&*state.conn()?, &launcher)
}

#[tauri::command]
pub fn delete_launcher(state: State<AppState>, id: String) -> R<()> {
    db::delete_launcher(&*state.conn()?, &id)
}

/// 检测打开方式对应的程序是否能找到，返回解析出的完整路径。
#[tauri::command]
pub fn check_launcher(program: String) -> R<String> {
    if program == "explorer" {
        return Ok("系统资源管理器".into());
    }
    launcher::resolve_program(&program).map(|p| display_path(&p))
}

fn open_dir_with(app: &AppHandle, l: &Launcher, path: &Path) -> R<()> {
    if l.program == "explorer" {
        if !path.is_dir() {
            return Err(format!("项目路径不存在：{}", path.display()));
        }
        return app.opener().open_path(display_path(path), None::<&str>).map_err(|e| e.to_string());
    }
    launcher::launch(l, path)
}

/// `launcher_id` 为空时使用项目的默认打开方式，其次是全局默认。
#[tauri::command]
pub fn open_with(app: AppHandle, state: State<AppState>, project_id: i64, launcher_id: Option<String>) -> R<()> {
    let conn = state.conn()?;
    let p = db::get_project(&conn, project_id)?;
    let id = launcher_id
        .filter(|s| !s.is_empty())
        .or(p.default_launcher.clone())
        .unwrap_or(db::get_settings(&conn)?.default_launcher);
    let l = db::get_launcher(&conn, &id)?;
    open_dir_with(&app, &l, Path::new(&p.path))?;
    db::touch_opened(&conn, project_id)
}

// ---------------------------------------------------------------- 文件浏览

fn project_root(state: &AppState, id: i64) -> R<PathBuf> {
    Ok(PathBuf::from(db::get_project(&*state.conn()?, id)?.path))
}

#[tauri::command]
pub async fn list_dir(state: State<'_, AppState>, project_id: i64, rel: String, show_hidden: bool) -> R<fsbrowse::Listing> {
    let root = project_root(&state, project_id)?;
    blocking(move || fsbrowse::list_dir(&root, &rel, show_hidden, fsbrowse::MAX_ENTRIES)).await
}

#[tauri::command]
pub fn open_entry(app: AppHandle, state: State<AppState>, project_id: i64, rel: String) -> R<()> {
    let p = fsbrowse::resolve(&project_root(&state, project_id)?, &rel)?;
    app.opener().open_path(display_path(&p), None::<&str>).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn reveal_entry(app: AppHandle, state: State<AppState>, project_id: i64, rel: String) -> R<()> {
    let p = fsbrowse::resolve(&project_root(&state, project_id)?, &rel)?;
    app.opener().reveal_item_in_dir(display_path(&p)).map_err(|e| e.to_string())
}

// ---------------------------------------------------------------- 内置编辑器

#[tauri::command]
pub async fn editor_read(state: State<'_, AppState>, project_id: i64, rel: String) -> R<crate::editor::OpenedFile> {
    let root = project_root(&state, project_id)?;
    blocking(move || crate::editor::read(&root, &rel)).await
}

#[tauri::command]
pub async fn editor_save(state: State<'_, AppState>, project_id: i64, request: crate::editor::SaveRequest) -> R<crate::editor::SaveResult> {
    let root = project_root(&state, project_id)?;
    blocking(move || crate::editor::save(&root, &request)).await
}

#[tauri::command]
pub async fn editor_image(state: State<'_, AppState>, project_id: i64, rel: String) -> R<crate::editor::ImageData> {
    let root = project_root(&state, project_id)?;
    blocking(move || crate::editor::read_image(&root, &rel)).await
}

#[tauri::command]
pub fn editor_create(state: State<AppState>, project_id: i64, dir: String, name: String) -> R<String> {
    crate::editor::create(&project_root(&state, project_id)?, &dir, &name)
}

// ---------------------------------------------------------------- 导入导出

#[tauri::command]
pub fn export_json(state: State<AppState>, path: String) -> R<usize> {
    let f = io::build_export(&*state.conn()?)?;
    let n = f.projects.len();
    let json = serde_json::to_string_pretty(&f).map_err(|e| e.to_string())?;
    std::fs::write(&path, json).map_err(|e| format!("写入失败：{e}"))?;
    Ok(n)
}

fn read_export(path: &str) -> R<io::ExportFile> {
    let s = std::fs::read_to_string(path).map_err(|e| format!("读取失败：{e}"))?;
    io::parse_export(s.trim_start_matches('\u{feff}'))
}

#[tauri::command]
pub fn import_preview(state: State<AppState>, path: String) -> R<io::ImportPreview> {
    let f = read_export(&path)?;
    io::preview(&*state.conn()?, &f)
}

#[tauri::command]
pub fn import_apply(state: State<AppState>, path: String, options: io::ImportOptions) -> R<io::ImportResult> {
    let f = read_export(&path)?;
    io::apply(&*state.conn()?, &f, &options)
}

// ---------------------------------------------------------------- 迁移

#[derive(Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct PlanRequest {
    project_id: i64,
    /// 手动指定的目标路径；为空时按模板生成。
    dst: Option<String>,
}

fn vars_for(p: &Project) -> Vars {
    let (host, owner) = p.git_remote.as_deref().and_then(git::parse_remote).unwrap_or_default();
    Vars {
        name: p.name.clone(),
        category: p.category.clone(),
        status: p.status.clone(),
        stack: p.stacks.first().cloned().unwrap_or_default(),
        host,
        owner,
    }
}

/// 迁移根目录：设置里填了就用设置；留空时和新建 / 克隆项目放在同一个文件夹下。
pub fn effective_migration_root(conn: &Connection, default_dir: &Path) -> R<String> {
    let s = db::get_settings(conn)?;
    match s.migration_root.trim() {
        "" => effective_projects_root(conn, default_dir),
        r => Ok(r.to_string()),
    }
}

fn build_inputs(conn: &Connection, reqs: &[PlanRequest], default_dir: &Path) -> R<Vec<PlanInput>> {
    let s = db::get_settings(conn)?;
    let root = effective_migration_root(conn, default_dir)?;
    let mut v = vec![];
    for r in reqs {
        let p = db::get_project(conn, r.project_id)?;
        let dst = match r.dst.as_deref().map(str::trim).filter(|d| !d.is_empty()) {
            Some(d) => normalize_lexical(d),
            None => migration::render_target(&root, &s.path_template, &vars_for(&p)),
        };
        v.push(PlanInput { project_id: p.id, name: p.name.clone(), src: PathBuf::from(&p.path), dst });
    }
    Ok(v)
}

#[tauri::command]
pub async fn plan_migration(state: State<'_, AppState>, items: Vec<PlanRequest>) -> R<Vec<PlanItem>> {
    let inputs = build_inputs(&*state.conn()?, &items, &state.projects_dir)?;
    blocking(move || Ok(migration::plan_items(inputs))).await
}

/// 设置页里预览模板效果。
#[tauri::command]
pub fn preview_template(root: String, template: String) -> R<String> {
    let v = Vars {
        name: "示例项目".into(),
        category: "工作/客户A".into(),
        status: "active".into(),
        stack: "Node".into(),
        host: "github.com".into(),
        owner: "me".into(),
    };
    migration::render_target(&root, &template, &v).map(|p| display_path(&p))
}

struct BusyGuard(Arc<AtomicBool>);
impl Drop for BusyGuard {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

fn acquire(flag: &Arc<AtomicBool>) -> R<BusyGuard> {
    if flag.swap(true, Ordering::SeqCst) {
        return Err("已有迁移任务正在进行".into());
    }
    Ok(BusyGuard(flag.clone()))
}

fn batch_id(prefix: &str) -> String {
    format!("{prefix}{}", chrono::Local::now().format("%Y%m%d-%H%M%S-%3f"))
}

/// 执行迁移。每一项开始前重新检查风险，有阻止性问题的项会记为失败并跳过。
pub fn execute_items(dbh: &Db, items: Vec<PlanRequest>, default_dir: &Path, emit: &dyn Fn(MigEvent)) -> R<String> {
    let bid = batch_id("");
    let (inputs, hash) = {
        let c = dbh.lock().map_err(|_| "数据库锁异常")?;
        (build_inputs(&c, &items, default_dir)?, db::get_settings(&c)?.hash_verify)
    };
    let plans = migration::plan_items(inputs);
    let (mut done, mut failed) = (0, 0);
    for p in plans {
        let mid = {
            let c = dbh.lock().map_err(|_| "数据库锁异常")?;
            db::insert_migration(&c, &bid, "migrate", p.project_id, &p.name, &p.src, &p.dst, None)?
        };
        if !p.ok {
            let msg = p.risks.iter().filter(|r| r.level == "error").map(|r| r.message.clone()).collect::<Vec<_>>().join("；");
            let c = dbh.lock().map_err(|_| "数据库锁异常")?;
            db::set_migration_status(&c, mid, "failed", Some(&msg))?;
            emit(MigEvent::Status { migration_id: mid, project_id: p.project_id, status: "failed".into(), error: Some(msg) });
            failed += 1;
            continue;
        }
        match migration::run_one(dbh, mid, &RunOpts { hash_verify: hash, from_verify: false }, emit) {
            Ok(()) => done += 1,
            Err(_) => failed += 1,
        }
    }
    emit(MigEvent::Finished { batch_id: bid.clone(), done, failed });
    Ok(bid)
}

#[tauri::command]
pub async fn execute_migration(state: State<'_, AppState>, items: Vec<PlanRequest>, on_event: Channel<MigEvent>) -> R<String> {
    let guard = acquire(&state.migrating)?;
    let dbh = state.db.clone();
    let default_dir = state.projects_dir.clone();
    blocking(move || {
        let _g = guard;
        execute_items(&dbh, items, &default_dir, &|e| {
            let _ = on_event.send(e);
        })
    })
    .await
}

#[tauri::command]
pub fn list_migrations(state: State<AppState>) -> R<Vec<db::MigrationRow>> {
    db::list_migrations(&*state.conn()?)
}

#[tauri::command]
pub fn pending_migrations(state: State<AppState>) -> R<Vec<db::MigrationRow>> {
    db::pending_migrations(&*state.conn()?)
}

/// 撤销一批迁移：把已完成的项按相反方向再迁移一次。
pub fn undo_items(dbh: &Db, batch: &str, emit: &dyn Fn(MigEvent)) -> R<String> {
    let rows: Vec<db::MigrationRow> = {
        let c = dbh.lock().map_err(|_| "数据库锁异常")?;
        db::list_migrations(&c)?
            .into_iter()
            .filter(|m| m.batch_id == batch && m.kind == "migrate" && m.status == "done")
            .collect()
    };
    if rows.is_empty() {
        return Err("这一批没有可以撤销的迁移".into());
    }
    let hash = db::get_settings(&*dbh.lock().map_err(|_| "数据库锁异常")?)?.hash_verify;
    let bid = batch_id("undo-");
    let (mut done, mut failed) = (0, 0);
    for m in rows {
        let pid = m.project_id.unwrap_or(0);
        let (mid, current) = {
            let c = dbh.lock().map_err(|_| "数据库锁异常")?;
            let mid = db::insert_migration(&c, &bid, "undo", pid, &m.project_name, &m.dst, &m.src, Some(m.id))?;
            (mid, db::get_project(&c, pid).ok().map(|p| p.path))
        };
        let reject = if Path::new(&m.src).symlink_metadata().is_ok() {
            Some(format!("原路径已被占用：{}", m.src))
        } else if !Path::new(&m.dst).is_dir() {
            Some(format!("新位置已不存在：{}", m.dst))
        } else if let Some(cur) = current.filter(|c| !c.eq_ignore_ascii_case(&m.dst)) {
            Some(format!("项目已经不在迁移后的位置（当前：{cur}）"))
        } else {
            None
        };
        if let Some(msg) = reject {
            let c = dbh.lock().map_err(|_| "数据库锁异常")?;
            db::set_migration_status(&c, mid, "failed", Some(&msg))?;
            emit(MigEvent::Status { migration_id: mid, project_id: pid, status: "failed".into(), error: Some(msg) });
            failed += 1;
            continue;
        }
        match migration::run_one(dbh, mid, &RunOpts { hash_verify: hash, from_verify: false }, emit) {
            Ok(()) => {
                let c = dbh.lock().map_err(|_| "数据库锁异常")?;
                db::set_migration_status(&c, m.id, "undone", None)?;
                done += 1;
            }
            Err(_) => failed += 1,
        }
    }
    emit(MigEvent::Finished { batch_id: bid.clone(), done, failed });
    Ok(bid)
}

#[tauri::command]
pub async fn undo_batch(state: State<'_, AppState>, batch_id: String, on_event: Channel<MigEvent>) -> R<String> {
    let guard = acquire(&state.migrating)?;
    let dbh = state.db.clone();
    blocking(move || {
        let _g = guard;
        undo_items(&dbh, &batch_id, &|e| {
            let _ = on_event.send(e);
        })
    })
    .await
}

/// 处理中断的迁移。`action` 为 `continue` 或 `rollback`。
pub fn resume_one(dbh: &Db, id: i64, action: &str, emit: &dyn Fn(MigEvent)) -> R<()> {
    let (m, hash) = {
        let c = dbh.lock().map_err(|_| "数据库锁异常")?;
        (db::get_migration(&c, id)?, db::get_settings(&c)?.hash_verify)
    };
    let (src, dst) = (PathBuf::from(&m.src), PathBuf::from(&m.dst));
    let set = |status: &str, err: Option<&str>| -> R<()> {
        let c = dbh.lock().map_err(|_| "数据库锁异常")?;
        db::set_migration_status(&c, id, status, err)
    };
    let remove_dst = || -> R<()> {
        let l = crate::util::long_path(&dst);
        if l.symlink_metadata().is_ok() {
            std::fs::remove_dir_all(&l).map_err(|e| format!("删除未完成的副本失败：{e}"))?;
        }
        Ok(())
    };
    match (m.status.as_str(), action) {
        ("planned", _) => set("cancelled", Some("程序中断，未开始")),
        ("copying" | "verifying", "rollback") => {
            remove_dst()?;
            set("rolled_back", Some("程序中断后已回滚"))
        }
        ("copying" | "verifying", "continue") => {
            remove_dst()?;
            migration::run_one(dbh, id, &RunOpts { hash_verify: hash, from_verify: false }, emit)
        }
        ("deleting_source", "continue") => {
            if src.is_dir() {
                migration::run_one(dbh, id, &RunOpts { hash_verify: hash, from_verify: true }, emit)
            } else if dst.is_dir() {
                let c = dbh.lock().map_err(|_| "数据库锁异常")?;
                if let Some(pid) = m.project_id {
                    let markers = db::get_settings(&c)?.markers;
                    db::set_project_path(&c, pid, &m.dst, Some(&scanner::detect_stacks(&dst, &markers)))?;
                }
                db::set_migration_status(&c, id, "done", None)
            } else {
                Err("原目录和新位置都找不到，请检查回收站".into())
            }
        }
        ("deleting_source", "rollback") => {
            if src.is_dir() {
                remove_dst()?;
                set("rolled_back", Some("程序中断后已回滚"))
            } else {
                Err("原目录已经移入回收站，无法回滚。请选择“继续”，或先从回收站还原原目录".into())
            }
        }
        (s, a) => Err(format!("状态 {s} 不支持操作 {a}")),
    }
}

#[tauri::command]
pub async fn resume_migration(state: State<'_, AppState>, id: i64, action: String, on_event: Channel<MigEvent>) -> R<()> {
    let guard = acquire(&state.migrating)?;
    let dbh = state.db.clone();
    blocking(move || {
        let _g = guard;
        resume_one(&dbh, id, &action, &|e| {
            let _ = on_event.send(e);
        })
    })
    .await
}

// ---------------------------------------------------------------- Git 历史（只读）

fn require_git(state: &AppState) -> R<()> {
    if state.git_version.is_none() {
        return Err("未检测到 Git".into());
    }
    Ok(())
}

#[tauri::command]
pub async fn git_log(state: State<'_, AppState>, project_id: i64, skip: usize, limit: usize) -> R<git::GitLog> {
    require_git(&state)?;
    let root = project_root(&state, project_id)?;
    let limit = limit.clamp(1, 2000);
    blocking(move || git::git_log(&root, skip, limit)).await
}

#[tauri::command]
pub async fn git_commit_detail(state: State<'_, AppState>, project_id: i64, hash: String) -> R<git::CommitDetail> {
    require_git(&state)?;
    let root = project_root(&state, project_id)?;
    blocking(move || git::commit_detail(&root, &hash)).await
}

#[tauri::command]
pub async fn git_working_changes(state: State<'_, AppState>, project_id: i64) -> R<Vec<git::FileChange>> {
    require_git(&state)?;
    let root = project_root(&state, project_id)?;
    blocking(move || git::working_changes(&root)).await
}

// ---------------------------------------------------------------- GitHub

/// 网络操作同一时间只允许一个，避免同时推送同一个仓库。
fn net_guard(state: &AppState) -> R<BusyGuard> {
    if state.net_busy.swap(true, Ordering::SeqCst) {
        return Err("有一个 GitHub 操作正在进行，请稍候".into());
    }
    Ok(BusyGuard(state.net_busy.clone()))
}

#[tauri::command]
pub async fn github_account() -> R<github::Account> {
    blocking(|| Ok(github::account())).await
}

/// 在后台开始登录 GitHub。进度通过 `github-login` 事件推送：先给出验证码，最后给出结果。
#[tauri::command]
pub fn github_login(app: AppHandle, state: State<AppState>) -> R<()> {
    // 上一次没完成的登录先结束掉
    if let Some(old) = state.login.lock().map_err(|_| "锁异常")?.take() {
        if let Ok(mut c) = old.lock() {
            let _ = c.kill();
        }
    }
    let a = app.clone();
    let child = github::start_login(move |ev| {
        let _ = a.emit_to("main", "github-login", ev);
    })?;
    *state.login.lock().map_err(|_| "锁异常")? = Some(child);
    Ok(())
}

#[tauri::command]
pub fn github_login_cancel(state: State<AppState>) {
    if let Some(c) = state.login.lock().ok().and_then(|mut g| g.take()) {
        if let Ok(mut c) = c.lock() {
            let _ = c.kill();
        }
    }
}

#[tauri::command]
pub async fn github_logout() -> R<()> {
    blocking(|| {
        let p = github::gh_path().ok_or("未安装 GitHub CLI")?;
        let o = std::process::Command::new(p)
            .args(["auth", "logout", "--hostname", "github.com"])
            .stdin(std::process::Stdio::null())
            .creation_flags(crate::util::CREATE_NO_WINDOW)
            .output()
            .map_err(|e| e.to_string())?;
        if !o.status.success() {
            return Err(String::from_utf8_lossy(&o.stderr).trim().to_string());
        }
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn git_set_identity(name: String, email: String) -> R<()> {
    blocking(move || github::set_identity(&name, &email)).await
}

#[tauri::command]
pub async fn github_repos() -> R<Vec<github::Repo>> {
    blocking(github::list_repos).await
}

/// 克隆到母文件夹下并登记为项目。
#[tauri::command]
pub async fn github_clone(state: State<'_, AppState>, full_name: String, parent: String, folder: String) -> R<Project> {
    check_folder_name(folder.trim())?;
    let dest = normalize_lexical(&parent)?.join(folder.trim());
    let _g = net_guard(&state)?;
    let d2 = dest.clone();
    blocking(move || github::clone_repo(&full_name, &d2)).await?;
    let conn = state.conn()?;
    let id = add_one(&conn, &display_path(&dest))?;
    get_full(&conn, id)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PublishPreview {
    pending: github::PendingFiles,
    suggested_name: String,
    gitignore: String,
}

#[tauri::command]
pub async fn github_pending(state: State<'_, AppState>, project_id: i64, with_gitignore: bool) -> R<PublishPreview> {
    let p = db::get_project(&*state.conn()?, project_id)?;
    blocking(move || {
        let dir = PathBuf::from(&p.path);
        let gi = github::gitignore_template(&p.stacks);
        let use_gi = with_gitignore && !dir.join(".gitignore").exists();
        Ok(PublishPreview {
            pending: github::pending_files(&dir, use_gi.then_some(gi.as_str()))?,
            suggested_name: github::suggest_repo_name(&p.name),
            gitignore: gi,
        })
    })
    .await
}

fn after_net(state: &AppState, id: i64, dir: &Path) {
    let info = git::git_info(dir);
    if let Ok(c) = state.conn() {
        let _ = db::set_git_remote(&c, id, info.remote.as_deref());
    }
}

#[tauri::command]
pub async fn github_publish(state: State<'_, AppState>, project_id: i64, options: github::PublishOptions) -> R<String> {
    let p = db::get_project(&*state.conn()?, project_id)?;
    let _g = net_guard(&state)?;
    let dir = PathBuf::from(&p.path);
    let d2 = dir.clone();
    let r = blocking(move || github::publish(&d2, &p.stacks, &options)).await;
    after_net(&state, project_id, &dir);
    r
}

#[tauri::command]
pub async fn github_sync(state: State<'_, AppState>, project_id: i64, action: String, message: Option<String>) -> R<String> {
    let root = project_root(&state, project_id)?;
    let _g = net_guard(&state)?;
    let d = root.clone();
    let r = blocking(move || match action.as_str() {
        "commit" => github::commit_and_push(&d, message.as_deref().unwrap_or(""), false),
        "commitPush" => github::commit_and_push(&d, message.as_deref().unwrap_or(""), true),
        "push" => github::push(&d),
        "pull" => github::pull(&d),
        "fetch" => github::fetch(&d).map(|_| "已获取远程最新状态".into()),
        other => Err(format!("未知操作 {other}")),
    })
    .await;
    after_net(&state, project_id, &root);
    r
}

// ---------------------------------------------------------------- GitHub Release

/// 项目远程地址对应的 GitHub 仓库（owner/name）
fn remote_repo(p: &Project) -> Option<String> {
    p.git_remote
        .as_deref()
        .and_then(github::web_url)
        .map(|u| u.trim_start_matches("https://github.com/").to_string())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReleaseInfoResp {
    /// 发布用的仓库：优先用项目关联的 GitHub 远程，其次是上次选择的仓库
    repo: Option<String>,
    from_remote: bool,
    releases: Vec<release::ReleaseInfo>,
    releases_error: Option<String>,
    artifacts: Vec<release::Artifact>,
    suggested_tag: String,
    has_browser_data: bool,
    project_path: String,
    project_name: String,
}

#[tauri::command]
pub async fn release_info(state: State<'_, AppState>, project_id: i64) -> R<ReleaseInfoResp> {
    let p = db::get_project(&*state.conn()?, project_id)?;
    blocking(move || {
        let remote = remote_repo(&p);
        let repo = remote.clone().or(p.release_repo.clone());
        let (releases, err) = match &repo {
            Some(r) => match release::list_releases(r) {
                Ok(v) => (v, None),
                Err(e) => (vec![], Some(e)),
            },
            None => (vec![], None),
        };
        let latest = releases.iter().find(|r| !r.is_draft).map(|r| r.tag_name.as_str());
        let dir = PathBuf::from(&p.path);
        Ok(ReleaseInfoResp {
            suggested_tag: release::next_tag(latest),
            from_remote: remote.is_some(),
            artifacts: release::detect_artifacts(&dir),
            has_browser_data: release::has_browser_data(&dir),
            releases,
            releases_error: err,
            repo,
            project_path: p.path.clone(),
            project_name: p.name.clone(),
        })
    })
    .await
}

#[tauri::command]
pub fn release_set_repo(state: State<AppState>, project_id: i64, repo: Option<String>) -> R<()> {
    if let Some(r) = &repo {
        if !github::valid_full_name(r) {
            return Err("仓库名格式不对".into());
        }
    }
    db::set_release_repo(&*state.conn()?, project_id, repo.as_deref())
}

/// 新建一个只有 README 的仓库给这个项目发布 Release 用。
#[tauri::command]
pub async fn release_create_repo(state: State<'_, AppState>, project_id: i64, name: String, private: bool, description: String) -> R<String> {
    let _g = net_guard(&state)?;
    let full = blocking(move || release::create_repo(&name, private, &description)).await?;
    db::set_release_repo(&*state.conn()?, project_id, Some(&full))?;
    Ok(full)
}

/// 文件大小，用于在界面上显示手动添加的附件
#[tauri::command]
pub fn file_sizes(paths: Vec<String>) -> Vec<Option<u64>> {
    paths.iter().map(|p| std::fs::metadata(p).ok().filter(|m| m.is_file()).map(|m| m.len())).collect()
}

/// 在后台开始发布，立即返回任务 id。进度通过 `task-update` 事件推送，关闭弹窗不影响上传。
#[tauri::command]
pub fn release_start(app: AppHandle, state: State<AppState>, project_id: i64, request: release::PublishRelease) -> R<u64> {
    let p = db::get_project(&*state.conn()?, project_id)?;
    let tag = request.tag.trim().to_string();
    let key = format!("{}@{}", request.repo.to_lowercase(), tag);
    let notify: tasks::Notify = Arc::new(move |t| {
        let _ = app.emit_to("main", "task-update", t);
    });
    let h = state.tasks.start(Some(notify), "release", &format!("{} · {tag}", p.name), Some(project_id), &key)?;
    let id = h.id;
    let dbh = state.db.clone();
    std::thread::spawn(move || {
        let r = release::publish(&request, &h);
        if r.is_ok() && remote_repo(&p).as_deref() != Some(request.repo.as_str()) {
            if let Ok(c) = dbh.lock() {
                let _ = db::set_release_repo(&c, project_id, Some(&request.repo));
            }
        }
        h.finish(r);
    });
    Ok(id)
}

#[tauri::command]
pub fn list_tasks(state: State<AppState>) -> Vec<tasks::Task> {
    state.tasks.list()
}

#[tauri::command]
pub fn cancel_task(state: State<AppState>, id: u64) -> bool {
    state.tasks.cancel(id)
}

#[tauri::command]
pub fn dismiss_task(state: State<AppState>, id: u64) {
    state.tasks.dismiss(id)
}

/// 窗口外观：是否启用 Mica、系统强调色（每次调用都重新读取，系统里改了颜色能跟着变）。
#[tauri::command]
pub fn system_appearance(state: State<AppState>) -> crate::appearance::Appearance {
    crate::appearance::Appearance {
        mica: state.mica.load(Ordering::SeqCst),
        accent: crate::appearance::system_accent(),
        build: crate::appearance::windows_build(),
        system_dark: crate::appearance::system_dark(),
    }
}

/// 同步窗口标题栏和 Mica 的深浅色。`dark` 是前端算好的实际深浅色。
#[tauri::command]
pub async fn set_window_theme(app: AppHandle, state: State<'_, AppState>, dark: bool) -> R<()> {
    let mica = state.mica.load(Ordering::SeqCst);
    let a = app.clone();
    app.run_on_main_thread(move || crate::appearance::set_theme(&a, dark, mica)).map_err(|e| e.to_string())
}

/// 内置编辑器里未保存的文件数量，退出时用来提醒。
#[tauri::command]
pub fn editor_set_unsaved(state: State<AppState>, count: usize) {
    state.unsaved.store(count, Ordering::SeqCst);
}

/// 用户确认后退出（有后台任务时由前端二次确认）。
#[tauri::command]
pub fn quit_app(app: AppHandle) {
    app.exit(0);
}

#[tauri::command]
pub fn github_open_web(app: AppHandle, state: State<AppState>, project_id: i64) -> R<()> {
    let p = db::get_project(&*state.conn()?, project_id)?;
    let url = p.git_remote.as_deref().and_then(github::web_url).ok_or("这个项目没有关联 GitHub 仓库")?;
    app.opener().open_url(url, None::<&str>).map_err(|e| e.to_string())
}

fn is_allowed_open_url(url: &str) -> bool {
    if url.is_empty() || url.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return false;
    }
    if url.starts_with("https://github.com/") {
        return true;
    }
    for prefix in [
        "http://127.0.0.1:",
        "https://127.0.0.1:",
        "http://localhost:",
        "https://localhost:",
    ] {
        if let Some(rest) = url.strip_prefix(prefix) {
            let port_part = rest.split(['/', '?', '#']).next().unwrap_or("");
            if let Ok(port) = port_part.parse::<u16>() {
                return port > 0;
            }
        }
    }
    false
}

#[tauri::command]
pub fn open_url(app: AppHandle, url: String) -> R<()> {
    if !is_allowed_open_url(&url) {
        return Err("只允许打开 GitHub 或本机回环（127.0.0.1 / localhost）链接".into());
    }
    app.opener().open_url(url, None::<&str>).map_err(|e| e.to_string())
}

// ---------------------------------------------------------------- 窗口

#[tauri::command]
pub fn show_main(app: AppHandle, browse: Option<i64>) {
    if let Some(q) = app.get_webview_window("quick") {
        let _ = q.hide();
    }
    tray::show_main(&app);
    if let Some(id) = browse {
        let _ = app.emit_to("main", "browse-project", id);
    }
}

#[tauri::command]
pub fn hide_quick(app: AppHandle) {
    if let Some(q) = app.get_webview_window("quick") {
        let _ = q.hide();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn test_db() -> Db {
        let c = Connection::open_in_memory().unwrap();
        db::init(&c).unwrap();
        Arc::new(Mutex::new(c))
    }

    fn make_project(root: &Path) {
        fs::create_dir_all(root.join("src")).unwrap();
        fs::write(root.join("package.json"), "{}").unwrap();
        fs::write(root.join("src/a.txt"), "hello").unwrap();
    }

    /// 并行检查磁盘后，顺序和结果都应与串行一致（包括不存在的路径）。
    #[test]
    fn par_map_keeps_order() {
        let t = tempfile::tempdir().unwrap();
        let dbh = test_db();
        let c = dbh.lock().unwrap();
        for i in 0..23 {
            let d = t.path().join(format!("p{i:02}"));
            make_project(&d);
            add_one(&c, &display_path(&d)).unwrap();
        }
        fs::remove_dir_all(t.path().join("p05")).unwrap();
        let list = db::list_projects(&c).unwrap();
        let serial: Vec<_> = list.clone().into_iter().map(fill_disk).collect();
        let parallel = par_map(list, fill_disk);
        let key = |v: &[Project]| v.iter().map(|p| (p.id, p.exists, p.modified_at.clone())).collect::<Vec<_>>();
        assert_eq!(key(&serial), key(&parallel));
        assert_eq!(parallel.iter().filter(|p| !p.exists).count(), 1);
    }

    /// 完整流程：迁移 → 撤销。会把临时目录放入回收站。
    #[test]
    fn migrate_then_undo() {
        let t = tempfile::tempdir().unwrap();
        let src = t.path().join("old").join("proj");
        make_project(&src);
        let root = t.path().join("Projects");
        let dbh = test_db();
        let pid = {
            let c = dbh.lock().unwrap();
            let id = add_one(&c, &display_path(&src)).unwrap();
            db::update_project(&c, id, &ProjectPatch { category: Some("工作/客户A".into()), ..Default::default() }).unwrap();
            let mut s = db::get_settings(&c).unwrap();
            s.migration_root = display_path(&root);
            s.hash_verify = true;
            db::save_settings(&c, &s).unwrap();
            id
        };
        let events = Mutex::new(vec![]);
        let bid = execute_items(&dbh, vec![PlanRequest { project_id: pid, dst: None }], &root, &|e| {
            events.lock().unwrap().push(format!("{e:?}"))
        })
        .unwrap();
        let dst = root.join("工作").join("客户A").join("proj");
        assert!(dst.join("src/a.txt").is_file(), "新位置应有文件");
        assert!(!src.exists(), "原目录应已移入回收站");
        let p = db::get_project(&dbh.lock().unwrap(), pid).unwrap();
        assert!(p.path.eq_ignore_ascii_case(&display_path(&dst)), "{} vs {}", p.path, dst.display());
        assert!(events.lock().unwrap().iter().any(|e| e.contains("Finished")));

        // 原路径被占用时拒绝撤销
        fs::create_dir_all(&src).unwrap();
        undo_items(&dbh, &bid, &|_| {}).unwrap();
        assert!(dst.is_dir(), "拒绝撤销时不能动新位置");
        fs::remove_dir(&src).unwrap();

        // 正常撤销
        undo_items(&dbh, &bid, &|_| {}).unwrap();
        assert!(src.join("src/a.txt").is_file());
        assert!(!dst.exists());
        let p = db::get_project(&dbh.lock().unwrap(), pid).unwrap();
        assert!(p.path.eq_ignore_ascii_case(&display_path(&src)));
        let rows = db::list_migrations(&dbh.lock().unwrap()).unwrap();
        assert!(rows.iter().any(|r| r.kind == "migrate" && r.status == "undone"));
    }

    #[test]
    fn resume_interrupted_copy_rolls_back() {
        let t = tempfile::tempdir().unwrap();
        let src = t.path().join("proj");
        make_project(&src);
        let dst = t.path().join("new");
        migration::copy_tree(&src, &dst, |_, _, _| {}).unwrap();
        let dbh = test_db();
        let mid = {
            let c = dbh.lock().unwrap();
            let pid = add_one(&c, &display_path(&src)).unwrap();
            let mid = db::insert_migration(&c, "b", "migrate", pid, "p", &display_path(&src), &display_path(&dst), None).unwrap();
            db::set_migration_status(&c, mid, "copying", None).unwrap();
            mid
        };
        assert_eq!(db::pending_migrations(&dbh.lock().unwrap()).unwrap().len(), 1);
        resume_one(&dbh, mid, "rollback", &|_| {}).unwrap();
        assert!(!dst.exists());
        assert!(src.is_dir());
        assert!(db::pending_migrations(&dbh.lock().unwrap()).unwrap().is_empty());
    }

    #[test]
    fn plan_uses_template_and_remote() {
        let t = tempfile::tempdir().unwrap();
        let src = t.path().join("proj");
        make_project(&src);
        let dbh = test_db();
        let c = dbh.lock().unwrap();
        let pid = add_one(&c, &display_path(&src)).unwrap();
        db::set_git_remote(&c, pid, Some("git@github.com:me/proj.git")).unwrap();
        let mut s = db::get_settings(&c).unwrap();
        s.migration_root = r"D:\Root".into();
        s.path_template = r"{root}\{host}\{owner}\{name}".into();
        db::save_settings(&c, &s).unwrap();
        let dd = Path::new(r"D:\App\projects");
        let inputs = build_inputs(&c, &[PlanRequest { project_id: pid, dst: None }], dd).unwrap();
        assert_eq!(inputs[0].dst.as_ref().unwrap(), &PathBuf::from(r"D:\Root\github.com\me\proj"));
        let custom = build_inputs(&c, &[PlanRequest { project_id: pid, dst: Some(r"E:\x\y\".into()) }], dd).unwrap();
        assert_eq!(custom[0].dst.as_ref().unwrap(), &PathBuf::from(r"E:\x\y"));
    }

    /// 迁移根目录留空时，和新建项目用同一个文件夹：先看“新建项目”的设置，也没填就用程序的 projects 文件夹。
    #[test]
    fn empty_migration_root_follows_projects_root() {
        let dbh = test_db();
        let c = dbh.lock().unwrap();
        let dd = Path::new(r"D:\App\projects");
        assert_eq!(effective_migration_root(&c, dd).unwrap(), r"D:\App\projects");
        let mut s = db::get_settings(&c).unwrap();
        s.new_project_root = r"E:\Work".into();
        db::save_settings(&c, &s).unwrap();
        assert_eq!(effective_migration_root(&c, dd).unwrap(), r"E:\Work");
        s.migration_root = r" F:\Mig ".into();
        db::save_settings(&c, &s).unwrap();
        assert_eq!(effective_migration_root(&c, dd).unwrap(), r"F:\Mig");
    }

    #[test]
    fn create_project_in_parent() {
        let t = tempfile::tempdir().unwrap();
        let parent = t.path().join("新项目");
        let dbh = test_db();
        let c = dbh.lock().unwrap();
        let mut s = db::get_settings(&c).unwrap();
        s.new_project_root = display_path(&parent);
        db::save_settings(&c, &s).unwrap();

        let req = CreateRequest {
            name: "我的 工具".into(),
            category: "个人".into(),
            tags: vec!["新".into()],
            notes: "说明".into(),
            git_init: crate::git::git_version().is_some(),
            readme: true,
            ..Default::default()
        };
        let fallback = t.path().join("fallback");
        let id = create_in(&c, &req, true, &fallback).unwrap();
        let dir = parent.join("我的 工具");
        assert!(dir.join("README.md").is_file());
        assert!(std::fs::read_to_string(dir.join("README.md")).unwrap().contains("说明"));
        if req.git_init {
            assert!(dir.join(".git").is_dir());
        }
        let p = db::get_project(&c, id).unwrap();
        assert_eq!((p.category.as_str(), p.tags.clone()), ("个人", vec!["新".to_string()]));
        assert!(p.path.eq_ignore_ascii_case(&display_path(&dir)));

        // 同名、非法字符、保留名都拒绝，且不留下文件夹
        assert!(create_in(&c, &req, true, &fallback).unwrap_err().contains("已存在"));
        for bad in ["a/b", "a:b", "CON", "x.", ""] {
            let r = CreateRequest { name: bad.into(), ..Default::default() };
            assert!(create_in(&c, &r, true, &fallback).is_err(), "{bad} 应被拒绝");
        }
        // 指定的母文件夹优先；没装 Git 时要求 git init 会失败并清理
        let other = t.path().join("other");
        let r = CreateRequest { name: "p2".into(), parent: Some(display_path(&other)), git_init: true, ..Default::default() };
        assert!(create_in(&c, &r, false, &fallback).is_err());
        assert!(!other.join("p2").exists());
        let r = CreateRequest { name: "p2".into(), parent: Some(display_path(&other)), ..Default::default() };
        create_in(&c, &r, false, &fallback).unwrap();
        assert!(other.join("p2").is_dir());
        // 设置为空时落到程序自带的默认文件夹
        s.new_project_root = String::new();
        db::save_settings(&c, &s).unwrap();
        create_in(&c, &CreateRequest { name: "p3".into(), ..Default::default() }, false, &fallback).unwrap();
        assert!(fallback.join("p3").is_dir());
    }

    #[test]
    fn add_duplicate_and_normalize() {
        let t = tempfile::tempdir().unwrap();
        make_project(&t.path().join("Proj"));
        let dbh = test_db();
        let c = dbh.lock().unwrap();
        let p = format!("{}\\", display_path(&t.path().join("Proj")));
        let id = add_one(&c, &p).unwrap();
        let proj = db::get_project(&c, id).unwrap();
        assert!(!proj.path.ends_with('\\'));
        assert_eq!(proj.stacks, vec!["Node"]);
        let upper = display_path(&t.path().join("PROJ"));
        assert!(add_one(&c, &upper).unwrap_err().contains("已经登记过"));
        assert!(add_one(&c, r"Z:\no\such\dir").is_err());
    }

    #[test]
    fn open_url_allows_github_and_loopback_only() {
        assert!(is_allowed_open_url("https://github.com/user/repo"));
        assert!(is_allowed_open_url("http://127.0.0.1:8080"));
        assert!(is_allowed_open_url("http://127.0.0.1:3000/dashboard?tab=1"));
        assert!(is_allowed_open_url("https://localhost:8443/"));
        assert!(!is_allowed_open_url("http://127.0.0.1:0"));
        assert!(!is_allowed_open_url("http://127.0.0.1.evil.com:8080"));
        assert!(!is_allowed_open_url("http://example.com"));
        assert!(!is_allowed_open_url("file:///C:/Windows/System32/cmd.exe"));
        assert!(!is_allowed_open_url("http://127.0.0.1:8080/a b"));
    }
}
