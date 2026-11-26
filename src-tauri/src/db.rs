//! SQLite 存储：表结构迁移、项目/标签/设置/打开方式/迁移记录的读写。

use std::collections::HashMap;
use std::path::Path;

use rusqlite::{params, Connection, OptionalExtension, Row};
use serde::{Deserialize, Serialize};

use crate::util::now;

/// 每个元素是一个版本的迁移脚本；`PRAGMA user_version` 记录已经执行到第几个。
const MIGRATIONS: &[&str] = &[
    // v1
    r#"
    CREATE TABLE projects (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        name TEXT NOT NULL,
        path TEXT NOT NULL UNIQUE COLLATE NOCASE,
        category TEXT NOT NULL DEFAULT '',
        status TEXT NOT NULL DEFAULT 'active',
        stack TEXT NOT NULL DEFAULT '',
        notes TEXT NOT NULL DEFAULT '',
        favorite INTEGER NOT NULL DEFAULT 0,
        git_remote TEXT,
        default_launcher TEXT,
        added_at TEXT NOT NULL,
        last_opened_at TEXT
    );
    CREATE TABLE tags (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        name TEXT NOT NULL UNIQUE COLLATE NOCASE
    );
    CREATE TABLE project_tags (
        project_id INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
        tag_id INTEGER NOT NULL REFERENCES tags(id) ON DELETE CASCADE,
        PRIMARY KEY (project_id, tag_id)
    );
    CREATE TABLE scan_roots (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        path TEXT NOT NULL UNIQUE COLLATE NOCASE
    );
    CREATE TABLE settings (
        key TEXT PRIMARY KEY,
        value TEXT NOT NULL
    );
    CREATE TABLE launchers (
        id TEXT PRIMARY KEY,
        name TEXT NOT NULL,
        program TEXT NOT NULL,
        args TEXT NOT NULL DEFAULT '',
        terminal INTEGER NOT NULL DEFAULT 0,
        builtin INTEGER NOT NULL DEFAULT 0,
        sort INTEGER NOT NULL DEFAULT 0
    );
    CREATE TABLE migrations (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        batch_id TEXT NOT NULL,
        kind TEXT NOT NULL DEFAULT 'migrate',
        project_id INTEGER,
        project_name TEXT NOT NULL DEFAULT '',
        src TEXT NOT NULL,
        dst TEXT NOT NULL,
        status TEXT NOT NULL,
        files INTEGER NOT NULL DEFAULT 0,
        bytes INTEGER NOT NULL DEFAULT 0,
        error TEXT,
        undo_of INTEGER,
        created_at TEXT NOT NULL,
        started_at TEXT,
        finished_at TEXT
    );
    CREATE INDEX idx_migrations_batch ON migrations(batch_id);
    "#,
    // v2：项目发布 Release 用的 GitHub 仓库（owner/name）。项目本身不是 Git 仓库时也能发布。
    r#"
    ALTER TABLE projects ADD COLUMN release_repo TEXT;
    "#,
    // v3：运行环境页改用户 PATH 和 Python 默认版本前的备份。data 是改之前那几个变量的原值（JSON）。
    r#"
    CREATE TABLE env_backups (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        at TEXT NOT NULL,
        reason TEXT NOT NULL,
        data TEXT NOT NULL
    );
    "#,
    // v4：服务器连接与管理（便携主密码保险库、主机清单、TOFU 主机指纹、快捷运维命令）。
    r#"
    CREATE TABLE server_vault (
        id INTEGER PRIMARY KEY CHECK (id = 1),
        salt BLOB NOT NULL,
        verify_nonce BLOB NOT NULL,
        verify_cipher BLOB NOT NULL,
        kdf_params TEXT NOT NULL,
        idle_lock_minutes INTEGER NOT NULL DEFAULT 30,
        updated_at TEXT NOT NULL
    );
    CREATE TABLE servers (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        name TEXT NOT NULL,
        group_name TEXT NOT NULL DEFAULT '',
        host TEXT NOT NULL,
        port INTEGER NOT NULL DEFAULT 22,
        username TEXT NOT NULL,
        auth_kind TEXT NOT NULL DEFAULT 'password',
        secret_nonce BLOB,
        secret_cipher BLOB,
        key_path TEXT NOT NULL DEFAULT '',
        tags TEXT NOT NULL DEFAULT '',
        notes TEXT NOT NULL DEFAULT '',
        created_at TEXT NOT NULL,
        last_connected_at TEXT
    );
    CREATE TABLE server_host_keys (
        host_port TEXT PRIMARY KEY,
        key_type TEXT NOT NULL,
        fingerprint TEXT NOT NULL,
        trusted_at TEXT NOT NULL
    );
    CREATE TABLE server_snippets (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        group_name TEXT NOT NULL DEFAULT '常用',
        name TEXT NOT NULL,
        command TEXT NOT NULL,
        description TEXT NOT NULL DEFAULT '',
        auto_enter INTEGER NOT NULL DEFAULT 1,
        sort INTEGER NOT NULL DEFAULT 0
    );
    "#,
    // v5：服务器一键端口隧道（SSH 本地端口转发配置）。
    r#"
    CREATE TABLE server_tunnels (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        server_id INTEGER NOT NULL REFERENCES servers(id) ON DELETE CASCADE,
        name TEXT NOT NULL,
        local_port INTEGER NOT NULL,
        remote_host TEXT NOT NULL DEFAULT '127.0.0.1',
        remote_port INTEGER NOT NULL,
        open_in_browser INTEGER NOT NULL DEFAULT 1,
        created_at TEXT NOT NULL
    );
    CREATE INDEX idx_server_tunnels_server ON server_tunnels(server_id);
    "#,
];

pub fn open(db_path: &Path) -> Result<Connection, String> {
    let conn = Connection::open(db_path).map_err(|e| format!("无法打开数据库 {}：{e}", db_path.display()))?;
    init(&conn)?;
    Ok(conn)
}

pub fn init(conn: &Connection) -> Result<(), String> {
    conn.execute_batch("PRAGMA foreign_keys = ON; PRAGMA journal_mode = WAL;")
        .map_err(|e| e.to_string())?;
    let version: i64 = conn
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .map_err(|e| e.to_string())?;
    for (i, sql) in MIGRATIONS.iter().enumerate() {
        let v = i as i64 + 1;
        if v > version {
            conn.execute_batch(&format!("BEGIN; {sql}; PRAGMA user_version = {v}; COMMIT;"))
                .map_err(|e| format!("数据库升级到 v{v} 失败：{e}"))?;
        }
    }
    seed_launchers(conn)?;
    Ok(())
}

pub fn schema_version(conn: &Connection) -> i64 {
    conn.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap_or(0)
}

// ---------------------------------------------------------------- 项目

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct Project {
    pub id: i64,
    pub name: String,
    pub path: String,
    pub category: String,
    pub status: String,
    pub stacks: Vec<String>,
    pub notes: String,
    pub favorite: bool,
    pub git_remote: Option<String>,
    pub default_launcher: Option<String>,
    pub release_repo: Option<String>,
    pub tags: Vec<String>,
    pub added_at: String,
    pub last_opened_at: Option<String>,
    /// 以下两个字段在读取时根据磁盘计算，不存入数据库。
    pub exists: bool,
    pub modified_at: Option<String>,
}

pub const STATUSES: &[&str] = &["active", "paused", "archived"];

fn row_to_project(r: &Row) -> rusqlite::Result<Project> {
    let stack: String = r.get("stack")?;
    Ok(Project {
        id: r.get("id")?,
        name: r.get("name")?,
        path: r.get("path")?,
        category: r.get("category")?,
        status: r.get("status")?,
        stacks: split_list(&stack),
        notes: r.get("notes")?,
        favorite: r.get::<_, i64>("favorite")? != 0,
        git_remote: r.get("git_remote")?,
        default_launcher: r.get("default_launcher")?,
        release_repo: r.get("release_repo")?,
        tags: vec![],
        added_at: r.get("added_at")?,
        last_opened_at: r.get("last_opened_at")?,
        exists: false,
        modified_at: None,
    })
}

pub fn split_list(s: &str) -> Vec<String> {
    s.split(',').map(|x| x.trim()).filter(|x| !x.is_empty()).map(String::from).collect()
}

fn tags_by_project(conn: &Connection) -> rusqlite::Result<HashMap<i64, Vec<String>>> {
    let mut st = conn.prepare(
        "SELECT pt.project_id, t.name FROM project_tags pt JOIN tags t ON t.id = pt.tag_id ORDER BY t.name",
    )?;
    let mut map: HashMap<i64, Vec<String>> = HashMap::new();
    let rows = st.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?;
    for row in rows {
        let (id, name) = row?;
        map.entry(id).or_default().push(name);
    }
    Ok(map)
}

/// 读取所有项目（不含磁盘信息）。
pub fn list_projects(conn: &Connection) -> Result<Vec<Project>, String> {
    let tags = tags_by_project(conn).map_err(|e| e.to_string())?;
    let mut st = conn.prepare("SELECT * FROM projects ORDER BY name COLLATE NOCASE").map_err(|e| e.to_string())?;
    let list = st
        .query_map([], row_to_project)
        .map_err(|e| e.to_string())?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| e.to_string())?;
    Ok(list
        .into_iter()
        .map(|mut p| {
            p.tags = tags.get(&p.id).cloned().unwrap_or_default();
            p
        })
        .collect())
}

pub fn get_project(conn: &Connection, id: i64) -> Result<Project, String> {
    let mut p = conn
        .query_row("SELECT * FROM projects WHERE id = ?1", [id], row_to_project)
        .optional()
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("项目不存在（id={id}）"))?;
    let mut st = conn
        .prepare("SELECT t.name FROM project_tags pt JOIN tags t ON t.id = pt.tag_id WHERE pt.project_id = ?1 ORDER BY t.name")
        .map_err(|e| e.to_string())?;
    p.tags = st
        .query_map([id], |r| r.get(0))
        .map_err(|e| e.to_string())?
        .collect::<rusqlite::Result<Vec<String>>>()
        .map_err(|e| e.to_string())?;
    Ok(p)
}

pub fn find_project_by_path(conn: &Connection, path: &str) -> Result<Option<i64>, String> {
    conn.query_row("SELECT id FROM projects WHERE path = ?1", [path], |r| r.get(0))
        .optional()
        .map_err(|e| e.to_string())
}

pub struct NewProject<'a> {
    pub name: &'a str,
    pub path: &'a str,
    pub stacks: &'a [String],
}

/// 新增项目。路径已存在时返回 `Err("DUPLICATE:<id>")`。
pub fn insert_project(conn: &Connection, p: &NewProject) -> Result<i64, String> {
    if let Some(id) = find_project_by_path(conn, p.path)? {
        return Err(format!("DUPLICATE:{id}"));
    }
    conn.execute(
        "INSERT INTO projects (name, path, stack, added_at) VALUES (?1, ?2, ?3, ?4)",
        params![p.name, p.path, p.stacks.join(","), now()],
    )
    .map_err(|e| e.to_string())?;
    Ok(conn.last_insert_rowid())
}

#[derive(Deserialize, Default, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct ProjectPatch {
    pub name: Option<String>,
    pub category: Option<String>,
    pub status: Option<String>,
    pub notes: Option<String>,
    pub favorite: Option<bool>,
    pub tags: Option<Vec<String>>,
    /// 传空字符串表示清除。
    pub default_launcher: Option<String>,
}

pub fn normalize_category(c: &str) -> String {
    c.split(['/', '\\']).map(|s| s.trim()).filter(|s| !s.is_empty()).collect::<Vec<_>>().join("/")
}

pub fn update_project(conn: &Connection, id: i64, patch: &ProjectPatch) -> Result<(), String> {
    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    apply_patch(&tx, id, patch)?;
    cleanup_tags(&tx)?;
    tx.commit().map_err(|e| e.to_string())
}

/// 供已经开启事务的调用方使用（不清理无用标签，由调用方最后统一清理）。
pub fn update_project_in_tx(tx: &Connection, id: i64, patch: &ProjectPatch) -> Result<(), String> {
    apply_patch(tx, id, patch)
}

pub fn cleanup_tags_pub(conn: &Connection) -> Result<(), String> {
    cleanup_tags(conn)
}

/// 在调用方的事务里应用修改。
fn apply_patch(tx: &Connection, id: i64, patch: &ProjectPatch) -> Result<(), String> {
    if let Some(name) = &patch.name {
        let name = name.trim();
        if name.is_empty() {
            return Err("名称不能为空".into());
        }
        tx.execute("UPDATE projects SET name = ?1 WHERE id = ?2", params![name, id]).map_err(|e| e.to_string())?;
    }
    if let Some(c) = &patch.category {
        tx.execute("UPDATE projects SET category = ?1 WHERE id = ?2", params![normalize_category(c), id])
            .map_err(|e| e.to_string())?;
    }
    if let Some(s) = &patch.status {
        if !STATUSES.contains(&s.as_str()) {
            return Err(format!("未知状态：{s}"));
        }
        tx.execute("UPDATE projects SET status = ?1 WHERE id = ?2", params![s, id]).map_err(|e| e.to_string())?;
    }
    if let Some(n) = &patch.notes {
        tx.execute("UPDATE projects SET notes = ?1 WHERE id = ?2", params![n, id]).map_err(|e| e.to_string())?;
    }
    if let Some(f) = patch.favorite {
        tx.execute("UPDATE projects SET favorite = ?1 WHERE id = ?2", params![f as i64, id])
            .map_err(|e| e.to_string())?;
    }
    if let Some(l) = &patch.default_launcher {
        let v: Option<&str> = if l.is_empty() { None } else { Some(l) };
        tx.execute("UPDATE projects SET default_launcher = ?1 WHERE id = ?2", params![v, id])
            .map_err(|e| e.to_string())?;
    }
    if let Some(tags) = &patch.tags {
        tx.execute("DELETE FROM project_tags WHERE project_id = ?1", [id]).map_err(|e| e.to_string())?;
        for t in tags {
            add_tag(tx, id, t)?;
        }
    }
    Ok(())
}

fn add_tag(conn: &Connection, project_id: i64, tag: &str) -> Result<(), String> {
    let tag = tag.trim();
    if tag.is_empty() {
        return Ok(());
    }
    conn.execute("INSERT OR IGNORE INTO tags (name) VALUES (?1)", [tag]).map_err(|e| e.to_string())?;
    let tag_id: i64 = conn
        .query_row("SELECT id FROM tags WHERE name = ?1", [tag], |r| r.get(0))
        .map_err(|e| e.to_string())?;
    conn.execute(
        "INSERT OR IGNORE INTO project_tags (project_id, tag_id) VALUES (?1, ?2)",
        params![project_id, tag_id],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

fn cleanup_tags(conn: &Connection) -> Result<(), String> {
    conn.execute("DELETE FROM tags WHERE id NOT IN (SELECT tag_id FROM project_tags)", [])
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[derive(Deserialize, Default, Debug)]
#[serde(rename_all = "camelCase")]
pub struct BatchPatch {
    pub category: Option<String>,
    pub status: Option<String>,
    pub favorite: Option<bool>,
    #[serde(default)]
    pub add_tags: Vec<String>,
    #[serde(default)]
    pub remove_tags: Vec<String>,
}

pub fn batch_update(conn: &Connection, ids: &[i64], patch: &BatchPatch) -> Result<(), String> {
    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    for &id in ids {
        apply_patch(
            &tx,
            id,
            &ProjectPatch {
                category: patch.category.clone(),
                status: patch.status.clone(),
                favorite: patch.favorite,
                ..Default::default()
            },
        )?;
        for t in &patch.add_tags {
            add_tag(&tx, id, t)?;
        }
        for t in &patch.remove_tags {
            tx.execute(
                "DELETE FROM project_tags WHERE project_id = ?1 AND tag_id = (SELECT id FROM tags WHERE name = ?2)",
                params![id, t],
            )
            .map_err(|e| e.to_string())?;
        }
    }
    cleanup_tags(&tx)?;
    tx.commit().map_err(|e| e.to_string())
}

pub fn remove_projects(conn: &Connection, ids: &[i64]) -> Result<(), String> {
    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    for id in ids {
        tx.execute("DELETE FROM projects WHERE id = ?1", [id]).map_err(|e| e.to_string())?;
    }
    cleanup_tags(&tx)?;
    tx.commit().map_err(|e| e.to_string())
}

pub fn set_project_path(conn: &Connection, id: i64, path: &str, stacks: Option<&[String]>) -> Result<(), String> {
    if let Some(other) = find_project_by_path(conn, path)? {
        if other != id {
            return Err(format!("该路径已被另一个项目登记：{path}"));
        }
    }
    conn.execute("UPDATE projects SET path = ?1 WHERE id = ?2", params![path, id]).map_err(|e| e.to_string())?;
    if let Some(s) = stacks {
        conn.execute("UPDATE projects SET stack = ?1 WHERE id = ?2", params![s.join(","), id])
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

pub fn set_git_remote(conn: &Connection, id: i64, remote: Option<&str>) -> Result<(), String> {
    conn.execute("UPDATE projects SET git_remote = ?1 WHERE id = ?2", params![remote, id])
        .map_err(|e| e.to_string())?;
    Ok(())
}

pub fn set_release_repo(conn: &Connection, id: i64, repo: Option<&str>) -> Result<(), String> {
    conn.execute("UPDATE projects SET release_repo = ?1 WHERE id = ?2", params![repo, id])
        .map_err(|e| e.to_string())?;
    Ok(())
}

pub fn touch_opened(conn: &Connection, id: i64) -> Result<(), String> {
    conn.execute("UPDATE projects SET last_opened_at = ?1 WHERE id = ?2", params![now(), id])
        .map_err(|e| e.to_string())?;
    Ok(())
}

// ---------------------------------------------------------------- 设置

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub markers: Vec<String>,
    pub excludes: Vec<String>,
    pub migration_root: String,
    pub path_template: String,
    pub hash_verify: bool,
    pub theme: String,
    pub view_mode: String,
    /// 项目列表的排序，格式“列:方向”，例如 opened:descend；manual 表示按 project_order
    pub list_sort: String,
    /// 手动排序（拖动）的结果：项目 id、分类全名、标签、技术栈的先后。不在里面的按默认规则排
    pub project_order: Vec<i64>,
    pub category_order: Vec<String>,
    pub tag_order: Vec<String>,
    pub stack_order: Vec<String>,
    pub default_launcher: String,
    pub close_to_tray: bool,
    pub global_shortcut: String,
    pub show_hidden: bool,
    /// 新建项目放在这个文件夹下；为空时使用迁移根目录。
    pub new_project_root: String,
    /// 主题色：system 跟随 Windows 强调色；或者 #rrggbb
    pub accent: String,
    /// 半透明外观：主窗口透出 Windows 11 的 Mica；系统没有 Mica 时不生效
    pub glass: bool,
}

pub const DEFAULT_MARKERS: &[&str] = &[
    ".git",
    "package.json",
    "pyproject.toml",
    "requirements.txt",
    "Cargo.toml",
    "*.sln",
    "*.csproj",
    "pom.xml",
    "build.gradle",
    "go.mod",
];

pub const DEFAULT_EXCLUDES: &[&str] = &[
    "node_modules",
    ".venv",
    "venv",
    "target",
    "dist",
    "build",
    ".git",
    "$Recycle.Bin",
    "System Volume Information",
    "Windows",
    "Program Files*",
    "ProgramData",
    "AppData",
];

impl Default for Settings {
    fn default() -> Self {
        Settings {
            markers: DEFAULT_MARKERS.iter().map(|s| s.to_string()).collect(),
            excludes: DEFAULT_EXCLUDES.iter().map(|s| s.to_string()).collect(),
            migration_root: String::new(),
            path_template: r"{root}\{category}\{name}".into(),
            hash_verify: false,
            theme: "system".into(),
            view_mode: "table".into(),
            list_sort: "opened:descend".into(),
            project_order: vec![],
            category_order: vec![],
            tag_order: vec![],
            stack_order: vec![],
            default_launcher: "vscode".into(),
            close_to_tray: true,
            global_shortcut: "Ctrl+Alt+Space".into(),
            show_hidden: false,
            new_project_root: String::new(),
            accent: "system".into(),
            glass: true,
        }
    }
}

pub fn get_settings(conn: &Connection) -> Result<Settings, String> {
    let v: Option<String> = conn
        .query_row("SELECT value FROM settings WHERE key = 'app'", [], |r| r.get(0))
        .optional()
        .map_err(|e| e.to_string())?;
    Ok(match v {
        Some(json) => serde_json::from_str(&json).unwrap_or_default(),
        None => Settings::default(),
    })
}

pub fn save_settings(conn: &Connection, s: &Settings) -> Result<(), String> {
    let json = serde_json::to_string(s).map_err(|e| e.to_string())?;
    conn.execute(
        "INSERT INTO settings (key, value) VALUES ('app', ?1) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        [json],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

pub fn list_scan_roots(conn: &Connection) -> Result<Vec<String>, String> {
    let mut st = conn.prepare("SELECT path FROM scan_roots ORDER BY id").map_err(|e| e.to_string())?;
    let v = st
        .query_map([], |r| r.get(0))
        .map_err(|e| e.to_string())?
        .collect::<rusqlite::Result<Vec<String>>>()
        .map_err(|e| e.to_string())?;
    Ok(v)
}

pub fn set_scan_roots(conn: &Connection, roots: &[String]) -> Result<(), String> {
    conn.execute("DELETE FROM scan_roots", []).map_err(|e| e.to_string())?;
    for r in roots {
        conn.execute("INSERT OR IGNORE INTO scan_roots (path) VALUES (?1)", [r]).map_err(|e| e.to_string())?;
    }
    Ok(())
}

// ---------------------------------------------------------------- 打开方式

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Launcher {
    pub id: String,
    pub name: String,
    /// 程序名或完整路径。`explorer` 是特殊值，用系统 Shell 打开文件夹。
    pub program: String,
    /// 参数模板，`{path}` 会被替换为项目路径（作为一个完整参数）。
    pub args: String,
    /// 是否是终端类程序（需要新建控制台窗口）。
    pub terminal: bool,
    #[serde(default)]
    pub builtin: bool,
    #[serde(default)]
    pub sort: i64,
}

fn builtin_launchers() -> Vec<Launcher> {
    let mk = |id: &str, name: &str, program: &str, args: &str, terminal: bool, sort: i64| Launcher {
        id: id.into(),
        name: name.into(),
        program: program.into(),
        args: args.into(),
        terminal,
        builtin: true,
        sort,
    };
    vec![
        mk("vscode", "VS Code", "code", "\"{path}\"", false, 10),
        mk("kiro", "Kiro", "kiro", "\"{path}\"", false, 20),
        mk("explorer", "资源管理器", "explorer", "", false, 30),
        mk("wt", "Windows Terminal", "wt.exe", "-d \"{path}\"", false, 40),
        mk("powershell", "PowerShell", "powershell.exe", "-NoExit", true, 50),
    ]
}

fn seed_launchers(conn: &Connection) -> Result<(), String> {
    for l in builtin_launchers() {
        conn.execute(
            "INSERT OR IGNORE INTO launchers (id, name, program, args, terminal, builtin, sort) VALUES (?1, ?2, ?3, ?4, ?5, 1, ?6)",
            params![l.id, l.name, l.program, l.args, l.terminal as i64, l.sort],
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(())
}

pub fn list_launchers(conn: &Connection) -> Result<Vec<Launcher>, String> {
    let mut st = conn.prepare("SELECT * FROM launchers ORDER BY sort, name").map_err(|e| e.to_string())?;
    let v = st
        .query_map([], |r| {
            Ok(Launcher {
                id: r.get("id")?,
                name: r.get("name")?,
                program: r.get("program")?,
                args: r.get("args")?,
                terminal: r.get::<_, i64>("terminal")? != 0,
                builtin: r.get::<_, i64>("builtin")? != 0,
                sort: r.get("sort")?,
            })
        })
        .map_err(|e| e.to_string())?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| e.to_string())?;
    Ok(v)
}

pub fn get_launcher(conn: &Connection, id: &str) -> Result<Launcher, String> {
    list_launchers(conn)?
        .into_iter()
        .find(|l| l.id == id)
        .ok_or_else(|| format!("打开方式不存在：{id}"))
}

/// 新增或修改打开方式。内置项只允许修改程序路径和参数。
pub fn save_launcher(conn: &Connection, l: &Launcher) -> Result<Launcher, String> {
    if l.name.trim().is_empty() || l.program.trim().is_empty() {
        return Err("名称和程序不能为空".into());
    }
    let mut l = l.clone();
    if l.id.is_empty() {
        l.id = format!("custom-{}", chrono::Local::now().timestamp_millis());
        l.builtin = false;
        let max: i64 = conn
            .query_row("SELECT COALESCE(MAX(sort), 0) FROM launchers", [], |r| r.get(0))
            .map_err(|e| e.to_string())?;
        l.sort = max + 10;
        conn.execute(
            "INSERT INTO launchers (id, name, program, args, terminal, builtin, sort) VALUES (?1, ?2, ?3, ?4, ?5, 0, ?6)",
            params![l.id, l.name.trim(), l.program.trim(), l.args, l.terminal as i64, l.sort],
        )
        .map_err(|e| e.to_string())?;
    } else {
        let n = conn
            .execute(
                "UPDATE launchers SET name = ?1, program = ?2, args = ?3, terminal = ?4 WHERE id = ?5",
                params![l.name.trim(), l.program.trim(), l.args, l.terminal as i64, l.id],
            )
            .map_err(|e| e.to_string())?;
        if n == 0 {
            return Err(format!("打开方式不存在：{}", l.id));
        }
    }
    get_launcher(conn, &l.id)
}

pub fn delete_launcher(conn: &Connection, id: &str) -> Result<(), String> {
    let l = get_launcher(conn, id)?;
    if l.builtin {
        return Err("内置打开方式不能删除".into());
    }
    conn.execute("DELETE FROM launchers WHERE id = ?1", [id]).map_err(|e| e.to_string())?;
    conn.execute("UPDATE projects SET default_launcher = NULL WHERE default_launcher = ?1", [id])
        .map_err(|e| e.to_string())?;
    Ok(())
}

// ---------------------------------------------------------------- 迁移记录

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct MigrationRow {
    pub id: i64,
    pub batch_id: String,
    pub kind: String,
    pub project_id: Option<i64>,
    pub project_name: String,
    pub src: String,
    pub dst: String,
    pub status: String,
    pub files: i64,
    pub bytes: i64,
    pub error: Option<String>,
    pub undo_of: Option<i64>,
    pub created_at: String,
    pub started_at: Option<String>,
    pub finished_at: Option<String>,
}

fn row_to_migration(r: &Row) -> rusqlite::Result<MigrationRow> {
    Ok(MigrationRow {
        id: r.get("id")?,
        batch_id: r.get("batch_id")?,
        kind: r.get("kind")?,
        project_id: r.get("project_id")?,
        project_name: r.get("project_name")?,
        src: r.get("src")?,
        dst: r.get("dst")?,
        status: r.get("status")?,
        files: r.get("files")?,
        bytes: r.get("bytes")?,
        error: r.get("error")?,
        undo_of: r.get("undo_of")?,
        created_at: r.get("created_at")?,
        started_at: r.get("started_at")?,
        finished_at: r.get("finished_at")?,
    })
}

pub fn insert_migration(
    conn: &Connection,
    batch_id: &str,
    kind: &str,
    project_id: i64,
    project_name: &str,
    src: &str,
    dst: &str,
    undo_of: Option<i64>,
) -> Result<i64, String> {
    conn.execute(
        "INSERT INTO migrations (batch_id, kind, project_id, project_name, src, dst, status, undo_of, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'planned', ?7, ?8)",
        params![batch_id, kind, project_id, project_name, src, dst, undo_of, now()],
    )
    .map_err(|e| e.to_string())?;
    Ok(conn.last_insert_rowid())
}

pub fn set_migration_status(conn: &Connection, id: i64, status: &str, error: Option<&str>) -> Result<(), String> {
    let finished = matches!(status, "done" | "failed" | "rolled_back" | "cancelled" | "undone");
    conn.execute(
        "UPDATE migrations SET status = ?1,
            error = COALESCE(?2, error),
            started_at = CASE WHEN started_at IS NULL AND ?1 = 'copying' THEN ?3 ELSE started_at END,
            finished_at = CASE WHEN ?4 THEN ?3 ELSE finished_at END
         WHERE id = ?5",
        params![status, error, now(), finished, id],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

pub fn set_migration_counts(conn: &Connection, id: i64, files: u64, bytes: u64) -> Result<(), String> {
    conn.execute(
        "UPDATE migrations SET files = ?1, bytes = ?2 WHERE id = ?3",
        params![files as i64, bytes as i64, id],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

pub fn get_migration(conn: &Connection, id: i64) -> Result<MigrationRow, String> {
    conn.query_row("SELECT * FROM migrations WHERE id = ?1", [id], row_to_migration)
        .map_err(|e| format!("迁移记录不存在（id={id}）：{e}"))
}

pub fn list_migrations(conn: &Connection) -> Result<Vec<MigrationRow>, String> {
    let mut st = conn.prepare("SELECT * FROM migrations ORDER BY id DESC LIMIT 1000").map_err(|e| e.to_string())?;
    let v = st
        .query_map([], row_to_migration)
        .map_err(|e| e.to_string())?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| e.to_string())?;
    Ok(v)
}

/// 未完成（程序中途退出导致中断）的迁移。
pub fn pending_migrations(conn: &Connection) -> Result<Vec<MigrationRow>, String> {
    Ok(list_migrations(conn)?
        .into_iter()
        .filter(|m| matches!(m.status.as_str(), "planned" | "copying" | "verifying" | "deleting_source"))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mem() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        init(&c).unwrap();
        c
    }

    #[test]
    fn init_is_idempotent() {
        let c = mem();
        init(&c).unwrap();
        assert_eq!(schema_version(&c), MIGRATIONS.len() as i64);
        let tables: Vec<String> = c
            .prepare("SELECT name FROM sqlite_master WHERE type='table' ORDER BY name")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        for t in ["env_backups", "launchers", "migrations", "project_tags", "projects", "scan_roots", "settings", "tags"] {
            assert!(tables.contains(&t.to_string()), "缺少表 {t}");
        }
        assert_eq!(list_launchers(&c).unwrap().len(), 5);
    }

    #[test]
    fn duplicate_path_case_insensitive() {
        let c = mem();
        let s = vec!["Node".to_string()];
        let id = insert_project(&c, &NewProject { name: "a", path: r"D:\Work\A", stacks: &s }).unwrap();
        let e = insert_project(&c, &NewProject { name: "a", path: r"d:\work\a", stacks: &s }).unwrap_err();
        assert_eq!(e, format!("DUPLICATE:{id}"));
    }

    #[test]
    fn batch_update_tags_and_status() {
        let c = mem();
        let a = insert_project(&c, &NewProject { name: "a", path: r"D:\a", stacks: &[] }).unwrap();
        let b = insert_project(&c, &NewProject { name: "b", path: r"D:\b", stacks: &[] }).unwrap();
        batch_update(
            &c,
            &[a, b],
            &BatchPatch {
                status: Some("archived".into()),
                category: Some(" 工作 / 客户A ".into()),
                add_tags: vec!["客户A".into(), "后台".into()],
                ..Default::default()
            },
        )
        .unwrap();
        let pa = get_project(&c, a).unwrap();
        assert_eq!(pa.status, "archived");
        assert_eq!(pa.category, "工作/客户A");
        assert_eq!(pa.tags, vec!["后台".to_string(), "客户A".to_string()]);
        batch_update(&c, &[a], &BatchPatch { remove_tags: vec!["后台".into()], ..Default::default() }).unwrap();
        assert_eq!(get_project(&c, a).unwrap().tags, vec!["客户A".to_string()]);
        assert_eq!(get_project(&c, b).unwrap().tags.len(), 2);
        assert!(batch_update(&c, &[a], &BatchPatch { status: Some("bad".into()), ..Default::default() }).is_err());
    }

    #[test]
    fn settings_roundtrip_with_defaults() {
        let c = mem();
        let mut s = get_settings(&c).unwrap();
        assert_eq!(s.global_shortcut, "Ctrl+Alt+Space");
        s.theme = "dark".into();
        save_settings(&c, &s).unwrap();
        assert_eq!(get_settings(&c).unwrap().theme, "dark");
        // 旧版本 JSON 缺字段时用默认值补齐
        c.execute("UPDATE settings SET value = '{\"theme\":\"light\"}' WHERE key='app'", []).unwrap();
        let s2 = get_settings(&c).unwrap();
        assert_eq!(s2.theme, "light");
        assert_eq!(s2.markers.len(), DEFAULT_MARKERS.len());
        assert!(s2.glass);
    }

    #[test]
    fn launcher_crud() {
        let c = mem();
        let l = save_launcher(
            &c,
            &Launcher {
                id: String::new(),
                name: "Cursor".into(),
                program: "cursor".into(),
                args: "\"{path}\"".into(),
                terminal: false,
                builtin: false,
                sort: 0,
            },
        )
        .unwrap();
        assert!(l.id.starts_with("custom-"));
        assert!(delete_launcher(&c, "vscode").is_err());
        delete_launcher(&c, &l.id).unwrap();
    }
}
