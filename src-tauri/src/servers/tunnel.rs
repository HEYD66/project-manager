//! 基于 `russh` `direct-tcpip` 的本地端口转发引擎：本机 `127.0.0.1:<local_port>` 经现有 SSH 会话转发到服务器目标端口。

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use russh::client;
use tokio::io::copy_bidirectional;
use tokio::net::TcpListener;
use tokio::sync::watch;

use super::ssh::TofuHandler;

pub struct RunningTunnel {
    pub server_id: i64,
    pub session_id: String,
    pub bound_port: u16,
    pub active_conns: Arc<AtomicUsize>,
    pub last_error: Arc<Mutex<Option<String>>>,
    shutdown_tx: watch::Sender<bool>,
}

impl RunningTunnel {
    pub fn stop(&self) {
        let _ = self.shutdown_tx.send(true);
    }

    pub fn snapshot(&self) -> (u16, usize, Option<String>) {
        let conns = self.active_conns.load(Ordering::SeqCst);
        let err = self.last_error.lock().ok().and_then(|g| g.clone());
        (self.bound_port, conns, err)
    }
}

/// 校验目标主机和端口合法性。
pub fn validate_tunnel_target(remote_host: &str, remote_port: u16) -> Result<String, String> {
    let h = remote_host.trim();
    if h.is_empty() {
        return Err("请填写远程目标主机（通常为 127.0.0.1）".into());
    }
    if h.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("远程目标主机格式无效".into());
    }
    if remote_port == 0 {
        return Err("远程端口必须为 1–65535".into());
    }
    Ok(h.to_string())
}

/// 绑定仅本机可访问的回环端口（`127.0.0.1:<local_port>`；传 0 自动分配空闲端口）。
pub async fn bind_loopback(local_port: u16) -> Result<(TcpListener, u16), String> {
    let listener = TcpListener::bind(("127.0.0.1", local_port)).await.map_err(|e| {
        if local_port == 0 {
            format!("分配本机临时端口失败：{e}")
        } else {
            format!("本机端口 {local_port} 已被其他程序占用或无权监听（{e}），请更换本地端口或设为 0 自动分配")
        }
    })?;
    let bound = listener
        .local_addr()
        .map_err(|e| format!("读取已绑定本地端口失败：{e}"))?
        .port();
    Ok((listener, bound))
}

/// 在已连接的 `russh` 会话上启动一条本地端口转发隧道。
pub async fn start_local_forward(
    server_id: i64,
    session_id: String,
    handle: Arc<client::Handle<TofuHandler>>,
    local_port: u16,
    remote_host: String,
    remote_port: u16,
) -> Result<Arc<RunningTunnel>, String> {
    let remote_host = validate_tunnel_target(&remote_host, remote_port)?;
    let (listener, bound_port) = bind_loopback(local_port).await?;

    let active_conns = Arc::new(AtomicUsize::new(0));
    let last_error = Arc::new(Mutex::new(None));
    let (shutdown_tx, mut shutdown_rx) = watch::channel(false);

    let running = Arc::new(RunningTunnel {
        server_id,
        session_id,
        bound_port,
        active_conns: active_conns.clone(),
        last_error: last_error.clone(),
        shutdown_tx,
    });

    tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = shutdown_rx.changed() => {
                    if *shutdown_rx.borrow() {
                        break;
                    }
                }
                accepted = listener.accept() => {
                    let (mut local_tcp, peer) = match accepted {
                        Ok(pair) => pair,
                        Err(e) => {
                            if let Ok(mut g) = last_error.lock() {
                                *g = Some(format!("本地监听异常：{e}"));
                            }
                            break;
                        }
                    };
                    let _ = local_tcp.set_nodelay(true);
                    let h = handle.clone();
                    let r_host = remote_host.clone();
                    let conns = active_conns.clone();
                    let err_slot = last_error.clone();
                    let mut conn_shutdown = shutdown_rx.clone();

                    tokio::spawn(async move {
                        conns.fetch_add(1, Ordering::SeqCst);
                        let res = h
                            .channel_open_direct_tcpip(
                                r_host.clone(),
                                remote_port as u32,
                                peer.ip().to_string(),
                                peer.port() as u32,
                            )
                            .await;
                        match res {
                            Ok(channel) => {
                                if let Ok(mut g) = err_slot.lock() {
                                    *g = None;
                                }
                                let mut ssh_stream = channel.into_stream();
                                tokio::select! {
                                    _ = copy_bidirectional(&mut local_tcp, &mut ssh_stream) => {}
                                    _ = conn_shutdown.changed() => {}
                                }
                            }
                            Err(e) => {
                                if let Ok(mut g) = err_slot.lock() {
                                    *g = Some(format!("远端 {r_host}:{remote_port} 拒绝连接或不可达：{e}"));
                                }
                            }
                        }
                        conns.fetch_sub(1, Ordering::SeqCst);
                    });
                }
            }
        }
    });

    Ok(running)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_tunnel_target_host_and_port() {
        assert_eq!(validate_tunnel_target(" 127.0.0.1 ", 8080).unwrap(), "127.0.0.1");
        assert!(validate_tunnel_target("", 8080).is_err());
        assert!(validate_tunnel_target("bad host", 8080).is_err());
        assert!(validate_tunnel_target("127.0.0.1", 0).is_err());
    }

    #[tokio::test]
    async fn loopback_bind_supports_auto_port_conflict_and_release() {
        // 自动分配空闲端口
        let (l1, port) = bind_loopback(0).await.unwrap();
        assert!(port > 0);

        // 占用同一端口应明确报中文冲突错误
        let err = bind_loopback(port).await.unwrap_err();
        assert!(err.contains("占用"));

        // 释放后可重新绑定
        drop(l1);
        let (_l2, port2) = bind_loopback(port).await.unwrap();
        assert_eq!(port2, port);
    }
}
