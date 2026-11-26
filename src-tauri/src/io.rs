//! 项目列表的 JSON 导出与导入。

use rusqlite::Connection;
use serde::{Deserialize, Serialize};

use crate::db::{self, Launcher, ProjectPatch, Settings};
use crate::util::now;

pub const SCHEMA_VERSION: u32 = 1;
const APP_ID: &str = "local-project-manager";

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ExportProject {
    pub name: String,
    pub path: String,
    #[serde(default)]
    pub category: String,
    #[serde(default = "default_status")]
    pub status: String,
    #[serde(default)]
    pub stacks: Vec<String>,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub favorite: bool,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub git_remote: Option<String>,
    #[serde(default)]
    pub default_launcher: Option<String>,
    #[serde(default)]
    pub added_at: Option<String>,
    #[serde(default)]
    pub last_opened_at: Option<String>,
}

fn default_status() -> String {
    "active".into()
}

#[derive(Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ExportFile {
    pub app: String,
    pub schema: u32,
    pub exported_at: String,
    pub projects: Vec<ExportProject>,
    #[serde(default)]
    pub launchers: Vec<Launcher>,
    #[serde(default)]
    pub settings: Option<Settings>,
    #[serde(default)]
    pub scan_roots: Vec<String>,
}

pub fn build_export(conn: &Connection) -> Result<ExportFile, String> {
    let projects = db::list_projects(conn)?
        .into_iter()
        .map(|p| ExportProject {
            name: p.name,
            path: p.path,
            category: p.category,
            status: p.status,
            stacks: p.stacks,
            notes: p.notes,
            favorite: p.favorite,
            tags: p.tags,
            git_remote: p.git_remote,
            default_launcher: p.default_launcher,
            added_at: Some(p.added_at),
            last_opened_at: p.last_opened_at,
        })
        .collect();
    Ok(ExportFile {
        app: APP_ID.into(),
        schema: SCHEMA_VERSION,
        exported_at: now(),
        projects,
        launchers: db::list_launchers(conn)?.into_iter().filter(|l| !l.builtin).collect(),
        settings: Some(db::get_settings(conn)?),
        scan_roots: db::list_scan_roots(conn)?,
    })
}

pub fn parse_export(json: &str) -> Result<ExportFile, String> {
    #[derive(Deserialize)]
    struct Head {
        app: Option<String>,
        schema: Option<u32>,
    }
    let head: Head = serde_json::from_str(json).map_err(|e| format!("不是有效的 JSON：{e}"))?;
    if head.app.as_deref() != Some(APP_ID) {
        return Err("这不是本程序导出的文件".into());
    }
    match head.schema {
        Some(SCHEMA_VERSION) => {}
        Some(v) => return Err(format!("文件格式版本 {v} 与当前程序支持的版本 {SCHEMA_VERSION} 不一致")),
        None => return Err("文件缺少版本号".into()),
    }
    serde_json::from_str(json).map_err(|e| format!("文件内容格式错误：{e}"))
}

#[derive(Serialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct FieldChange {
    pub field: String,
    pub old: String,
    pub new: String,
}

#[derive(Serialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct ImportConflict {
    pub path: String,
    pub name: String,
    pub changes: Vec<FieldChange>,
}

#[derive(Serialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct ImportPreview {
    pub exported_at: String,
    pub new_projects: Vec<ExportProject>,
    pub conflicts: Vec<ImportConflict>,
    pub unchanged: usize,
    pub custom_launchers: usize,
    pub has_settings: bool,
}

fn diff(cur: &db::Project, inc: &ExportProject) -> Vec<FieldChange> {
    let mut v = vec![];
    let mut push = |f: &str, a: String, b: String| {
        if a != b {
            v.push(FieldChange { field: f.into(), old: a, new: b });
        }
    };
    push("名称", cur.name.clone(), inc.name.clone());
    push("分类", cur.category.clone(), db::normalize_category(&inc.category));
    push("状态", cur.status.clone(), inc.status.clone());
    push("备注", cur.notes.clone(), inc.notes.clone());
    push("收藏", cur.favorite.to_string(), inc.favorite.to_string());
    let mut a = cur.tags.clone();
    let mut b = inc.tags.clone();
    a.sort();
    b.sort();
    push("标签", a.join(", "), b.join(", "));
    v
}

pub fn preview(conn: &Connection, f: &ExportFile) -> Result<ImportPreview, String> {
    let existing = db::list_projects(conn)?;
    let mut p = ImportPreview {
        exported_at: f.exported_at.clone(),
        new_projects: vec![],
        conflicts: vec![],
        unchanged: 0,
        custom_launchers: f.launchers.len(),
        has_settings: f.settings.is_some(),
    };
    for inc in &f.projects {
        match existing.iter().find(|e| e.path.eq_ignore_ascii_case(&inc.path)) {
            None => p.new_projects.push(inc.clone()),
            Some(cur) => {
                let changes = diff(cur, inc);
                if changes.is_empty() {
                    p.unchanged += 1;
                } else {
                    p.conflicts.push(ImportConflict { path: cur.path.clone(), name: cur.name.clone(), changes });
                }
            }
        }
    }
    Ok(p)
}

#[derive(Deserialize, Debug, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub struct ImportOptions {
    /// 已存在的项目是否用文件中的内容覆盖。
    pub overwrite_existing: bool,
    pub import_settings: bool,
    pub import_launchers: bool,
}

#[derive(Serialize, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct ImportResult {
    pub added: usize,
    pub updated: usize,
    pub skipped: usize,
}

pub fn apply(conn: &Connection, f: &ExportFile, opts: &ImportOptions) -> Result<ImportResult, String> {
    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    let mut r = ImportResult::default();
    if opts.import_launchers {
        for l in &f.launchers {
            let exists = db::list_launchers(&tx)?.iter().any(|x| x.id == l.id);
            if exists {
                db::save_launcher(&tx, l)?;
            } else {
                tx.execute(
                    "INSERT INTO launchers (id, name, program, args, terminal, builtin, sort) VALUES (?1, ?2, ?3, ?4, ?5, 0, ?6)",
                    rusqlite::params![l.id, l.name, l.program, l.args, l.terminal as i64, l.sort],
                )
                .map_err(|e| e.to_string())?;
            }
        }
    }
    let launcher_ids: Vec<String> = db::list_launchers(&tx)?.into_iter().map(|l| l.id).collect();
    for inc in &f.projects {
        let id = match db::find_project_by_path(&tx, &inc.path)? {
            Some(id) => {
                if !opts.overwrite_existing {
                    r.skipped += 1;
                    continue;
                }
                r.updated += 1;
                id
            }
            None => {
                tx.execute(
                    "INSERT INTO projects (name, path, stack, added_at, last_opened_at, git_remote) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    rusqlite::params![
                        inc.name,
                        inc.path,
                        inc.stacks.join(","),
                        inc.added_at.clone().unwrap_or_else(now),
                        inc.last_opened_at,
                        inc.git_remote
                    ],
                )
                .map_err(|e| e.to_string())?;
                r.added += 1;
                tx.last_insert_rowid()
            }
        };
        let status = if db::STATUSES.contains(&inc.status.as_str()) { inc.status.clone() } else { "active".into() };
        let launcher = inc.default_launcher.clone().filter(|l| launcher_ids.contains(l)).unwrap_or_default();
        db::update_project_in_tx(
            &tx,
            id,
            &ProjectPatch {
                name: Some(inc.name.clone()),
                category: Some(inc.category.clone()),
                status: Some(status),
                notes: Some(inc.notes.clone()),
                favorite: Some(inc.favorite),
                tags: Some(inc.tags.clone()),
                default_launcher: Some(launcher),
            },
        )?;
    }
    if opts.import_settings {
        if let Some(s) = &f.settings {
            db::save_settings(&tx, s)?;
        }
        db::set_scan_roots(&tx, &f.scan_roots)?;
    }
    db::cleanup_tags_pub(&tx)?;
    tx.commit().map_err(|e| e.to_string())?;
    Ok(r)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{insert_project, update_project, NewProject};

    fn mem() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        db::init(&c).unwrap();
        c
    }

    fn seeded() -> Connection {
        let c = mem();
        let id = insert_project(&c, &NewProject { name: "商城后台", path: r"D:\w\shop", stacks: &["Node".into()] }).unwrap();
        update_project(
            &c,
            id,
            &ProjectPatch {
                category: Some("工作/客户A".into()),
                tags: Some(vec!["后台".into(), "客户A".into()]),
                notes: Some("备注".into()),
                favorite: Some(true),
                ..Default::default()
            },
        )
        .unwrap();
        insert_project(&c, &NewProject { name: "tool", path: r"D:\w\tool", stacks: &[] }).unwrap();
        c
    }

    #[test]
    fn roundtrip_into_empty_db() {
        let a = seeded();
        let json = serde_json::to_string(&build_export(&a).unwrap()).unwrap();
        let f = parse_export(&json).unwrap();
        let b = mem();
        let pv = preview(&b, &f).unwrap();
        assert_eq!(pv.new_projects.len(), 2);
        let r = apply(&b, &f, &ImportOptions { overwrite_existing: false, import_settings: true, import_launchers: true }).unwrap();
        assert_eq!(r.added, 2);
        let strip = |c: &Connection| {
            db::list_projects(c)
                .unwrap()
                .into_iter()
                .map(|p| (p.name, p.path, p.category, p.status, p.stacks, p.notes, p.favorite, p.tags, p.added_at))
                .collect::<Vec<_>>()
        };
        assert_eq!(strip(&a), strip(&b));
    }

    #[test]
    fn merge_and_conflicts() {
        let a = seeded();
        let f = parse_export(&serde_json::to_string(&build_export(&a).unwrap()).unwrap()).unwrap();
        let b = mem();
        let id = insert_project(&b, &NewProject { name: "旧名字", path: r"d:\W\SHOP", stacks: &[] }).unwrap();
        let pv = preview(&b, &f).unwrap();
        assert_eq!(pv.new_projects.len(), 1);
        assert_eq!(pv.conflicts.len(), 1);
        assert!(pv.conflicts[0].changes.iter().any(|c| c.field == "名称"));

        let r = apply(&b, &f, &ImportOptions::default()).unwrap();
        assert_eq!((r.added, r.skipped), (1, 1));
        assert_eq!(db::get_project(&b, id).unwrap().name, "旧名字");

        let r = apply(&b, &f, &ImportOptions { overwrite_existing: true, ..Default::default() }).unwrap();
        assert_eq!(r.updated, 2);
        assert_eq!(db::get_project(&b, id).unwrap().name, "商城后台");
    }

    #[test]
    fn version_mismatch() {
        let e = parse_export(r#"{"app":"local-project-manager","schema":99,"projects":[]}"#).unwrap_err();
        assert!(e.contains("版本"));
        assert!(parse_export(r#"{"app":"other","schema":1}"#).is_err());
        assert!(parse_export("not json").is_err());
    }
}
