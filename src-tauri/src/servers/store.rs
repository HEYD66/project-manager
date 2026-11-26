//! 服务器清单、TOFU 主机指纹与快捷运维命令的 SQLite 存储读写，以及脱敏 JSON 导出。

use std::path::Path;

use rusqlite::{params, Connection, OptionalExtension, Row};
use serde::Serialize;

use crate::util::now;

use super::vault::{decrypt_secret, encrypt_secret, VaultRuntime};
use super::{
    SecretPayload, ServerAuthKind, ServerItem, ServerSaveReq, ServerSnippet, ServerSnippetSaveReq,
    ServerTunnel, ServerTunnelSaveReq,
};

fn split_tags(raw: &str) -> Vec<String> {
    raw.split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
        .collect()
}

fn join_tags(tags: &[String]) -> String {
    let mut out = Vec::new();
    for t in tags {
        let s = t.trim();
        if !s.is_empty() && !out.iter().any(|x: &String| x.eq_ignore_ascii_case(s)) {
            out.push(s.to_string());
        }
    }
    out.join(",")
}

fn row_to_server(r: &Row) -> rusqlite::Result<ServerItem> {
    let auth_str: String = r.get("auth_kind")?;
    let tags_raw: String = r.get("tags")?;
    let cipher: Option<Vec<u8>> = r.get("secret_cipher")?;
    Ok(ServerItem {
        id: r.get("id")?,
        name: r.get("name")?,
        group_name: r.get("group_name")?,
        host: r.get("host")?,
        port: r.get::<_, i64>("port")? as u16,
        username: r.get("username")?,
        auth_kind: ServerAuthKind::from_str(&auth_str),
        key_path: r.get("key_path")?,
        has_secret: cipher.is_some(),
        tags: split_tags(&tags_raw),
        notes: r.get("notes")?,
        created_at: r.get("created_at")?,
        last_connected_at: r.get("last_connected_at")?,
    })
}

pub fn list_servers(conn: &Connection) -> Result<Vec<ServerItem>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT id, name, group_name, host, port, username, auth_kind, secret_cipher, key_path, tags, notes, created_at, last_connected_at
             FROM servers ORDER BY group_name COLLATE NOCASE ASC, id DESC",
        )
        .map_err(|e| format!("查询服务器列表失败：{e}"))?;
    let rows = stmt.query_map([], row_to_server).map_err(|e| e.to_string())?;
    rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())
}

pub fn get_server(conn: &Connection, id: i64) -> Result<ServerItem, String> {
    conn.query_row(
        "SELECT id, name, group_name, host, port, username, auth_kind, secret_cipher, key_path, tags, notes, created_at, last_connected_at
         FROM servers WHERE id = ?1",
        params![id],
        row_to_server,
    )
    .optional()
    .map_err(|e| e.to_string())?
    .ok_or_else(|| format!("服务器 #{id} 不存在"))
}

pub fn get_server_with_secret(
    conn: &Connection,
    rt: &VaultRuntime,
    id: i64,
) -> Result<(ServerItem, SecretPayload), String> {
    let key = rt.key()?;
    let item = get_server(conn, id)?;
    let row: Option<(Option<Vec<u8>>, Option<Vec<u8>>)> = conn
        .query_row(
            "SELECT secret_nonce, secret_cipher FROM servers WHERE id = ?1",
            params![id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    let Some((nonce, cipher)) = row else {
        return Err(format!("服务器 #{id} 不存在"));
    };
    let secret = match (nonce, cipher) {
        (Some(n), Some(c)) => decrypt_secret(key, &n, &c)?,
        _ => SecretPayload::default(),
    };
    Ok((item, secret))
}

pub fn save_server(conn: &Connection, rt: &VaultRuntime, req: &ServerSaveReq) -> Result<ServerItem, String> {
    let key = rt.key()?;
    let name = req.name.trim();
    let host = req.host.trim();
    let username = req.username.trim();
    if name.is_empty() || host.is_empty() || username.is_empty() {
        return Err("请填写服务器名称、主机地址和用户名".into());
    }
    if req.port == 0 {
        return Err("端口号必须为 1–65535".into());
    }
    let key_path = if req.auth_kind == ServerAuthKind::KeyPath {
        req.key_path.as_deref().unwrap_or("").trim().to_string()
    } else {
        String::new()
    };

    // 按当前认证方式过滤字段，避免切换认证方式时残留旧凭据；编辑且 keep_secret 时合并保留未重填的原密文字段。
    let mut incoming = SecretPayload {
        password: if req.auth_kind == ServerAuthKind::Password {
            req.password.clone().filter(|s| !s.is_empty())
        } else {
            None
        },
        key_content: if req.auth_kind == ServerAuthKind::KeyEmbedded {
            req.key_content.clone().filter(|s| !s.is_empty())
        } else {
            None
        },
        passphrase: if req.auth_kind != ServerAuthKind::Password {
            req.passphrase.clone().filter(|s| !s.is_empty())
        } else {
            None
        },
    };

    let final_payload = if let Some(id) = req.id {
        if req.keep_secret {
            let (old_item, mut old_secret) = get_server_with_secret(conn, rt, id)?;
            match req.auth_kind {
                ServerAuthKind::Password => SecretPayload {
                    password: incoming.password.take().or_else(|| {
                        if old_item.auth_kind == ServerAuthKind::Password {
                            old_secret.password.take()
                        } else {
                            None
                        }
                    }),
                    key_content: None,
                    passphrase: None,
                },
                ServerAuthKind::KeyEmbedded => SecretPayload {
                    password: None,
                    key_content: incoming.key_content.take().or_else(|| {
                        if old_item.auth_kind == ServerAuthKind::KeyEmbedded {
                            old_secret.key_content.take()
                        } else {
                            None
                        }
                    }),
                    passphrase: incoming.passphrase.take().or_else(|| {
                        if old_item.auth_kind == ServerAuthKind::KeyEmbedded {
                            old_secret.passphrase.take()
                        } else {
                            None
                        }
                    }),
                },
                ServerAuthKind::KeyPath => SecretPayload {
                    password: None,
                    key_content: None,
                    passphrase: incoming.passphrase.take().or_else(|| {
                        if old_item.auth_kind == ServerAuthKind::KeyPath {
                            old_secret.passphrase.take()
                        } else {
                            None
                        }
                    }),
                },
            }
        } else {
            incoming
        }
    } else {
        incoming
    };

    let (nonce_opt, cipher_opt) = if !final_payload.is_empty() {
        let (n, c) = encrypt_secret(key, &final_payload)?;
        (Some(n), Some(c))
    } else {
        (None, None)
    };

    let tags_str = join_tags(&req.tags);
    let group_name = req.group_name.trim();

    if let Some(id) = req.id {
        let changed = conn
            .execute(
                "UPDATE servers SET name=?1, group_name=?2, host=?3, port=?4, username=?5, auth_kind=?6, secret_nonce=?7, secret_cipher=?8, key_path=?9, tags=?10, notes=?11 WHERE id=?12",
                params![name, group_name, host, req.port as i64, username, req.auth_kind.as_str(), nonce_opt, cipher_opt, key_path, tags_str, req.notes, id],
            )
            .map_err(|e| format!("更新服务器失败：{e}"))?;
        if changed == 0 {
            return Err(format!("服务器 #{id} 不存在"));
        }
        get_server(conn, id)
    } else {
        conn.execute(
            "INSERT INTO servers (name, group_name, host, port, username, auth_kind, secret_nonce, secret_cipher, key_path, tags, notes, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
            params![name, group_name, host, req.port as i64, username, req.auth_kind.as_str(), nonce_opt, cipher_opt, key_path, tags_str, req.notes, now()],
        )
        .map_err(|e| format!("保存服务器失败：{e}"))?;
        get_server(conn, conn.last_insert_rowid())
    }
}

pub fn delete_server(conn: &Connection, id: i64) -> Result<(), String> {
    conn.execute("DELETE FROM servers WHERE id = ?1", params![id])
        .map_err(|e| format!("删除服务器失败：{e}"))?;
    Ok(())
}

pub fn touch_last_connected(conn: &Connection, id: i64) -> Result<(), String> {
    conn.execute("UPDATE servers SET last_connected_at = ?1 WHERE id = ?2", params![now(), id])
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// 脱敏导出服务器清单 JSON：明确只导出公开配置字段，不含任何密码、私钥内容或口令。
pub fn export_servers_json(conn: &Connection, dst: &Path) -> Result<usize, String> {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct ExportEntry {
        name: String,
        group_name: String,
        host: String,
        port: u16,
        username: String,
        auth_kind: ServerAuthKind,
        key_path: String,
        tags: Vec<String>,
        notes: String,
    }
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct ExportBundle {
        exported_at: String,
        sanitized: bool,
        servers: Vec<ExportEntry>,
    }

    let list = list_servers(conn)?;
    let count = list.len();
    let bundle = ExportBundle {
        exported_at: now(),
        sanitized: true,
        servers: list
            .into_iter()
            .map(|s| ExportEntry {
                name: s.name,
                group_name: s.group_name,
                host: s.host,
                port: s.port,
                username: s.username,
                auth_kind: s.auth_kind,
                key_path: s.key_path,
                tags: s.tags,
                notes: s.notes,
            })
            .collect(),
    };
    let text = serde_json::to_string_pretty(&bundle).map_err(|e| format!("序列化导出数据失败：{e}"))?;
    std::fs::write(dst, text).map_err(|e| format!("写入导出文件失败：{e}"))?;
    Ok(count)
}

// ---------------------------------------------------------------- TOFU 主机指纹

pub fn get_host_key(conn: &Connection, host_port: &str) -> Result<Option<(String, String)>, String> {
    conn.query_row(
        "SELECT key_type, fingerprint FROM server_host_keys WHERE host_port = ?1",
        params![host_port],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )
    .optional()
    .map_err(|e| format!("读取主机指纹失败：{e}"))
}

pub fn trust_host_key(conn: &Connection, host_port: &str, key_type: &str, fingerprint: &str) -> Result<(), String> {
    conn.execute(
        "INSERT INTO server_host_keys (host_port, key_type, fingerprint, trusted_at)
         VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT(host_port) DO UPDATE SET key_type=excluded.key_type, fingerprint=excluded.fingerprint, trusted_at=excluded.trusted_at",
        params![host_port, key_type, fingerprint, now()],
    )
    .map_err(|e| format!("保存主机指纹失败：{e}"))?;
    Ok(())
}

// ---------------------------------------------------------------- 快捷运维命令

const DEFAULT_SNIPPETS: &[(&str, &str, &str, &str, bool)] = &[
    ("系统诊断", "查看系统与内核信息", "uname -a && cat /etc/os-release | head -n 4", "快速确认系统发行版与内核版本", true),
    ("系统诊断", "查看磁盘空间占用", "df -hT", "列出各分区挂载点与使用率", true),
    ("系统诊断", "查看内存与交换分区", "free -h", "检查可用内存与缓存占用", true),
    ("网络与服务", "查看监听端口", "ss -tulpn", "排查端口冲突与服务监听状态", true),
    ("网络与服务", "查看 Nginx 错误日志", "tail -n 50 /var/log/nginx/error.log", "快速定位网关 502/504 报错", true),
    ("容器与部署", "查看运行中容器（仅填入）", "docker ps --format 'table {{.Names}}\\t{{.Status}}\\t{{.Ports}}'", "填入命令行后可按需追加过滤条件再执行", false),
];

pub fn seed_default_snippets_if_empty(conn: &Connection) -> Result<(), String> {
    let cnt: i64 = conn
        .query_row("SELECT COUNT(*) FROM server_snippets", [], |r| r.get(0))
        .map_err(|e| e.to_string())?;
    if cnt > 0 {
        return Ok(());
    }
    for (i, (grp, name, cmd, desc, auto_enter)) in DEFAULT_SNIPPETS.iter().enumerate() {
        conn.execute(
            "INSERT INTO server_snippets (group_name, name, command, description, auto_enter, sort)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![grp, name, cmd, desc, if *auto_enter { 1 } else { 0 }, (i + 1) as i64],
        )
        .map_err(|e| format!("预置快捷命令失败：{e}"))?;
    }
    Ok(())
}

pub fn list_snippets(conn: &Connection) -> Result<Vec<ServerSnippet>, String> {
    seed_default_snippets_if_empty(conn)?;
    let mut stmt = conn
        .prepare("SELECT id, group_name, name, command, description, auto_enter, sort FROM server_snippets ORDER BY sort ASC, id ASC")
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |r| {
            Ok(ServerSnippet {
                id: r.get("id")?,
                group_name: r.get("group_name")?,
                name: r.get("name")?,
                command: r.get("command")?,
                description: r.get("description")?,
                auto_enter: r.get::<_, i64>("auto_enter")? != 0,
                sort: r.get("sort")?,
            })
        })
        .map_err(|e| e.to_string())?;
    rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())
}

pub fn save_snippet(conn: &Connection, req: &ServerSnippetSaveReq) -> Result<ServerSnippet, String> {
    let name = req.name.trim();
    let command = req.command.trim();
    if name.is_empty() || command.is_empty() {
        return Err("请填写命令名称和命令内容".into());
    }
    let group_name = {
        let g = req.group_name.trim();
        if g.is_empty() { "常用" } else { g }
    };
    let auto_i = if req.auto_enter { 1 } else { 0 };
    if let Some(id) = req.id {
        conn.execute(
            "UPDATE server_snippets SET group_name=?1, name=?2, command=?3, description=?4, auto_enter=?5 WHERE id=?6",
            params![group_name, name, command, req.description.trim(), auto_i, id],
        )
        .map_err(|e| format!("更新快捷命令失败：{e}"))?;
        conn.query_row(
            "SELECT id, group_name, name, command, description, auto_enter, sort FROM server_snippets WHERE id=?1",
            params![id],
            |r| {
                Ok(ServerSnippet {
                    id: r.get(0)?,
                    group_name: r.get(1)?,
                    name: r.get(2)?,
                    command: r.get(3)?,
                    description: r.get(4)?,
                    auto_enter: r.get::<_, i64>(5)? != 0,
                    sort: r.get(6)?,
                })
            },
        )
        .map_err(|e| e.to_string())
    } else {
        let next_sort: i64 = conn
            .query_row("SELECT COALESCE(MAX(sort), 0) + 1 FROM server_snippets", [], |r| r.get(0))
            .unwrap_or(1);
        conn.execute(
            "INSERT INTO server_snippets (group_name, name, command, description, auto_enter, sort)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![group_name, name, command, req.description.trim(), auto_i, next_sort],
        )
        .map_err(|e| format!("新增快捷命令失败：{e}"))?;
        let id = conn.last_insert_rowid();
        Ok(ServerSnippet {
            id,
            group_name: group_name.to_string(),
            name: name.to_string(),
            command: command.to_string(),
            description: req.description.trim().to_string(),
            auto_enter: req.auto_enter,
            sort: next_sort,
        })
    }
}

pub fn delete_snippet(conn: &Connection, id: i64) -> Result<(), String> {
    conn.execute("DELETE FROM server_snippets WHERE id = ?1", params![id])
        .map_err(|e| format!("删除快捷命令失败：{e}"))?;
    Ok(())
}

// ---------------------------------------------------------------- 一键端口隧道

fn row_to_tunnel(r: &Row) -> rusqlite::Result<ServerTunnel> {
    Ok(ServerTunnel {
        id: r.get("id")?,
        server_id: r.get("server_id")?,
        name: r.get("name")?,
        local_port: r.get::<_, i64>("local_port")? as u16,
        remote_host: r.get("remote_host")?,
        remote_port: r.get::<_, i64>("remote_port")? as u16,
        open_in_browser: r.get::<_, i64>("open_in_browser")? != 0,
        created_at: r.get("created_at")?,
        active: false,
        bound_port: None,
        active_conns: 0,
        last_error: None,
    })
}

pub fn list_tunnels(conn: &Connection, server_id: i64) -> Result<Vec<ServerTunnel>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT id, server_id, name, local_port, remote_host, remote_port, open_in_browser, created_at
             FROM server_tunnels WHERE server_id = ?1 ORDER BY id ASC",
        )
        .map_err(|e| format!("查询隧道列表失败：{e}"))?;
    let rows = stmt
        .query_map(params![server_id], row_to_tunnel)
        .map_err(|e| e.to_string())?;
    rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())
}

pub fn get_tunnel(conn: &Connection, id: i64) -> Result<ServerTunnel, String> {
    conn.query_row(
        "SELECT id, server_id, name, local_port, remote_host, remote_port, open_in_browser, created_at
         FROM server_tunnels WHERE id = ?1",
        params![id],
        row_to_tunnel,
    )
    .optional()
    .map_err(|e| e.to_string())?
    .ok_or_else(|| format!("隧道配置 #{id} 不存在"))
}

pub fn save_tunnel(conn: &Connection, req: &ServerTunnelSaveReq) -> Result<ServerTunnel, String> {
    let name = req.name.trim();
    if name.is_empty() {
        return Err("请填写隧道名称".into());
    }
    let remote_host = super::tunnel::validate_tunnel_target(&req.remote_host, req.remote_port)?;
    let open_i = if req.open_in_browser { 1 } else { 0 };
    if let Some(id) = req.id {
        let changed = conn
            .execute(
                "UPDATE server_tunnels SET name=?1, local_port=?2, remote_host=?3, remote_port=?4, open_in_browser=?5 WHERE id=?6",
                params![name, req.local_port as i64, remote_host, req.remote_port as i64, open_i, id],
            )
            .map_err(|e| format!("更新隧道配置失败：{e}"))?;
        if changed == 0 {
            return Err(format!("隧道配置 #{id} 不存在"));
        }
        get_tunnel(conn, id)
    } else {
        conn.execute(
            "INSERT INTO server_tunnels (server_id, name, local_port, remote_host, remote_port, open_in_browser, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![req.server_id, name, req.local_port as i64, remote_host, req.remote_port as i64, open_i, now()],
        )
        .map_err(|e| format!("保存隧道配置失败：{e}"))?;
        get_tunnel(conn, conn.last_insert_rowid())
    }
}

pub fn delete_tunnel(conn: &Connection, id: i64) -> Result<(), String> {
    conn.execute("DELETE FROM server_tunnels WHERE id = ?1", params![id])
        .map_err(|e| format!("删除隧道配置失败：{e}"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;
    use crate::servers::vault::init_vault;

    #[test]
    fn sqlite_file_contains_no_plaintext_secret_and_export_is_sanitized() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("projects.db");
        let conn = db::open(&db_path).unwrap();
        assert_eq!(db::schema_version(&conn), 5);

        let mut rt = VaultRuntime::default();
        init_vault(&conn, &mut rt, "vault-master-77", 30).unwrap();

        let saved = save_server(
            &conn,
            &rt,
            &ServerSaveReq {
                id: None,
                name: "生产主节点".into(),
                group_name: "生产集群".into(),
                host: "10.20.30.40".into(),
                port: 2222,
                username: "deploy".into(),
                auth_kind: ServerAuthKind::KeyEmbedded,
                password: Some("Sup3rS3cret!Pwd".into()),
                key_path: None,
                key_content: Some("PRIVATE-KEY-BODY-UNIQUE-999".into()),
                passphrase: Some("KeyPassPhrase#888".into()),
                keep_secret: false,
                tags: vec!["核心".into(), "Ubuntu".into()],
                notes: "测试备注".into(),
            },
        )
        .unwrap();
        assert!(saved.has_secret);

        // 编辑时 keep_secret=true 不传新密码应保留原密文
        let edited = save_server(
            &conn,
            &rt,
            &ServerSaveReq {
                id: Some(saved.id),
                name: "生产主节点-已改名".into(),
                group_name: "生产集群".into(),
                host: "10.20.30.40".into(),
                port: 2222,
                username: "deploy".into(),
                auth_kind: ServerAuthKind::KeyEmbedded,
                password: None,
                key_path: None,
                key_content: None,
                passphrase: None,
                keep_secret: true,
                tags: vec!["核心".into()],
                notes: "更新备注".into(),
            },
        )
        .unwrap();
        assert!(edited.has_secret);
        let (_, dec) = get_server_with_secret(&conn, &rt, edited.id).unwrap();
        assert_eq!(dec.password, None);
        assert_eq!(dec.key_content.as_deref(), Some("PRIVATE-KEY-BODY-UNIQUE-999"));
        assert_eq!(dec.passphrase.as_deref(), Some("KeyPassPhrase#888"));

        // 脱敏导出不含任何密码或私钥
        let export_path = dir.path().join("servers.json");
        let n = export_servers_json(&conn, &export_path).unwrap();
        assert_eq!(n, 1);
        let export_text = std::fs::read_to_string(&export_path).unwrap();
        assert!(export_text.contains("10.20.30.40"));
        assert!(!export_text.contains("Sup3rS3cret!Pwd"));
        assert!(!export_text.contains("PRIVATE-KEY-BODY-UNIQUE-999"));
        assert!(!export_text.contains("KeyPassPhrase#888"));

        // 刷盘后直接扫 SQLite 二进制文件，断言绝无明文密码/私钥
        conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);").unwrap();
        drop(conn);
        let raw_db = std::fs::read(&db_path).unwrap();
        let needle_pwd = b"Sup3rS3cret!Pwd";
        let needle_key = b"PRIVATE-KEY-BODY-UNIQUE-999";
        assert!(!raw_db.windows(needle_pwd.len()).any(|w| w == needle_pwd));
        assert!(!raw_db.windows(needle_key.len()).any(|w| w == needle_key));
    }

    #[test]
    fn snippets_seed_and_crud_and_host_key_tofu() {
        let conn = Connection::open_in_memory().unwrap();
        db::init(&conn).unwrap();

        let seeded = list_snippets(&conn).unwrap();
        assert_eq!(seeded.len(), 6);

        let added = save_snippet(
            &conn,
            &ServerSnippetSaveReq {
                id: None,
                group_name: "部署".into(),
                name: "重载 Nginx".into(),
                command: "nginx -t && systemctl reload nginx".into(),
                description: "校验后重载".into(),
                auto_enter: false,
            },
        )
        .unwrap();
        assert_eq!(list_snippets(&conn).unwrap().len(), 7);

        delete_snippet(&conn, added.id).unwrap();
        assert_eq!(list_snippets(&conn).unwrap().len(), 6);

        assert!(get_host_key(&conn, "1.2.3.4:22").unwrap().is_none());
        trust_host_key(&conn, "1.2.3.4:22", "ssh-ed25519", "SHA256:AAA").unwrap();
        assert_eq!(
            get_host_key(&conn, "1.2.3.4:22").unwrap(),
            Some(("ssh-ed25519".into(), "SHA256:AAA".into()))
        );
        trust_host_key(&conn, "1.2.3.4:22", "ssh-ed25519", "SHA256:BBB").unwrap();
        assert_eq!(
            get_host_key(&conn, "1.2.3.4:22").unwrap(),
            Some(("ssh-ed25519".into(), "SHA256:BBB".into()))
        );
    }

    #[test]
    fn tunnel_crud_and_cascade_delete_with_server() {
        let conn = Connection::open_in_memory().unwrap();
        db::init(&conn).unwrap();
        let mut rt = VaultRuntime::default();
        init_vault(&conn, &mut rt, "vault-pwd", 30).unwrap();

        let srv = save_server(
            &conn,
            &rt,
            &ServerSaveReq {
                id: None,
                name: "web-node".into(),
                group_name: "".into(),
                host: "10.0.0.2".into(),
                port: 22,
                username: "root".into(),
                auth_kind: ServerAuthKind::Password,
                password: Some("p".into()),
                key_path: None,
                key_content: None,
                passphrase: None,
                keep_secret: false,
                tags: vec![],
                notes: "".into(),
            },
        )
        .unwrap();

        let t = save_tunnel(
            &conn,
            &ServerTunnelSaveReq {
                id: None,
                server_id: srv.id,
                name: "Web 后台".into(),
                local_port: 8080,
                remote_host: "127.0.0.1".into(),
                remote_port: 8080,
                open_in_browser: true,
            },
        )
        .unwrap();
        assert_eq!(list_tunnels(&conn, srv.id).unwrap().len(), 1);
        assert_eq!(t.remote_port, 8080);

        delete_server(&conn, srv.id).unwrap();
        assert_eq!(list_tunnels(&conn, srv.id).unwrap().len(), 0);
    }

    #[test]
    fn partial_secret_merge_and_auth_switch_and_lock_guard() {
        let conn = Connection::open_in_memory().unwrap();
        db::init(&conn).unwrap();
        let mut rt = VaultRuntime::default();
        crate::servers::vault::init_vault(&conn, &mut rt, "Pass1234!", 30).unwrap();

        let saved = save_server(
            &conn,
            &rt,
            &ServerSaveReq {
                id: None,
                name: "节点A".into(),
                group_name: "".into(),
                host: "10.0.0.1".into(),
                port: 22,
                username: "root".into(),
                auth_kind: ServerAuthKind::KeyEmbedded,
                password: None,
                key_path: None,
                key_content: Some("PRIVATE-KEY-KEEP-ME".into()),
                passphrase: Some("old-pass".into()),
                keep_secret: false,
                tags: vec![],
                notes: "".into(),
            },
        )
        .unwrap();

        // 仅修改口令时保留原内置私钥
        save_server(
            &conn,
            &rt,
            &ServerSaveReq {
                id: Some(saved.id),
                name: "节点A".into(),
                group_name: "".into(),
                host: "10.0.0.1".into(),
                port: 22,
                username: "root".into(),
                auth_kind: ServerAuthKind::KeyEmbedded,
                password: None,
                key_path: None,
                key_content: None,
                passphrase: Some("new-pass".into()),
                keep_secret: true,
                tags: vec![],
                notes: "".into(),
            },
        )
        .unwrap();
        let (_, dec1) = get_server_with_secret(&conn, &rt, saved.id).unwrap();
        assert_eq!(dec1.key_content.as_deref(), Some("PRIVATE-KEY-KEEP-ME"));
        assert_eq!(dec1.passphrase.as_deref(), Some("new-pass"));

        // 切换到本机私钥路径且不传口令时，旧内置私钥与旧口令全部清除
        let switched = save_server(
            &conn,
            &rt,
            &ServerSaveReq {
                id: Some(saved.id),
                name: "节点A".into(),
                group_name: "".into(),
                host: "10.0.0.1".into(),
                port: 22,
                username: "root".into(),
                auth_kind: ServerAuthKind::KeyPath,
                password: None,
                key_path: Some(r"C:\Users\demo\.ssh\id_ed25519".into()),
                key_content: None,
                passphrase: None,
                keep_secret: true,
                tags: vec![],
                notes: "".into(),
            },
        )
        .unwrap();
        assert!(!switched.has_secret);
        let (_, dec2) = get_server_with_secret(&conn, &rt, saved.id).unwrap();
        assert!(dec2.is_empty());

        // 锁定后连无密文的 KeyPath 节点也不能读取或保存
        rt.lock();
        assert!(get_server_with_secret(&conn, &rt, saved.id).is_err());
        assert!(save_server(
            &conn,
            &rt,
            &ServerSaveReq {
                id: Some(saved.id),
                name: "节点A".into(),
                group_name: "".into(),
                host: "10.0.0.1".into(),
                port: 22,
                username: "root".into(),
                auth_kind: ServerAuthKind::KeyPath,
                password: None,
                key_path: Some(r"C:\Users\demo\.ssh\id_ed25519".into()),
                key_content: None,
                passphrase: None,
                keep_secret: true,
                tags: vec![],
                notes: "".into(),
            },
        )
        .is_err());
    }
}
