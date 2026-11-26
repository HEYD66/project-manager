//! 改用户级环境变量：先把原值存进数据库，再写注册表，写完读回来核对，对不上就改回原样。
//! 任意一次备份都能恢复；恢复前也会先备份当前状态，所以恢复本身也能撤销。

use std::collections::BTreeMap;

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

use super::fixes::Plan;
use super::pathenv::{self, PY_VARS};
use super::win::{self, Hive};
use super::EnvBackup;

/// 用户级环境变量的读写。正式运行用注册表，测试用内存。
pub trait EnvStore {
    /// 原值（不展开 %变量%）和它是不是 REG_EXPAND_SZ
    fn get(&self, name: &str) -> Option<(String, bool)>;
    fn set(&mut self, name: &str, value: &str, expand: bool) -> Result<(), String>;
    fn delete(&mut self, name: &str) -> Result<(), String>;
    /// 通知其他程序环境变量变了
    fn broadcast(&self);
}

/// HKCU\Environment
pub struct Registry;

impl EnvStore for Registry {
    fn get(&self, name: &str) -> Option<(String, bool)> {
        win::get_str(Hive::User, "Environment", name)
    }
    fn set(&mut self, name: &str, value: &str, expand: bool) -> Result<(), String> {
        win::set_user_env(name, value, expand)
    }
    fn delete(&mut self, name: &str) -> Result<(), String> {
        win::delete_user_env(name)
    }
    fn broadcast(&self) {
        win::broadcast_env_change()
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Var {
    pub value: String,
    pub expand: bool,
}

/// 备份的内容：变量名 → 原值（None 表示当时没有这个变量）
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct Snapshot {
    pub vars: BTreeMap<String, Option<Var>>,
}

fn tracked() -> impl Iterator<Item = &'static str> {
    std::iter::once("Path").chain(PY_VARS)
}

pub fn snapshot(s: &dyn EnvStore) -> Snapshot {
    Snapshot { vars: tracked().map(|n| (n.to_string(), s.get(n).map(|(value, expand)| Var { value, expand }))).collect() }
}

fn write(s: &mut dyn EnvStore, snap: &Snapshot) -> Result<(), String> {
    for (name, v) in &snap.vars {
        match v {
            Some(v) => s.set(name, &v.value, v.expand)?,
            None => s.delete(name)?,
        }
    }
    Ok(())
}

/// 写入 `want`，核对，对不上就写回 `before`
fn write_checked(s: &mut dyn EnvStore, want: &Snapshot, before: &Snapshot) -> Result<(), String> {
    let r = write(s, want);
    let r = r.and_then(|_| if snapshot(s) == *want { Ok(()) } else { Err("写入后读回来的值对不上".into()) });
    if let Err(e) = r {
        let back = write(s, before);
        s.broadcast();
        return Err(match back {
            Ok(()) => format!("{e}，已改回原样"),
            Err(e2) => format!("{e}；改回原样也失败了（{e2}），请到“备份”里手动恢复"),
        });
    }
    s.broadcast();
    Ok(())
}

fn save(conn: &Connection, reason: &str, snap: &Snapshot) -> Result<i64, String> {
    let data = serde_json::to_string(snap).map_err(|e| e.to_string())?;
    conn.execute("INSERT INTO env_backups (at, reason, data) VALUES (?1, ?2, ?3)", params![crate::util::now(), reason, data])
        .map_err(|e| format!("保存备份失败：{e}"))?;
    Ok(conn.last_insert_rowid())
}

/// 所有备份，最新的在前
pub fn list(conn: &Connection) -> Result<Vec<EnvBackup>, String> {
    let mut st = conn.prepare("SELECT id, at, reason FROM env_backups ORDER BY id DESC").map_err(|e| e.to_string())?;
    let rows = st.query_map([], |r| Ok(EnvBackup { id: r.get(0)?, at: r.get(1)?, reason: r.get(2)? })).map_err(|e| e.to_string())?;
    rows.collect::<rusqlite::Result<_>>().map_err(|e| e.to_string())
}

/// 按修复方案改：先备份，再写、核对。返回备份 id。
pub fn apply(conn: &Connection, s: &mut dyn EnvStore, plan: &Plan) -> Result<i64, String> {
    let before = snapshot(s);
    let id = save(conn, &plan.title, &before)?;
    let mut want = before.clone();
    let cur = before.vars.get("Path").cloned().flatten();
    let cur_entries: Vec<String> = cur.as_ref().map(|v| pathenv::entries(&v.value, |x| x.to_string()).into_iter().map(|e| e.raw).collect()).unwrap_or_default();
    // PATH 没变就不动，原文（包括多余的分号）原样保留
    if cur_entries != plan.user_path {
        let expand = cur.as_ref().is_some_and(|v| v.expand) || plan.user_path.iter().any(|e| e.contains('%'));
        let value = (!plan.user_path.is_empty()).then(|| Var { value: plan.user_path.join(";"), expand });
        want.vars.insert("Path".into(), value);
    }
    for (name, v) in &plan.vars {
        want.vars.insert(name.clone(), v.as_ref().map(|value| Var { value: value.clone(), expand: false }));
    }
    write_checked(s, &want, &before)?;
    Ok(id)
}

fn short_time(at: &str) -> String {
    at.get(..16).unwrap_or(at).replace('T', " ")
}

/// 恢复到某次备份时的样子。恢复前先备份当前状态。
pub fn restore(conn: &Connection, s: &mut dyn EnvStore, id: i64) -> Result<(), String> {
    let row: Option<(String, String)> = conn
        .query_row("SELECT at, data FROM env_backups WHERE id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()
        .map_err(|e| e.to_string())?;
    let (at, data) = row.ok_or("找不到这个备份")?;
    let snap: Snapshot = serde_json::from_str(&data).map_err(|e| format!("备份内容读不出来：{e}"))?;
    let cur = snapshot(s);
    save(conn, &format!("恢复到 {} 的备份之前", short_time(&at)), &cur)?;
    write_checked(s, &snap, &cur)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::collections::HashMap;

    /// 内存里的环境变量。`ignore` 里的变量写了也不生效，用来模拟写入失败。
    #[derive(Default)]
    struct Memory {
        vars: HashMap<String, (String, bool)>,
        ignore: Vec<&'static str>,
        broadcasts: Cell<usize>,
    }

    impl EnvStore for Memory {
        fn get(&self, name: &str) -> Option<(String, bool)> {
            self.vars.get(name).cloned()
        }
        fn set(&mut self, name: &str, value: &str, expand: bool) -> Result<(), String> {
            if !self.ignore.contains(&name) {
                self.vars.insert(name.into(), (value.into(), expand));
            }
            Ok(())
        }
        fn delete(&mut self, name: &str) -> Result<(), String> {
            self.vars.remove(name);
            Ok(())
        }
        fn broadcast(&self) {
            self.broadcasts.set(self.broadcasts.get() + 1);
        }
    }

    fn db() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        crate::db::init(&c).unwrap();
        c
    }

    fn store(vars: &[(&str, &str, bool)]) -> Memory {
        Memory { vars: vars.iter().map(|(n, v, e)| (n.to_string(), (v.to_string(), *e))).collect(), ..Default::default() }
    }

    fn plan(path: &[&str], vars: &[(&str, Option<&str>)]) -> Plan {
        Plan {
            id: "default:python-3.14".into(),
            title: "让 python 用 3.14".into(),
            user_path: path.iter().map(|s| s.to_string()).collect(),
            vars: vars.iter().map(|(n, v)| (n.to_string(), v.map(String::from))).collect(),
            notes: vec![],
        }
    }

    const ORIGINAL: &[(&str, &str, bool)] = &[
        ("Path", r"%USERPROFILE%\bin;C:\A;;C:\B;", true),
        ("PYTHON_MANAGER_DEFAULT", "3.11", false),
        ("OTHER", "x", false),
    ];

    #[test]
    fn apply_backs_up_and_restore_is_exact() {
        let c = db();
        let mut s = store(ORIGINAL);
        let p = plan(&[r"C:\B", r"%USERPROFILE%\bin", r"C:\A"], &[("PYTHON_MANAGER_DEFAULT", None), ("PY_PYTHON", Some("3.14"))]);
        let id = apply(&c, &mut s, &p).unwrap();
        assert_eq!(s.get("Path"), Some((r"C:\B;%USERPROFILE%\bin;C:\A".into(), true)));
        assert_eq!(s.get("PYTHON_MANAGER_DEFAULT"), None);
        assert_eq!(s.get("PY_PYTHON"), Some(("3.14".into(), false)));
        assert!(s.broadcasts.get() >= 1);
        let after_apply = s.vars.clone();

        let l = list(&c).unwrap();
        assert_eq!(l.len(), 1);
        assert_eq!((l[0].id, l[0].reason.as_str()), (id, "让 python 用 3.14"));

        restore(&c, &mut s, id).unwrap();
        assert_eq!(s.vars, store(ORIGINAL).vars, "恢复后要和改之前逐字一样，包括多余的分号和 REG_EXPAND_SZ");

        // 恢复前自动备份了当时的状态，用它能撤销这次恢复
        let l = list(&c).unwrap();
        assert_eq!(l.len(), 2);
        assert!(l[0].reason.starts_with("恢复到 ") && l[0].reason.ends_with(" 的备份之前"), "{}", l[0].reason);
        restore(&c, &mut s, l[0].id).unwrap();
        assert_eq!(s.vars, after_apply);
        assert_eq!(list(&c).unwrap().len(), 3);
    }

    #[test]
    fn unchanged_path_keeps_its_raw_text() {
        let c = db();
        let mut s = store(ORIGINAL);
        apply(&c, &mut s, &plan(&[r"%USERPROFILE%\bin", r"C:\A", r"C:\B"], &[("PY_PYTHON", Some("3.11"))])).unwrap();
        assert_eq!(s.get("Path"), Some((r"%USERPROFILE%\bin;C:\A;;C:\B;".into(), true)));
        assert_eq!(s.get("PY_PYTHON"), Some(("3.11".into(), false)));
    }

    #[test]
    fn new_path_is_expandable_only_when_needed() {
        let c = db();
        let mut s = store(&[("Path", r"C:\A", false)]);
        apply(&c, &mut s, &plan(&[r"C:\B", r"C:\A"], &[])).unwrap();
        assert_eq!(s.get("Path"), Some((r"C:\B;C:\A".into(), false)));
        apply(&c, &mut s, &plan(&[r"%LOCALAPPDATA%\x", r"C:\A"], &[])).unwrap();
        assert_eq!(s.get("Path"), Some((r"%LOCALAPPDATA%\x;C:\A".into(), true)));
    }

    #[test]
    fn failed_write_rolls_back() {
        let c = db();
        let mut s = store(ORIGINAL);
        s.ignore = vec!["Path"];
        let e = apply(&c, &mut s, &plan(&[r"C:\B"], &[("PY_PYTHON", Some("3.14"))])).unwrap_err();
        assert!(e.contains("已改回原样"), "{e}");
        assert_eq!(s.vars, store(ORIGINAL).vars);
        // 备份照样留着
        assert_eq!(list(&c).unwrap().len(), 1);
    }

    #[test]
    fn missing_backup_is_an_error() {
        let c = db();
        let mut s = store(ORIGINAL);
        assert_eq!(restore(&c, &mut s, 42).unwrap_err(), "找不到这个备份");
        assert_eq!(s.vars, store(ORIGINAL).vars);
        assert!(list(&c).unwrap().is_empty());
    }
}
