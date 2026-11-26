//! 服务器连接与管理模块的 Tauri 命令入口。所有敏感加解密、SSH/SFTP 通道与权限校验均在后端完成。

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use tauri::ipc::Channel;
use tauri::{AppHandle, Emitter, State};

use crate::commands::{blocking, AppState};

use super::monitor;
use super::sftp;
use super::ssh::{self, RawConnectOutcome};
use super::store;
use super::terminal::{self, ActiveSession, PtyCommand};
use super::tunnel::{self, RunningTunnel};
use super::vault::{self, VaultRuntime};
use super::{
    RemoteTextFile, ServerConnectResult, ServerItem, ServerMetrics, ServerSaveReq,
    ServerSessionStatusEvent, ServerSnippet, ServerSnippetSaveReq, ServerTermDataEvent,
    ServerTestResult, ServerTunnel, ServerTunnelSaveReq, ServerVaultStatus, SftpListing,
    SftpTransferProgress,
};

type R<T> = Result<T, String>;

const MAX_KEY_FILE_BYTES: u64 = 256 * 1024;

#[derive(Default)]
pub struct ServerState {
    vault: Arc<Mutex<VaultRuntime>>,
    sessions: Arc<Mutex<HashMap<String, Arc<ActiveSession>>>>,
    transfers: Mutex<HashMap<String, Arc<AtomicBool>>>,
    tunnels: Arc<Mutex<HashMap<i64, Arc<RunningTunnel>>>>,
    next_seq: AtomicU64,
}

fn stop_tunnels_for_session_in(tunnels: &Mutex<HashMap<i64, Arc<RunningTunnel>>>, session_id: &str) {
    if let Ok(mut map) = tunnels.lock() {
        let ids: Vec<i64> = map
            .iter()
            .filter(|(_, t)| t.session_id == session_id)
            .map(|(k, _)| *k)
            .collect();
        for id in ids {
            if let Some(t) = map.remove(&id) {
                t.stop();
            }
        }
    }
}

impl ServerState {
    pub fn active_session_count(&self) -> usize {
        self.sessions.lock().map(|m| m.len()).unwrap_or(0)
    }

    /// 校验保险库已解锁并立即释放锁，避免与 `db` 锁形成 AB-BA 死锁。
    fn ensure_unlocked(&self) -> R<()> {
        let rt = self.vault.lock().map_err(|_| "保险库锁异常".to_string())?;
        if !rt.is_unlocked() {
            return Err("服务器保险库未解锁，请先输入主密码".into());
        }
        Ok(())
    }

    fn get_session(&self, session_id: &str) -> R<Arc<ActiveSession>> {
        self.sessions
            .lock()
            .map_err(|_| "会话状态锁异常".to_string())?
            .get(session_id)
            .cloned()
            .ok_or_else(|| "SSH 会话不存在或已断开，请重新连接".to_string())
    }

    fn stop_tunnels_for_session(&self, session_id: &str) {
        stop_tunnels_for_session_in(&self.tunnels, session_id);
    }

    fn stop_tunnels_for_server(&self, server_id: i64) {
        if let Ok(mut map) = self.tunnels.lock() {
            let ids: Vec<i64> = map
                .iter()
                .filter(|(_, t)| t.server_id == server_id)
                .map(|(k, _)| *k)
                .collect();
            for id in ids {
                if let Some(t) = map.remove(&id) {
                    t.stop();
                }
            }
        }
    }

    fn stop_all_tunnels(&self) {
        if let Ok(mut map) = self.tunnels.lock() {
            for (_, t) in map.drain() {
                t.stop();
            }
        }
    }

    fn close_all_sessions(&self) {
        self.stop_all_tunnels();
        if let Ok(mut map) = self.sessions.lock() {
            for (_, sess) in map.drain() {
                let _ = sess.pty_tx.send(PtyCommand::Close);
            }
        }
    }
}

// ---------------------------------------------------------------- 主密码保险库

#[tauri::command]
pub fn server_vault_status(app_state: State<AppState>, srv: State<ServerState>) -> R<ServerVaultStatus> {
    let conn = app_state.conn()?;
    let rt = srv.vault.lock().map_err(|_| "保险库锁异常".to_string())?;
    vault::status(&conn, &rt)
}

#[tauri::command]
pub async fn server_vault_init(
    app_state: State<'_, AppState>,
    srv: State<'_, ServerState>,
    master_password: String,
    idle_lock_minutes: i64,
) -> R<ServerVaultStatus> {
    let db = app_state.db.clone();
    let vault_rt = srv.vault.clone();
    // Argon2id 耗时约 40–80ms，放到阻塞线程池避免阻塞异步运行时
    blocking(move || {
        let conn = db.lock().map_err(|_| "数据库锁异常".to_string())?;
        let mut rt = vault_rt.lock().map_err(|_| "保险库锁异常".to_string())?;
        vault::init_vault(&conn, &mut rt, &master_password, idle_lock_minutes)
    })
    .await
}

#[tauri::command]
pub async fn server_vault_unlock(
    app_state: State<'_, AppState>,
    srv: State<'_, ServerState>,
    master_password: String,
) -> R<ServerVaultStatus> {
    let db = app_state.db.clone();
    let vault_rt = srv.vault.clone();
    blocking(move || {
        let conn = db.lock().map_err(|_| "数据库锁异常".to_string())?;
        let mut rt = vault_rt.lock().map_err(|_| "保险库锁异常".to_string())?;
        vault::unlock_vault(&conn, &mut rt, &master_password)
    })
    .await
}

#[tauri::command]
pub fn server_vault_lock(app_state: State<AppState>, srv: State<ServerState>) -> R<ServerVaultStatus> {
    srv.close_all_sessions();
    let conn = app_state.conn()?;
    let mut rt = srv.vault.lock().map_err(|_| "保险库锁异常".to_string())?;
    rt.lock();
    vault::status(&conn, &rt)
}

#[tauri::command]
pub fn server_vault_set_idle(
    app_state: State<AppState>,
    srv: State<ServerState>,
    idle_lock_minutes: i64,
) -> R<ServerVaultStatus> {
    let conn = app_state.conn()?;
    let rt = srv.vault.lock().map_err(|_| "保险库锁异常".to_string())?;
    if !rt.is_unlocked() {
        return Err("服务器保险库未解锁".into());
    }
    vault::set_idle_minutes(&conn, &rt, idle_lock_minutes)
}

#[tauri::command]
pub async fn server_vault_change_password(
    app_state: State<'_, AppState>,
    srv: State<'_, ServerState>,
    old_password: String,
    new_password: String,
) -> R<()> {
    let db = app_state.db.clone();
    let vault_rt = srv.vault.clone();
    blocking(move || {
        let mut conn = db.lock().map_err(|_| "数据库锁异常".to_string())?;
        let mut rt = vault_rt.lock().map_err(|_| "保险库锁异常".to_string())?;
        vault::change_password(&mut conn, &mut rt, &old_password, &new_password)
    })
    .await
}

#[tauri::command]
pub fn server_vault_reset(app_state: State<AppState>, srv: State<ServerState>) -> R<ServerVaultStatus> {
    srv.close_all_sessions();
    let mut conn = app_state.conn()?;
    let mut rt = srv.vault.lock().map_err(|_| "保险库锁异常".to_string())?;
    vault::reset_vault(&mut conn, &mut rt)
}

// ---------------------------------------------------------------- 服务器清单

#[tauri::command]
pub fn server_list(app_state: State<AppState>, srv: State<ServerState>) -> R<Vec<ServerItem>> {
    srv.ensure_unlocked()?;
    let conn = app_state.conn()?;
    store::list_servers(&conn)
}

#[tauri::command]
pub fn server_save(app_state: State<AppState>, srv: State<ServerState>, req: ServerSaveReq) -> R<ServerItem> {
    let conn = app_state.conn()?;
    let rt = srv.vault.lock().map_err(|_| "保险库锁异常".to_string())?;
    if !rt.is_unlocked() {
        return Err("服务器保险库未解锁".into());
    }
    store::save_server(&conn, &rt, &req)
}

#[tauri::command]
pub fn server_delete(app_state: State<AppState>, srv: State<ServerState>, id: i64) -> R<()> {
    srv.ensure_unlocked()?;
    srv.stop_tunnels_for_server(id);
    if let Ok(mut map) = srv.sessions.lock() {
        let to_close: Vec<String> = map
            .iter()
            .filter(|(_, s)| s.server_id == id)
            .map(|(k, _)| k.clone())
            .collect();
        for sid in to_close {
            if let Some(sess) = map.remove(&sid) {
                let _ = sess.pty_tx.send(PtyCommand::Close);
            }
        }
    }
    let conn = app_state.conn()?;
    store::delete_server(&conn, id)
}

#[tauri::command]
pub async fn server_test(
    app_state: State<'_, AppState>,
    srv: State<'_, ServerState>,
    id: i64,
) -> R<ServerTestResult> {
    srv.ensure_unlocked()?;
    let item = {
        let conn = app_state.conn()?;
        store::get_server(&conn, id)?
    };
    Ok(ssh::test_connectivity(&item.host, item.port).await)
}

#[tauri::command]
pub async fn server_export_json(app_state: State<'_, AppState>, srv: State<'_, ServerState>, path: String) -> R<usize> {
    srv.ensure_unlocked()?;
    let db = app_state.db.clone();
    blocking(move || {
        let conn = db.lock().map_err(|_| "数据库锁异常".to_string())?;
        store::export_servers_json(&conn, Path::new(&path))
    })
    .await
}

#[tauri::command]
pub fn server_pick_key_dir() -> R<String> {
    let home = std::env::var("USERPROFILE").unwrap_or_default();
    let ssh_dir = Path::new(&home).join(".ssh");
    if ssh_dir.is_dir() {
        Ok(ssh_dir.to_string_lossy().into_owned())
    } else {
        Ok(home)
    }
}

/// 读取用户通过系统文件对话框选择的 SSH 私钥文本（限制 ≤ 256 KB，非二进制）以供加密写入便携库。
#[tauri::command]
pub fn server_read_key_file(path: String) -> R<String> {
    let p = Path::new(path.trim());
    let meta = std::fs::metadata(p).map_err(|e| format!("无法读取私钥文件：{e}"))?;
    if !meta.is_file() {
        return Err("所选路径不是文件".into());
    }
    if meta.len() > MAX_KEY_FILE_BYTES {
        return Err("所选文件超过 256 KB，不像有效的 SSH 私钥文件".into());
    }
    let bytes = std::fs::read(p).map_err(|e| format!("读取私钥文件失败：{e}"))?;
    if sftp::looks_binary(&bytes) {
        return Err("所选文件似乎是二进制文件，不是 PEM/OpenSSH 私钥文本".into());
    }
    String::from_utf8(bytes).map_err(|_| "私钥文件不是有效的 UTF-8 文本".into())
}

#[tauri::command]
pub fn server_open_external_wt(app_state: State<AppState>, srv: State<ServerState>, id: i64) -> R<()> {
    srv.ensure_unlocked()?;
    let conn = app_state.conn()?;
    let item = store::get_server(&conn, id)?;
    ssh::open_external_wt(&item)
}

// ---------------------------------------------------------------- SSH 会话与终端

#[tauri::command]
pub async fn server_connect(
    app: AppHandle,
    app_state: State<'_, AppState>,
    srv: State<'_, ServerState>,
    id: i64,
    cols: u32,
    rows: u32,
    accept_fingerprint: Option<String>,
) -> R<ServerConnectResult> {
    let (item, secret, trusted) = {
        let conn = app_state.conn()?;
        let rt = srv.vault.lock().map_err(|_| "保险库锁异常".to_string())?;
        if !rt.is_unlocked() {
            return Err("服务器保险库未解锁".into());
        }
        let (item, secret) = store::get_server_with_secret(&conn, &rt, id)?;
        let host_port = format!("{}:{}", item.host, item.port);
        let trusted = store::get_host_key(&conn, &host_port)?;
        (item, secret, trusted)
    };

    let outcome = ssh::connect_authenticated(&item, &secret, trusted, accept_fingerprint).await?;
    let (handle, newly_trusted) = match outcome {
        RawConnectOutcome::HostKeyPrompt(prompt) => {
            return Ok(ServerConnectResult::HostKey { prompt });
        }
        RawConnectOutcome::Connected { handle, newly_trusted } => (Arc::new(handle), newly_trusted),
    };

    // 记录新信任的主机指纹与最近连接时间
    {
        let conn = app_state.conn()?;
        if let Some((kt, fp)) = newly_trusted {
            let hp = format!("{}:{}", item.host, item.port);
            let _ = store::trust_host_key(&conn, &hp, &kt, &fp);
        }
        let _ = store::touch_last_connected(&conn, item.id);
    }

    let (os_hint, initial_cwd) = ssh::probe_remote_env(&handle).await;
    let seq = srv.next_seq.fetch_add(1, Ordering::SeqCst) + 1;
    let session_id = format!("srv-{}-{seq}", item.id);

    let app_data = app.clone();
    let sid_data = session_id.clone();
    let app_status = app.clone();
    let sid_status = session_id.clone();
    let sessions_cleanup = srv.sessions.clone();
    let tunnels_cleanup = srv.tunnels.clone();

    let session = terminal::spawn_pty_session(
        item.id,
        os_hint.clone(),
        handle,
        cols,
        rows,
        move |data| {
            let _ = app_data.emit(
                "server-term-data",
                ServerTermDataEvent {
                    session_id: sid_data.clone(),
                    data,
                },
            );
        },
        move |state, reason| {
            if state == "disconnected" {
                stop_tunnels_for_session_in(&tunnels_cleanup, &sid_status);
                if let Ok(mut map) = sessions_cleanup.lock() {
                    map.remove(&sid_status);
                }
            }
            let _ = app_status.emit(
                "server-session-status",
                ServerSessionStatusEvent {
                    session_id: sid_status.clone(),
                    state: state.to_string(),
                    reason,
                },
            );
        },
    )
    .await?;

    srv.sessions
        .lock()
        .map_err(|_| "会话状态锁异常".to_string())?
        .insert(session_id.clone(), session);

    Ok(ServerConnectResult::Connected {
        session_id,
        initial_cwd,
        os_hint,
    })
}

#[tauri::command]
pub fn server_disconnect(srv: State<ServerState>, session_id: String) -> R<()> {
    srv.stop_tunnels_for_session(&session_id);
    if let Ok(mut map) = srv.sessions.lock() {
        if let Some(sess) = map.remove(&session_id) {
            let _ = sess.pty_tx.send(PtyCommand::Close);
        }
    }
    Ok(())
}

#[tauri::command]
pub fn server_term_write(srv: State<ServerState>, session_id: String, data: String) -> R<()> {
    let sess = srv.get_session(&session_id)?;
    sess.pty_tx
        .send(PtyCommand::Write(data.into_bytes()))
        .map_err(|_| "终端会话已断开".to_string())
}

#[tauri::command]
pub fn server_term_resize(srv: State<ServerState>, session_id: String, cols: u32, rows: u32) -> R<()> {
    let sess = srv.get_session(&session_id)?;
    let _ = sess.pty_tx.send(PtyCommand::Resize { cols, rows });
    Ok(())
}

// ---------------------------------------------------------------- SFTP 远程文件与在线编辑

#[tauri::command]
pub async fn server_sftp_list(
    srv: State<'_, ServerState>,
    session_id: String,
    path: String,
    show_hidden: bool,
) -> R<SftpListing> {
    let sess = srv.get_session(&session_id)?;
    let s = sess.get_or_open_sftp().await?;
    match sftp::list_dir(&s, &path, show_hidden).await {
        Ok(listing) => Ok(listing),
        Err(e) => {
            sess.reset_sftp().await;
            Err(e)
        }
    }
}

#[tauri::command]
pub async fn server_sftp_mkdir(srv: State<'_, ServerState>, session_id: String, dir_path: String) -> R<()> {
    let sess = srv.get_session(&session_id)?;
    let s = sess.get_or_open_sftp().await?;
    sftp::mkdir(&s, &dir_path).await
}

#[tauri::command]
pub async fn server_sftp_create_file(srv: State<'_, ServerState>, session_id: String, file_path: String) -> R<()> {
    let sess = srv.get_session(&session_id)?;
    let s = sess.get_or_open_sftp().await?;
    sftp::create_file(&s, &file_path).await
}

#[tauri::command]
pub async fn server_sftp_rename(
    srv: State<'_, ServerState>,
    session_id: String,
    old_path: String,
    new_path: String,
) -> R<()> {
    let sess = srv.get_session(&session_id)?;
    let s = sess.get_or_open_sftp().await?;
    sftp::rename_entry(&s, &old_path, &new_path).await
}

#[tauri::command]
pub async fn server_sftp_delete(
    srv: State<'_, ServerState>,
    session_id: String,
    path: String,
    is_dir: bool,
) -> R<()> {
    let sess = srv.get_session(&session_id)?;
    let s = sess.get_or_open_sftp().await?;
    sftp::delete_entry(&s, &path, is_dir).await
}

#[tauri::command]
pub async fn server_sftp_chmod(
    srv: State<'_, ServerState>,
    session_id: String,
    path: String,
    mode: u32,
) -> R<()> {
    let sess = srv.get_session(&session_id)?;
    let s = sess.get_or_open_sftp().await?;
    sftp::chmod_entry(&s, &path, mode).await
}

#[tauri::command]
pub async fn server_sftp_upload(
    srv: State<'_, ServerState>,
    session_id: String,
    local_paths: Vec<String>,
    remote_dir: String,
    on_progress: Channel<SftpTransferProgress>,
) -> R<String> {
    let sess = srv.get_session(&session_id)?;
    let s = sess.get_or_open_sftp().await?;
    let tid = format!("up-{}", srv.next_seq.fetch_add(1, Ordering::SeqCst) + 1);
    let cancel = Arc::new(AtomicBool::new(false));
    if let Ok(mut map) = srv.transfers.lock() {
        map.insert(tid.clone(), cancel.clone());
    }
    let res = sftp::upload_files(&s, tid.clone(), &local_paths, &remote_dir, cancel, move |p| {
        let _ = on_progress.send(p);
    })
    .await;
    if let Ok(mut map) = srv.transfers.lock() {
        map.remove(&tid);
    }
    res?;
    Ok(tid)
}

#[tauri::command]
pub async fn server_sftp_download(
    srv: State<'_, ServerState>,
    session_id: String,
    remote_path: String,
    local_dir: String,
    on_progress: Channel<SftpTransferProgress>,
) -> R<String> {
    let sess = srv.get_session(&session_id)?;
    let s = sess.get_or_open_sftp().await?;
    let tid = format!("dl-{}", srv.next_seq.fetch_add(1, Ordering::SeqCst) + 1);
    let cancel = Arc::new(AtomicBool::new(false));
    if let Ok(mut map) = srv.transfers.lock() {
        map.insert(tid.clone(), cancel.clone());
    }
    let res = sftp::download_file(&s, tid.clone(), &remote_path, &local_dir, cancel, move |p| {
        let _ = on_progress.send(p);
    })
    .await;
    if let Ok(mut map) = srv.transfers.lock() {
        map.remove(&tid);
    }
    res?;
    Ok(tid)
}

#[tauri::command]
pub fn server_sftp_cancel_transfer(srv: State<ServerState>, transfer_id: String) -> R<()> {
    if let Ok(map) = srv.transfers.lock() {
        if let Some(flag) = map.get(&transfer_id) {
            flag.store(true, Ordering::SeqCst);
        }
    }
    Ok(())
}

#[tauri::command]
pub async fn server_sftp_read_text(
    srv: State<'_, ServerState>,
    session_id: String,
    path: String,
) -> R<RemoteTextFile> {
    let sess = srv.get_session(&session_id)?;
    let s = sess.get_or_open_sftp().await?;
    sftp::read_text_file(&s, &path).await
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WriteTextResp {
    size: usize,
}

#[tauri::command]
pub async fn server_sftp_write_text(
    srv: State<'_, ServerState>,
    session_id: String,
    path: String,
    content: String,
) -> R<WriteTextResp> {
    let sess = srv.get_session(&session_id)?;
    let s = sess.get_or_open_sftp().await?;
    let size = sftp::write_text_file(&s, &path, &content).await?;
    Ok(WriteTextResp { size })
}

// ---------------------------------------------------------------- Linux 状态采集与快捷命令

#[tauri::command]
pub async fn server_monitor_poll(srv: State<'_, ServerState>, session_id: String) -> R<ServerMetrics> {
    let sess = srv.get_session(&session_id)?;
    Ok(monitor::poll_session_metrics(&sess).await)
}

#[tauri::command]
pub fn server_snippet_list(app_state: State<AppState>, srv: State<ServerState>) -> R<Vec<ServerSnippet>> {
    srv.ensure_unlocked()?;
    let conn = app_state.conn()?;
    store::list_snippets(&conn)
}

#[tauri::command]
pub fn server_snippet_save(
    app_state: State<AppState>,
    srv: State<ServerState>,
    req: ServerSnippetSaveReq,
) -> R<ServerSnippet> {
    srv.ensure_unlocked()?;
    let conn = app_state.conn()?;
    store::save_snippet(&conn, &req)
}

#[tauri::command]
pub fn server_snippet_delete(app_state: State<AppState>, srv: State<ServerState>, id: i64) -> R<()> {
    srv.ensure_unlocked()?;
    let conn = app_state.conn()?;
    store::delete_snippet(&conn, id)
}

// ---------------------------------------------------------------- 一键端口隧道

fn enrich_tunnel(mut item: ServerTunnel, srv: &ServerState) -> ServerTunnel {
    if let Ok(map) = srv.tunnels.lock() {
        if let Some(rt) = map.get(&item.id) {
            let (bound, conns, err) = rt.snapshot();
            item.active = true;
            item.bound_port = Some(bound);
            item.active_conns = conns;
            item.last_error = err;
        }
    }
    item
}

#[tauri::command]
pub fn server_tunnel_list(
    app_state: State<AppState>,
    srv: State<ServerState>,
    server_id: i64,
) -> R<Vec<ServerTunnel>> {
    srv.ensure_unlocked()?;
    let conn = app_state.conn()?;
    let items = store::list_tunnels(&conn, server_id)?;
    Ok(items.into_iter().map(|t| enrich_tunnel(t, &srv)).collect())
}

#[tauri::command]
pub fn server_tunnel_save(
    app_state: State<AppState>,
    srv: State<ServerState>,
    req: ServerTunnelSaveReq,
) -> R<ServerTunnel> {
    srv.ensure_unlocked()?;
    let conn = app_state.conn()?;
    let saved = store::save_tunnel(&conn, &req)?;
    Ok(enrich_tunnel(saved, &srv))
}

#[tauri::command]
pub fn server_tunnel_delete(
    app_state: State<AppState>,
    srv: State<ServerState>,
    id: i64,
) -> R<()> {
    srv.ensure_unlocked()?;
    if let Ok(mut map) = srv.tunnels.lock() {
        if let Some(rt) = map.remove(&id) {
            rt.stop();
        }
    }
    let conn = app_state.conn()?;
    store::delete_tunnel(&conn, id)
}

#[tauri::command]
pub async fn server_tunnel_start(
    app_state: State<'_, AppState>,
    srv: State<'_, ServerState>,
    session_id: String,
    tunnel_id: i64,
) -> R<ServerTunnel> {
    srv.ensure_unlocked()?;
    let item = {
        let conn = app_state.conn()?;
        store::get_tunnel(&conn, tunnel_id)?
    };
    // 如果已在运行直接返回最新状态
    if let Ok(map) = srv.tunnels.lock() {
        if map.contains_key(&tunnel_id) {
            return Ok(enrich_tunnel(item, &srv));
        }
    }
    let sess = srv.get_session(&session_id)?;
    let running = tunnel::start_local_forward(
        item.server_id,
        session_id,
        sess.handle.clone(),
        item.local_port,
        item.remote_host.clone(),
        item.remote_port,
    )
    .await?;

    if let Ok(mut map) = srv.tunnels.lock() {
        map.insert(item.id, running);
    }
    Ok(enrich_tunnel(item, &srv))
}

#[tauri::command]
pub fn server_tunnel_stop(srv: State<ServerState>, tunnel_id: i64) -> R<()> {
    srv.ensure_unlocked()?;
    if let Ok(mut map) = srv.tunnels.lock() {
        if let Some(rt) = map.remove(&tunnel_id) {
            rt.stop();
        }
    }
    Ok(())
}
