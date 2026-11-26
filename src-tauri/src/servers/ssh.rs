//! 基于纯 Rust `russh` 的 SSH 连接建立、TOFU 主机指纹校验、连通性测试、复用 exec 与外部 Windows Terminal 启动。

use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use russh::client;
use russh::keys::{decode_secret_key, load_secret_key, HashAlg, PrivateKeyWithHashAlg, PublicKeyOrCertificate};
use russh::ChannelMsg;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::net::TcpStream;

use crate::launcher;
use crate::util::CREATE_NEW_CONSOLE;

use super::{HostKeyPrompt, SecretPayload, ServerAuthKind, ServerItem, ServerTestResult};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const TEST_TIMEOUT: Duration = Duration::from_secs(6);

/// 主机指纹比对纯函数：便于单元测试覆盖 TOFU 首次信任、已信任通过、指纹变更强警告与用户显式接受。
pub fn evaluate_host_key(
    host_port: &str,
    key_type: &str,
    actual_fp: &str,
    trusted: Option<&(String, String)>,
    accept_fp: Option<&str>,
) -> Result<bool, HostKeyPrompt> {
    if accept_fp == Some(actual_fp) {
        return Ok(true);
    }
    match trusted {
        Some((_, saved_fp)) if saved_fp == actual_fp => Ok(false),
        Some((_, saved_fp)) => Err(HostKeyPrompt {
            host_port: host_port.to_string(),
            key_type: key_type.to_string(),
            fingerprint: actual_fp.to_string(),
            kind: "changed".to_string(),
            previous_fingerprint: Some(saved_fp.clone()),
        }),
        None => Err(HostKeyPrompt {
            host_port: host_port.to_string(),
            key_type: key_type.to_string(),
            fingerprint: actual_fp.to_string(),
            kind: "new".to_string(),
            previous_fingerprint: None,
        }),
    }
}

pub struct TofuHandler {
    host_port: String,
    trusted: Option<(String, String)>,
    accept_fp: Option<String>,
    pending_prompt: Arc<Mutex<Option<HostKeyPrompt>>>,
    accepted_key: Arc<Mutex<Option<(String, String)>>>,
}

impl client::Handler for TofuHandler {
    type Error = russh::Error;

    async fn check_server_key(
        &mut self,
        server_public_key: &PublicKeyOrCertificate,
    ) -> Result<bool, Self::Error> {
        let pk = server_public_key.public_key();
        let key_type = pk.algorithm().as_str().to_string();
        let actual_fp = pk.fingerprint(HashAlg::Sha256).to_string();
        match evaluate_host_key(
            &self.host_port,
            &key_type,
            &actual_fp,
            self.trusted.as_ref(),
            self.accept_fp.as_deref(),
        ) {
            Ok(newly_accepted) => {
                if newly_accepted {
                    if let Ok(mut g) = self.accepted_key.lock() {
                        *g = Some((key_type, actual_fp));
                    }
                }
                Ok(true)
            }
            Err(prompt) => {
                if let Ok(mut g) = self.pending_prompt.lock() {
                    *g = Some(prompt);
                }
                Ok(false)
            }
        }
    }
}

pub enum RawConnectOutcome {
    Connected {
        handle: client::Handle<TofuHandler>,
        /// 若用户本次显式信任了新/变更指纹，返回 `(key_type, fingerprint)` 供上层落库。
        newly_trusted: Option<(String, String)>,
    },
    HostKeyPrompt(HostKeyPrompt),
}

/// 建立已认证的 `russh` 连接句柄；若需要用户确认主机指纹，返回 `RawConnectOutcome::HostKeyPrompt`。
pub async fn connect_authenticated(
    item: &ServerItem,
    secret: &SecretPayload,
    trusted: Option<(String, String)>,
    accept_fp: Option<String>,
) -> Result<RawConnectOutcome, String> {
    let host_port = format!("{}:{}", item.host, item.port);
    let pending_prompt = Arc::new(Mutex::new(None));
    let accepted_key = Arc::new(Mutex::new(None));

    let config = Arc::new(client::Config {
        inactivity_timeout: Some(Duration::from_secs(3600)),
        keepalive_interval: Some(Duration::from_secs(25)),
        keepalive_max: 3,
        ..Default::default()
    });

    let handler = TofuHandler {
        host_port: host_port.clone(),
        trusted,
        accept_fp,
        pending_prompt: pending_prompt.clone(),
        accepted_key: accepted_key.clone(),
    };

    let connect_res = tokio::time::timeout(
        CONNECT_TIMEOUT,
        client::connect(config, (item.host.as_str(), item.port), handler),
    )
    .await;

    let mut handle = match connect_res {
        Ok(Ok(h)) => h,
        Ok(Err(e)) => {
            if let Some(prompt) = pending_prompt.lock().ok().and_then(|mut g| g.take()) {
                return Ok(RawConnectOutcome::HostKeyPrompt(prompt));
            }
            return Err(format!("SSH 连接失败（{host_port}）：{e}"));
        }
        Err(_) => {
            return Err(format!(
                "连接超时（{} 秒，{host_port}），请检查网络、防火墙或端口",
                CONNECT_TIMEOUT.as_secs()
            ));
        }
    };

    // 认证
    match item.auth_kind {
        ServerAuthKind::Password => {
            let pwd = secret
                .password
                .as_deref()
                .filter(|s| !s.is_empty())
                .ok_or_else(|| "尚未设置登录密码，请先编辑该服务器填写密码".to_string())?;
            let auth = handle
                .authenticate_password(item.username.as_str(), pwd)
                .await
                .map_err(|e| format!("密码认证失败：{e}"))?;
            if !auth.success() {
                return Err("用户名或密码不正确，认证被服务器拒绝".into());
            }
        }
        ServerAuthKind::KeyPath | ServerAuthKind::KeyEmbedded => {
            let passphrase = secret.passphrase.as_deref().filter(|s| !s.is_empty());
            let key_pair = if item.auth_kind == ServerAuthKind::KeyEmbedded {
                let pem = secret
                    .key_content
                    .as_deref()
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| "便携库中未保存私钥内容，请先编辑服务器导入或粘贴私钥".to_string())?;
                decode_secret_key(pem, passphrase).map_err(|e| format!("解析加密入库私钥失败（请检查私钥格式或口令）：{e}"))?
            } else {
                if item.key_path.trim().is_empty() {
                    return Err("未指定本机私钥文件路径".into());
                }
                load_secret_key(&item.key_path, passphrase)
                    .map_err(|e| format!("读取本机私钥文件失败（{}）：{e}", item.key_path))?
            };
            let rsa_hash = handle
                .best_supported_rsa_hash()
                .await
                .map_err(|e| format!("协商公钥哈希算法失败：{e}"))?
                .flatten();
            let key_with_alg = PrivateKeyWithHashAlg::new(Arc::new(key_pair), rsa_hash);
            let auth = handle
                .authenticate_publickey(item.username.as_str(), key_with_alg)
                .await
                .map_err(|e| format!("公钥认证失败：{e}"))?;
            if !auth.success() {
                return Err("公钥认证被服务器拒绝，请确认对应公钥已加入远端 authorized_keys".into());
            }
        }
    }

    let newly_trusted = accepted_key.lock().ok().and_then(|mut g| g.take());
    Ok(RawConnectOutcome::Connected { handle, newly_trusted })
}

/// 在已认证连接上开独立 exec Channel 执行只读短命令并获取 stdout，用于探测环境与 Linux 监控采集。
pub async fn run_exec_output(
    handle: &client::Handle<TofuHandler>,
    cmd: &str,
    timeout: Duration,
) -> Result<String, String> {
    let fut = async {
        let mut ch = handle
            .channel_open_session()
            .await
            .map_err(|e| format!("打开 SSH 执行通道失败：{e}"))?;
        ch.exec(true, cmd)
            .await
            .map_err(|e| format!("发送远程命令失败：{e}"))?;
        let mut out = Vec::new();
        while let Some(msg) = ch.wait().await {
            match msg {
                ChannelMsg::Data { data } => out.extend_from_slice(&data),
                ChannelMsg::Eof | ChannelMsg::Close => break,
                _ => {}
            }
        }
        Ok::<String, String>(String::from_utf8_lossy(&out).into_owned())
    };
    tokio::time::timeout(timeout, fut)
        .await
        .map_err(|_| "远程命令执行超时".to_string())?
}

/// 探测远端操作系统提示（linux / windows / unknown）及初始工作目录。
pub async fn probe_remote_env(handle: &client::Handle<TofuHandler>) -> (String, String) {
    if let Ok(out) = run_exec_output(handle, "uname -s 2>/dev/null; pwd 2>/dev/null", Duration::from_secs(4)).await {
        let lines: Vec<&str> = out.lines().map(str::trim).filter(|s| !s.is_empty()).collect();
        if let Some(first) = lines.first() {
            if first.eq_ignore_ascii_case("linux") || first.eq_ignore_ascii_case("darwin") {
                let cwd = lines
                    .get(1)
                    .filter(|p| p.starts_with('/'))
                    .map(|s| s.to_string())
                    .unwrap_or_else(|| "/".into());
                return ("linux".into(), cwd);
            }
        }
    }
    // 尝试探测 Windows OpenSSH
    if let Ok(out) = run_exec_output(handle, "ver", Duration::from_secs(3)).await {
        if out.to_ascii_lowercase().contains("windows") {
            return ("windows".into(), "/".into());
        }
    }
    ("unknown".into(), "/".into())
}

/// 轻量 TCP + SSH 协议 Banner 连通性测试（不消耗认证配额、快速反馈耗时与远端 OpenSSH 版本）。
pub async fn test_connectivity(host: &str, port: u16) -> ServerTestResult {
    let addr = format!("{host}:{port}");
    let start = Instant::now();
    let conn = tokio::time::timeout(TEST_TIMEOUT, TcpStream::connect(&addr)).await;
    let stream = match conn {
        Ok(Ok(s)) => s,
        Ok(Err(e)) => {
            return ServerTestResult {
                ok: false,
                latency_ms: None,
                banner: None,
                error: Some(format!("无法连接到 {addr}：{e}")),
            };
        }
        Err(_) => {
            return ServerTestResult {
                ok: false,
                latency_ms: None,
                banner: None,
                error: Some(format!("连接 {addr} 超时（{} 秒）", TEST_TIMEOUT.as_secs())),
            };
        }
    };
    let latency = start.elapsed().as_millis() as u64;
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    match tokio::time::timeout(Duration::from_secs(3), reader.read_line(&mut line)).await {
        Ok(Ok(n)) if n > 0 => {
            let banner = line.trim().to_string();
            if banner.starts_with("SSH-") {
                ServerTestResult {
                    ok: true,
                    latency_ms: Some(latency),
                    banner: Some(banner),
                    error: None,
                }
            } else {
                ServerTestResult {
                    ok: false,
                    latency_ms: Some(latency),
                    banner: Some(banner),
                    error: Some("端口可连通，但未返回标准 SSH 协议标识".into()),
                }
            }
        }
        _ => ServerTestResult {
            ok: false,
            latency_ms: Some(latency),
            banner: None,
            error: Some("TCP 已连上，但读取 SSH 协议握手响应超时".into()),
        },
    }
}

fn validate_ssh_token(field: &str, value: &str, forbid_at: bool) -> Result<String, String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Err(format!("{field}不能为空"));
    }
    if trimmed.starts_with('-') {
        return Err(format!("{field}不能以 '-' 开头"));
    }
    if trimmed.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err(format!("{field}不能包含空白或控制字符"));
    }
    if forbid_at && trimmed.contains('@') {
        return Err(format!("{field}不能包含 '@'"));
    }
    Ok(trimmed.to_string())
}

/// 清理传递给 Windows Terminal `--title` 的标题，避免 `;` 触发 wt 多命令解析。
pub fn sanitize_wt_title(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .filter(|c| !c.is_control() && *c != ';')
        .collect::<String>()
        .trim()
        .to_string();
    if cleaned.is_empty() {
        "SSH".to_string()
    } else {
        cleaned
    }
}

/// 构造调用外部 `ssh.exe` 的安全参数数组（严格校验输入并以 `--` 分隔选项与目标，不经过 shell 拼接）。
pub fn build_ssh_args(item: &ServerItem) -> Result<Vec<String>, String> {
    let user = validate_ssh_token("用户名", &item.username, true)?;
    let host = validate_ssh_token("主机地址", &item.host, true)?;
    let mut args = Vec::new();
    if item.port != 22 {
        args.push("-p".into());
        args.push(item.port.to_string());
    }
    if item.auth_kind == ServerAuthKind::KeyPath && !item.key_path.trim().is_empty() {
        let kp = item.key_path.trim();
        if kp.starts_with('-') || kp.chars().any(|c| c.is_control()) {
            return Err("私钥路径格式不合法".into());
        }
        args.push("-i".into());
        args.push(kp.to_string());
    }
    args.push("--".into());
    args.push(format!("{user}@{host}"));
    Ok(args)
}

/// 使用 Windows Terminal（优先）或新控制台窗口启动外部 `ssh.exe` 连接目标服务器。
pub fn open_external_wt(item: &ServerItem) -> Result<(), String> {
    use std::os::windows::process::CommandExt;

    let ssh_args = build_ssh_args(item)?;
    let ssh_exe = launcher::resolve_program("ssh.exe")
        .or_else(|_| launcher::resolve_program("ssh"))
        .map_err(|_| "未在本机检测到 OpenSSH 客户端（ssh.exe）".to_string())?;

    if let Ok(wt_exe) = launcher::resolve_program("wt.exe") {
        let mut cmd = Command::new(wt_exe);
        cmd.arg("--title")
            .arg(sanitize_wt_title(&item.name))
            .arg("--")
            .arg(&ssh_exe)
            .args(&ssh_args);
        cmd.spawn().map_err(|e| format!("启动 Windows Terminal 失败：{e}"))?;
        return Ok(());
    }

    Command::new(ssh_exe)
        .args(&ssh_args)
        .creation_flags(CREATE_NEW_CONSOLE)
        .spawn()
        .map_err(|e| format!("启动外部 SSH 终端失败：{e}"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::AsyncWriteExt;
    use tokio::net::TcpListener;

    #[test]
    fn host_key_tofu_evaluation_covers_all_cases() {
        // 首次连接 -> new
        let p = evaluate_host_key("1.2.3.4:22", "ssh-ed25519", "SHA256:AAA", None, None).unwrap_err();
        assert_eq!(p.kind, "new");
        assert!(p.previous_fingerprint.is_none());

        // 用户确认接受首次指纹 -> Ok(true)
        assert_eq!(
            evaluate_host_key("1.2.3.4:22", "ssh-ed25519", "SHA256:AAA", None, Some("SHA256:AAA")).unwrap(),
            true
        );

        // 已信任且匹配 -> Ok(false)（无需重复写库）
        let saved = ("ssh-ed25519".to_string(), "SHA256:AAA".to_string());
        assert_eq!(
            evaluate_host_key("1.2.3.4:22", "ssh-ed25519", "SHA256:AAA", Some(&saved), None).unwrap(),
            false
        );

        // 已信任但指纹变更 -> changed 强警告
        let chg = evaluate_host_key("1.2.3.4:22", "ssh-ed25519", "SHA256:BBB", Some(&saved), None).unwrap_err();
        assert_eq!(chg.kind, "changed");
        assert_eq!(chg.previous_fingerprint.as_deref(), Some("SHA256:AAA"));
        assert_eq!(chg.fingerprint, "SHA256:BBB");

        // 显式确认新指纹 -> Ok(true)
        assert_eq!(
            evaluate_host_key("1.2.3.4:22", "ssh-ed25519", "SHA256:BBB", Some(&saved), Some("SHA256:BBB")).unwrap(),
            true
        );
    }

    #[test]
    fn build_ssh_args_handles_port_and_key_path() {
        let item = ServerItem {
            id: 1,
            name: "gpu".into(),
            group_name: "".into(),
            host: "192.168.1.5".into(),
            port: 2222,
            username: "ubuntu".into(),
            auth_kind: ServerAuthKind::KeyPath,
            key_path: r"C:\Users\demo\.ssh\id_ed25519".into(),
            has_secret: false,
            tags: vec![],
            notes: "".into(),
            created_at: "".into(),
            last_connected_at: None,
        };
        assert_eq!(
            build_ssh_args(&item).unwrap(),
            vec!["-p", "2222", "-i", r"C:\Users\demo\.ssh\id_ed25519", "--", "ubuntu@192.168.1.5"]
        );

        let mut bad = item.clone();
        bad.host = "-oProxyCommand=calc".into();
        assert!(build_ssh_args(&bad).is_err());

        let mut bad_user = item.clone();
        bad_user.username = "-oBad".into();
        assert!(build_ssh_args(&bad_user).is_err());

        assert_eq!(sanitize_wt_title("prod; new-tab cmd.exe"), "prod new-tab cmd.exe");
        assert_eq!(sanitize_wt_title(";;;"), "SSH");
    }

    #[tokio::test]
    async fn connectivity_test_reads_ssh_banner_from_local_mock() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            if let Ok((mut sock, _)) = listener.accept().await {
                let _ = sock.write_all(b"SSH-2.0-OpenSSH_9.6p1 Ubuntu\r\n").await;
            }
        });

        let res = test_connectivity("127.0.0.1", port).await;
        assert!(res.ok);
        assert_eq!(res.banner.as_deref(), Some("SSH-2.0-OpenSSH_9.6p1 Ubuntu"));
        assert!(res.latency_ms.is_some());
    }
}
