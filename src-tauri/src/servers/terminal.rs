//! 交互式 PTY 终端会话管理与 UTF-8 跨包流式解码（防止中文被 TCP 分包切碎乱码）。

use std::sync::{Arc, Mutex};

use russh::client;
use russh::ChannelMsg;
use russh_sftp::client::SftpSession;
use tokio::sync::{mpsc, Mutex as AsyncMutex};

use super::ssh::TofuHandler;

/// 流式 UTF-8 解码器：缓存末尾 1–3 字节尚未收齐的多字节字符，下一帧到达时拼接还原。
#[derive(Default)]
pub struct Utf8StreamDecoder {
    pending: Vec<u8>,
}

impl Utf8StreamDecoder {
    pub fn push(&mut self, chunk: &[u8]) -> String {
        if chunk.is_empty() {
            return String::new();
        }
        self.pending.extend_from_slice(chunk);
        let mut out = String::new();
        loop {
            match std::str::from_utf8(&self.pending) {
                Ok(valid) => {
                    out.push_str(valid);
                    self.pending.clear();
                    break;
                }
                Err(err) => {
                    let valid_up_to = err.valid_up_to();
                    if valid_up_to > 0 {
                        out.push_str(std::str::from_utf8(&self.pending[..valid_up_to]).unwrap_or_default());
                    }
                    match err.error_len() {
                        Some(invalid_len) => {
                            out.push('\u{FFFD}');
                            self.pending.drain(..valid_up_to + invalid_len);
                        }
                        None => {
                            // 末尾是不完整的 UTF-8 序列，留待下一帧
                            self.pending.drain(..valid_up_to);
                            break;
                        }
                    }
                }
            }
        }
        out
    }
}

pub enum PtyCommand {
    Write(Vec<u8>),
    Resize { cols: u32, rows: u32 },
    Close,
}

/// 一条已建立的服务器会话：单底层 SSH 连接同时承载 PTY 终端、懒初始化 SFTP 与轻量监控采集。
pub struct ActiveSession {
    pub server_id: i64,
    pub os_hint: String,
    pub handle: Arc<client::Handle<TofuHandler>>,
    pub pty_tx: mpsc::UnboundedSender<PtyCommand>,
    pub sftp: AsyncMutex<Option<Arc<SftpSession>>>,
    /// 上次采样的 Linux `/proc/stat` `(idle, total)`，用于计算实时 CPU 百分比。
    pub prev_cpu: Mutex<Option<(u64, u64)>>,
}

impl ActiveSession {
    /// 按需懒开 SFTP 子系统并复用（同一 SSH 连接，不重复握手）。
    pub async fn get_or_open_sftp(&self) -> Result<Arc<SftpSession>, String> {
        let mut guard = self.sftp.lock().await;
        if let Some(existing) = guard.as_ref() {
            return Ok(existing.clone());
        }
        let ch = self
            .handle
            .channel_open_session()
            .await
            .map_err(|e| format!("打开 SFTP 通道失败：{e}"))?;
        ch.request_subsystem(true, "sftp")
            .await
            .map_err(|e| format!("请求远端 SFTP 子系统失败：{e}"))?;
        let sftp = SftpSession::new(ch.into_stream())
            .await
            .map_err(|e| format!("初始化 SFTP 会话失败：{e}"))?;
        let arc = Arc::new(sftp);
        *guard = Some(arc.clone());
        Ok(arc)
    }

    /// 当 SFTP 操作遇到通道断开错误时，清理缓存以便下次自动重开 SFTP 子系统。
    pub async fn reset_sftp(&self) {
        let mut guard = self.sftp.lock().await;
        *guard = None;
    }
}

/// 在已认证的 SSH 连接上打开 PTY + Shell，并启动后台双向流任务。
pub async fn spawn_pty_session<FData, FStatus>(
    server_id: i64,
    os_hint: String,
    handle: Arc<client::Handle<TofuHandler>>,
    cols: u32,
    rows: u32,
    on_data: FData,
    on_status: FStatus,
) -> Result<Arc<ActiveSession>, String>
where
    FData: Fn(String) + Send + Sync + 'static,
    FStatus: Fn(&'static str, Option<String>) + Send + Sync + 'static,
{
    let mut ch = handle
        .channel_open_session()
        .await
        .map_err(|e| format!("打开终端会话通道失败：{e}"))?;

    ch.request_pty(true, "xterm-256color", cols.max(20), rows.max(6), 0, 0, &[])
        .await
        .map_err(|e| format!("申请 PTY 伪终端失败：{e}"))?;

    ch.request_shell(true)
        .await
        .map_err(|e| format!("启动交互式 Shell 失败：{e}"))?;

    let (tx, mut rx) = mpsc::unbounded_channel::<PtyCommand>();
    let session = Arc::new(ActiveSession {
        server_id,
        os_hint,
        handle,
        pty_tx: tx,
        sftp: AsyncMutex::new(None),
        prev_cpu: Mutex::new(None),
    });

    tokio::spawn(async move {
        let mut decoder = Utf8StreamDecoder::default();
        loop {
            tokio::select! {
                cmd = rx.recv() => {
                    match cmd {
                        Some(PtyCommand::Write(bytes)) => {
                            if let Err(e) = ch.data(&bytes[..]).await {
                                on_status("error", Some(format!("写入终端失败：{e}")));
                                break;
                            }
                        }
                        Some(PtyCommand::Resize { cols, rows }) => {
                            let _ = ch.window_change(cols.max(20), rows.max(6), 0, 0).await;
                        }
                        Some(PtyCommand::Close) | None => {
                            let _ = ch.eof().await;
                            let _ = ch.close().await;
                            on_status("disconnected", Some("已主动断开连接".into()));
                            break;
                        }
                    }
                }
                msg = ch.wait() => {
                    match msg {
                        Some(ChannelMsg::Data { data }) => {
                            let text = decoder.push(&data);
                            if !text.is_empty() {
                                on_data(text);
                            }
                        }
                        Some(ChannelMsg::ExtendedData { data, .. }) => {
                            let text = decoder.push(&data);
                            if !text.is_empty() {
                                on_data(text);
                            }
                        }
                        Some(ChannelMsg::Eof) | Some(ChannelMsg::Close) | None => {
                            on_status("disconnected", Some("远程会话已关闭".into()));
                            break;
                        }
                        Some(ChannelMsg::ExitStatus { exit_status }) => {
                            on_status("disconnected", Some(format!("远程 Shell 已退出（状态码 {exit_status}）")));
                            break;
                        }
                        _ => {}
                    }
                }
            }
        }
    });

    Ok(session)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utf8_stream_decoder_reassembles_split_chinese_characters() {
        let mut dec = Utf8StreamDecoder::default();
        let bytes = "你好，服务器连接成功！".as_bytes();
        // 故意按 2 字节切碎（中文为 3 字节 UTF-8）
        let mut collected = String::new();
        for chunk in bytes.chunks(2) {
            collected.push_str(&dec.push(chunk));
        }
        assert_eq!(collected, "你好，服务器连接成功！");
    }

    #[test]
    fn utf8_stream_decoder_replaces_invalid_byte_without_stalling() {
        let mut dec = Utf8StreamDecoder::default();
        let out = dec.push(&[b'A', 0xFF, b'B']);
        assert_eq!(out, "A\u{FFFD}B");
    }
}
