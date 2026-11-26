//! 服务器连接与管理模块：便携主密码保险库、SSH 会话、SFTP 与 Linux 状态采集。

pub mod api;
pub mod monitor;
pub mod sftp;
pub mod ssh;
pub mod store;
pub mod terminal;
pub mod tunnel;
pub mod vault;

use serde::{Deserialize, Serialize};

/// 远程在线编辑文本上限：5 MB（与本地内置编辑器一致）
pub const MAX_REMOTE_TEXT_BYTES: usize = 5 * 1024 * 1024;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ServerAuthKind {
    Password,
    KeyPath,
    KeyEmbedded,
}

impl ServerAuthKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Password => "password",
            Self::KeyPath => "key_path",
            Self::KeyEmbedded => "key_embedded",
        }
    }

    pub fn from_str(s: &str) -> Self {
        match s {
            "key_path" => Self::KeyPath,
            "key_embedded" => Self::KeyEmbedded,
            _ => Self::Password,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ServerVaultStatus {
    pub initialized: bool,
    pub unlocked: bool,
    pub idle_lock_minutes: i64,
    pub server_count: i64,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ServerItem {
    pub id: i64,
    pub name: String,
    pub group_name: String,
    pub host: String,
    pub port: u16,
    pub username: String,
    pub auth_kind: ServerAuthKind,
    pub key_path: String,
    pub has_secret: bool,
    pub tags: Vec<String>,
    pub notes: String,
    pub created_at: String,
    pub last_connected_at: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ServerSaveReq {
    pub id: Option<i64>,
    pub name: String,
    #[serde(default)]
    pub group_name: String,
    pub host: String,
    pub port: u16,
    pub username: String,
    pub auth_kind: ServerAuthKind,
    pub password: Option<String>,
    pub key_path: Option<String>,
    pub key_content: Option<String>,
    pub passphrase: Option<String>,
    #[serde(default)]
    pub keep_secret: bool,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub notes: String,
}

/// 仅后端内部使用，经 AES-256-GCM 加密后写入 `servers.secret_cipher`，绝不直接透传给前端。
#[derive(Serialize, Deserialize, Clone, Default, PartialEq, Eq)]
pub struct SecretPayload {
    pub password: Option<String>,
    pub key_content: Option<String>,
    pub passphrase: Option<String>,
}

impl std::fmt::Debug for SecretPayload {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SecretPayload")
            .field("password", &self.password.as_ref().map(|_| "<redacted>"))
            .field("key_content", &self.key_content.as_ref().map(|_| "<redacted>"))
            .field("passphrase", &self.passphrase.as_ref().map(|_| "<redacted>"))
            .finish()
    }
}

impl Drop for SecretPayload {
    fn drop(&mut self) {
        use zeroize::Zeroize;
        if let Some(s) = self.password.as_mut() {
            s.zeroize();
        }
        if let Some(s) = self.key_content.as_mut() {
            s.zeroize();
        }
        if let Some(s) = self.passphrase.as_mut() {
            s.zeroize();
        }
    }
}

impl SecretPayload {
    pub fn is_empty(&self) -> bool {
        self.password.as_deref().is_none_or(str::is_empty)
            && self.key_content.as_deref().is_none_or(str::is_empty)
            && self.passphrase.as_deref().is_none_or(str::is_empty)
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ServerTestResult {
    pub ok: bool,
    pub latency_ms: Option<u64>,
    pub banner: Option<String>,
    pub error: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct HostKeyPrompt {
    pub host_port: String,
    pub key_type: String,
    pub fingerprint: String,
    /// "new" | "changed"
    pub kind: String,
    pub previous_fingerprint: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum ServerConnectResult {
    #[serde(rename_all = "camelCase")]
    Connected {
        session_id: String,
        initial_cwd: String,
        os_hint: String,
    },
    #[serde(rename_all = "camelCase")]
    HostKey { prompt: HostKeyPrompt },
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ServerTermDataEvent {
    pub session_id: String,
    pub data: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ServerSessionStatusEvent {
    pub session_id: String,
    /// "connected" | "disconnected" | "error"
    pub state: String,
    pub reason: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct SftpEntry {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    pub is_symlink: bool,
    pub size: u64,
    pub mode: u32,
    pub perm_text: String,
    pub owner: String,
    pub modified_at: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct SftpListing {
    pub cwd: String,
    pub entries: Vec<SftpEntry>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct SftpTransferProgress {
    pub transfer_id: String,
    /// "upload" | "download"
    pub direction: String,
    pub file_name: String,
    pub bytes_done: u64,
    pub bytes_total: u64,
    pub done: bool,
    pub error: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct RemoteTextFile {
    pub path: String,
    pub content: String,
    pub size: usize,
    pub encoding: String,
    pub readonly: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ServerMetrics {
    pub supported: bool,
    pub reason: Option<String>,
    pub os_name: Option<String>,
    pub uptime_sec: Option<u64>,
    pub cpu_percent: f64,
    pub load_avg: Option<[f64; 3]>,
    pub mem_used_bytes: u64,
    pub mem_total_bytes: u64,
    pub disk_used_bytes: u64,
    pub disk_total_bytes: u64,
    pub disk_mount: String,
    pub sampled_at: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ServerSnippet {
    pub id: i64,
    pub group_name: String,
    pub name: String,
    pub command: String,
    pub description: String,
    pub auto_enter: bool,
    pub sort: i64,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ServerSnippetSaveReq {
    pub id: Option<i64>,
    #[serde(default)]
    pub group_name: String,
    pub name: String,
    pub command: String,
    #[serde(default)]
    pub description: String,
    pub auto_enter: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ServerTunnel {
    pub id: i64,
    pub server_id: i64,
    pub name: String,
    /// 配置的本地端口（0 表示启动时自动分配空闲端口）
    pub local_port: u16,
    pub remote_host: String,
    pub remote_port: u16,
    pub open_in_browser: bool,
    pub created_at: String,
    /// 运行期状态字段（不落库）
    pub active: bool,
    pub bound_port: Option<u16>,
    pub active_conns: usize,
    pub last_error: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ServerTunnelSaveReq {
    pub id: Option<i64>,
    pub server_id: i64,
    pub name: String,
    pub local_port: u16,
    #[serde(default = "default_remote_host")]
    pub remote_host: String,
    pub remote_port: u16,
    #[serde(default = "default_true")]
    pub open_in_browser: bool,
}

fn default_remote_host() -> String {
    "127.0.0.1".to_string()
}

fn default_true() -> bool {
    true
}
