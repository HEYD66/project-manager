//! 基于 `russh-sftp` 4.0 的远程文件管理：列目录、新建、重命名、安全删除、chmod、带进度取消的流式上传/下载、5 MB 文本读写。

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use chrono::{DateTime, Local};
use russh_sftp::client::SftpSession;
use russh_sftp::protocol::{FileAttributes, OpenFlags};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use super::{RemoteTextFile, SftpEntry, SftpListing, SftpTransferProgress, MAX_REMOTE_TEXT_BYTES};

const IO_CHUNK: usize = 64 * 1024;
const MAX_DELETE_DEPTH: usize = 32;

/// 规范化 POSIX 远程路径（去掉 `.`、`..` 与冗余斜杠，根目录保持 `/`）。
pub fn normalize_remote_path(raw: &str) -> String {
    let mut stack: Vec<&str> = Vec::new();
    let replaced = raw.replace('\\', "/");
    for part in replaced.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                stack.pop();
            }
            seg => stack.push(seg),
        }
    }
    if stack.is_empty() {
        "/".to_string()
    } else {
        format!("/{}", stack.join("/"))
    }
}

pub fn join_remote_path(dir: &str, name: &str) -> String {
    let base = normalize_remote_path(dir);
    let clean = name.trim_matches('/');
    if clean.is_empty() {
        base
    } else if base == "/" {
        format!("/{clean}")
    } else {
        format!("{base}/{clean}")
    }
}

/// 将 Unix 权限位格式化为标准 10 字符权限串（如 `drwxr-xr-x` / `-rw-r--r--`）。
pub fn format_unix_mode(is_dir: bool, is_symlink: bool, mode: u32) -> String {
    let lead = if is_symlink {
        'l'
    } else if is_dir {
        'd'
    } else {
        '-'
    };
    let mut out = String::with_capacity(10);
    out.push(lead);
    let chars = ['r', 'w', 'x', 'r', 'w', 'x', 'r', 'w', 'x'];
    for (i, ch) in chars.iter().enumerate() {
        let bit = 1u32 << (8 - i);
        out.push(if mode & bit != 0 { *ch } else { '-' });
    }
    out
}

/// 启发式检测二进制文件：前 8 KB 内出现 NUL 字节，或非空白控制字符占比超过 15% 判为二进制。
pub fn looks_binary(bytes: &[u8]) -> bool {
    let sample = &bytes[..bytes.len().min(8192)];
    if sample.is_empty() {
        return false;
    }
    if sample.contains(&0) {
        return true;
    }
    let ctrl = sample
        .iter()
        .filter(|&&b| b < 0x09 || (b > 0x0D && b < 0x20))
        .count();
    ctrl * 100 > sample.len() * 15
}

/// 校验新文件名或目录名不包含路径分隔符与穿越字符。
pub fn validate_leaf_name(name: &str) -> Result<&str, String> {
    let trimmed = name.trim();
    if trimmed.is_empty() || trimmed == "." || trimmed == ".." {
        return Err("名称无效".into());
    }
    if trimmed.contains('/') || trimmed.contains('\\') || trimmed.contains('\0') {
        return Err("名称中不能包含斜杠或空字符".into());
    }
    Ok(trimmed)
}

fn format_mtime(mtime: Option<u32>) -> Option<String> {
    let ts = mtime? as i64;
    let dt = DateTime::from_timestamp(ts, 0)?;
    Some(dt.with_timezone(&Local).to_rfc3339_opts(chrono::SecondsFormat::Secs, false))
}

pub async fn list_dir(sftp: &SftpSession, path: &str, show_hidden: bool) -> Result<SftpListing, String> {
    let req = if path.trim().is_empty() { "." } else { path.trim() };
    let cwd = sftp
        .canonicalize(req)
        .await
        .map(|s| normalize_remote_path(&s))
        .unwrap_or_else(|_| normalize_remote_path(req));

    let rd = sftp
        .read_dir(cwd.clone())
        .await
        .map_err(|e| format!("读取远程目录 {cwd} 失败：{e}"))?;

    let mut entries = Vec::new();
    for entry in rd {
        let name = entry.file_name();
        if !show_hidden && name.starts_with('.') {
            continue;
        }
        let meta = entry.metadata();
        let ft = entry.file_type();
        let is_symlink = ft.is_symlink();
        let is_dir = ft.is_dir();
        let mode = meta.permissions.unwrap_or(if is_dir { 0o755 } else { 0o644 }) & 0o777;
        let owner = meta
            .user
            .clone()
            .or_else(|| meta.uid.map(|u| u.to_string()))
            .unwrap_or_else(|| "—".into());
        entries.push(SftpEntry {
            path: join_remote_path(&cwd, &name),
            name,
            is_dir,
            is_symlink,
            size: if is_dir { 0 } else { meta.size.unwrap_or(0) },
            mode,
            perm_text: format_unix_mode(is_dir, is_symlink, mode),
            owner,
            modified_at: format_mtime(meta.mtime),
        });
    }

    entries.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });

    Ok(SftpListing { cwd, entries })
}

pub async fn mkdir(sftp: &SftpSession, dir_path: &str) -> Result<(), String> {
    let np = normalize_remote_path(dir_path);
    if np == "/" {
        return Err("无效的目录路径".into());
    }
    sftp.create_dir(np.clone())
        .await
        .map_err(|e| format!("新建远程目录 {np} 失败：{e}"))
}

pub async fn create_file(sftp: &SftpSession, file_path: &str) -> Result<(), String> {
    let np = normalize_remote_path(file_path);
    if np == "/" {
        return Err("无效的文件路径".into());
    }
    let mut f = sftp
        .open_with_flags(
            np.clone(),
            OpenFlags::CREATE | OpenFlags::EXCLUDE | OpenFlags::WRITE,
        )
        .await
        .map_err(|e| format!("新建远程文件 {np} 失败：{e}"))?;
    let _ = f.flush().await;
    Ok(())
}

pub async fn rename_entry(sftp: &SftpSession, old_path: &str, new_path: &str) -> Result<(), String> {
    let old_n = normalize_remote_path(old_path);
    let new_n = normalize_remote_path(new_path);
    if old_n == "/" || new_n == "/" {
        return Err("不能重命名根目录".into());
    }
    sftp.rename(old_n.clone(), new_n.clone())
        .await
        .map_err(|e| format!("重命名 {old_n} → {new_n} 失败：{e}"))
}

/// 删除远程文件或目录（禁止删除 `/`；始终以 `symlink_metadata` 判定真实类型，绝不跟随符号链接递归删除）。
pub async fn delete_entry(sftp: &SftpSession, path: &str, _is_dir_hint: bool) -> Result<(), String> {
    let np = normalize_remote_path(path);
    if np == "/" {
        return Err("安全拦截：禁止删除根目录 /".into());
    }
    let meta = sftp
        .symlink_metadata(np.clone())
        .await
        .map_err(|e| format!("读取远程条目属性 {np} 失败：{e}"))?;
    let ft = meta.file_type();
    if ft.is_symlink() || !ft.is_dir() {
        return sftp
            .remove_file(np.clone())
            .await
            .map_err(|e| format!("删除远程文件 {np} 失败：{e}"));
    }
    delete_dir_recursive(sftp, np, 0).await
}

fn delete_dir_recursive<'a>(
    sftp: &'a SftpSession,
    dir: String,
    depth: usize,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), String>> + Send + 'a>> {
    Box::pin(async move {
        if depth > MAX_DELETE_DEPTH {
            return Err(format!("目录层级超过 {MAX_DELETE_DEPTH} 层，为防止异常递归已中止删除"));
        }
        let rd = sftp
            .read_dir(dir.clone())
            .await
            .map_err(|e| format!("读取待删除目录 {dir} 失败：{e}"))?;
        for entry in rd {
            let name = entry.file_name();
            let child = join_remote_path(&dir, &name);
            let ft = entry.file_type();
            if ft.is_dir() && !ft.is_symlink() {
                delete_dir_recursive(sftp, child, depth + 1).await?;
            } else {
                sftp.remove_file(child.clone())
                    .await
                    .map_err(|e| format!("删除 {child} 失败：{e}"))?;
            }
        }
        sftp.remove_dir(dir.clone())
            .await
            .map_err(|e| format!("删除目录 {dir} 失败：{e}"))
    })
}

pub async fn chmod_entry(sftp: &SftpSession, path: &str, mode: u32) -> Result<(), String> {
    let np = normalize_remote_path(path);
    let mut attrs = FileAttributes::empty();
    attrs.permissions = Some(mode & 0o777);
    sftp.set_metadata(np.clone(), attrs)
        .await
        .map_err(|e| format!("修改 {np} 权限失败：{e}"))
}

pub async fn upload_files<F>(
    sftp: &SftpSession,
    transfer_id: String,
    local_paths: &[String],
    remote_dir: &str,
    cancel: Arc<AtomicBool>,
    on_progress: F,
) -> Result<(), String>
where
    F: Fn(SftpTransferProgress) + Send + Sync,
{
    let base = normalize_remote_path(remote_dir);
    for lp in local_paths {
        let local = Path::new(lp);
        let meta = tokio::fs::metadata(local)
            .await
            .map_err(|e| format!("无法读取本地文件 {lp}：{e}"))?;
        if meta.is_dir() {
            return Err(format!("暂不支持直接上传文件夹（{}），请打包后上传或选择文件", lp));
        }
        let file_name = local
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| format!("无法识别文件名：{lp}"))?
            .to_string();
        validate_leaf_name(&file_name)?;
        let total = meta.len();
        let remote_dst = join_remote_path(&base, &file_name);

        let mut src = tokio::fs::File::open(local)
            .await
            .map_err(|e| format!("打开本地文件 {lp} 失败：{e}"))?;
        let mut dst = sftp
            .open_with_flags(
                remote_dst.clone(),
                OpenFlags::CREATE | OpenFlags::TRUNCATE | OpenFlags::WRITE,
            )
            .await
            .map_err(|e| format!("创建远程文件 {remote_dst} 失败：{e}"))?;

        let mut buf = vec![0u8; IO_CHUNK];
        let mut done: u64 = 0;
        let mut last_emit: u64 = 0;

        loop {
            if cancel.load(Ordering::SeqCst) {
                drop(dst);
                let _ = sftp.remove_file(remote_dst).await;
                on_progress(SftpTransferProgress {
                    transfer_id: transfer_id.clone(),
                    direction: "upload".into(),
                    file_name,
                    bytes_done: done,
                    bytes_total: total,
                    done: true,
                    error: Some("已取消上传".into()),
                });
                return Err("已取消上传".into());
            }
            let n = src
                .read(&mut buf)
                .await
                .map_err(|e| format!("读取本地文件失败：{e}"))?;
            if n == 0 {
                break;
            }
            dst.write_all(&buf[..n])
                .await
                .map_err(|e| format!("写入远程文件失败：{e}"))?;
            done += n as u64;
            if done == total || done.saturating_sub(last_emit) >= 128 * 1024 {
                last_emit = done;
                on_progress(SftpTransferProgress {
                    transfer_id: transfer_id.clone(),
                    direction: "upload".into(),
                    file_name: file_name.clone(),
                    bytes_done: done,
                    bytes_total: total,
                    done: false,
                    error: None,
                });
            }
        }
        dst.flush().await.map_err(|e| format!("刷盘远程文件失败：{e}"))?;
        on_progress(SftpTransferProgress {
            transfer_id: transfer_id.clone(),
            direction: "upload".into(),
            file_name,
            bytes_done: total,
            bytes_total: total,
            done: true,
            error: None,
        });
    }
    Ok(())
}

pub async fn download_file<F>(
    sftp: &SftpSession,
    transfer_id: String,
    remote_path: &str,
    local_dir: &str,
    cancel: Arc<AtomicBool>,
    on_progress: F,
) -> Result<PathBuf, String>
where
    F: Fn(SftpTransferProgress) + Send + Sync,
{
    let np = normalize_remote_path(remote_path);
    let file_name = np
        .rsplit('/')
        .next()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| format!("无效的远程文件路径：{np}"))?
        .to_string();
    validate_leaf_name(&file_name)?;

    let meta = sftp
        .metadata(np.clone())
        .await
        .map_err(|e| format!("读取远程文件属性失败：{e}"))?;
    let total = meta.size.unwrap_or(0);

    let dst_dir = Path::new(local_dir);
    if !dst_dir.is_dir() {
        return Err(format!("本地保存目录不存在：{local_dir}"));
    }
    let final_path = dst_dir.join(&file_name);
    let tmp_path = dst_dir.join(format!(".{file_name}.pm-part"));

    let mut src = sftp
        .open_with_flags(np.clone(), OpenFlags::READ)
        .await
        .map_err(|e| format!("打开远程文件 {np} 失败：{e}"))?;
    let mut dst = tokio::fs::File::create(&tmp_path)
        .await
        .map_err(|e| format!("创建本地文件失败：{e}"))?;

    let mut buf = vec![0u8; IO_CHUNK];
    let mut done: u64 = 0;
    let mut last_emit: u64 = 0;

    let copy_res: Result<(), String> = async {
        loop {
            if cancel.load(Ordering::SeqCst) {
                on_progress(SftpTransferProgress {
                    transfer_id: transfer_id.clone(),
                    direction: "download".into(),
                    file_name: file_name.clone(),
                    bytes_done: done,
                    bytes_total: total,
                    done: true,
                    error: Some("已取消下载".into()),
                });
                return Err("已取消下载".into());
            }
            let n = src
                .read(&mut buf)
                .await
                .map_err(|e| format!("读取远程文件失败：{e}"))?;
            if n == 0 {
                break;
            }
            dst.write_all(&buf[..n])
                .await
                .map_err(|e| format!("写入本地文件失败：{e}"))?;
            done += n as u64;
            if done == total || done.saturating_sub(last_emit) >= 128 * 1024 {
                last_emit = done;
                on_progress(SftpTransferProgress {
                    transfer_id: transfer_id.clone(),
                    direction: "download".into(),
                    file_name: file_name.clone(),
                    bytes_done: done,
                    bytes_total: total.max(done),
                    done: false,
                    error: None,
                });
            }
        }
        dst.flush().await.map_err(|e| format!("保存本地文件失败：{e}"))?;
        Ok(())
    }
    .await;

    drop(dst);
    if let Err(e) = copy_res {
        let _ = tokio::fs::remove_file(&tmp_path).await;
        return Err(e);
    }
    if let Err(e) = tokio::fs::rename(&tmp_path, &final_path).await {
        let _ = tokio::fs::remove_file(&tmp_path).await;
        return Err(format!("完成下载重命名失败：{e}"));
    }

    on_progress(SftpTransferProgress {
        transfer_id,
        direction: "download".into(),
        file_name,
        bytes_done: done,
        bytes_total: total.max(done),
        done: true,
        error: None,
    });
    Ok(final_path)
}

pub async fn read_text_file(sftp: &SftpSession, path: &str) -> Result<RemoteTextFile, String> {
    let np = normalize_remote_path(path);
    let meta = sftp
        .metadata(np.clone())
        .await
        .map_err(|e| format!("读取远程文件属性失败：{e}"))?;
    if let Some(sz) = meta.size {
        if sz as usize > MAX_REMOTE_TEXT_BYTES {
            return Err(format!(
                "BINARY_OR_TOO_LARGE:文件大小为 {:.1} MB，超过 5 MB 在线编辑上限，请先下载到本地查看。",
                sz as f64 / (1024.0 * 1024.0)
            ));
        }
    }
    let mut f = sftp
        .open_with_flags(np.clone(), OpenFlags::READ)
        .await
        .map_err(|e| format!("打开远程文件 {np} 失败：{e}"))?;
    let mut data = Vec::new();
    let mut chunk = [0u8; 32 * 1024];
    loop {
        let n = f
            .read(&mut chunk)
            .await
            .map_err(|e| format!("读取远程文件失败：{e}"))?;
        if n == 0 {
            break;
        }
        data.extend_from_slice(&chunk[..n]);
        if data.len() > MAX_REMOTE_TEXT_BYTES {
            return Err(
                "BINARY_OR_TOO_LARGE:文件超过 5 MB 在线编辑上限，请先下载到本地查看。".into(),
            );
        }
    }
    if looks_binary(&data) {
        return Err(
            "BINARY_OR_TOO_LARGE:检测到该文件为二进制内容，无法在内置编辑器中打开，请先下载到本地查看。".into(),
        );
    }
    let content = String::from_utf8(data.clone())
        .unwrap_or_else(|_| String::from_utf8_lossy(&data).into_owned());
    Ok(RemoteTextFile {
        path: np,
        size: data.len(),
        content,
        encoding: "utf-8".into(),
        readonly: false,
    })
}

pub async fn write_text_file(sftp: &SftpSession, path: &str, content: &str) -> Result<usize, String> {
    let np = normalize_remote_path(path);
    let bytes = content.as_bytes();
    if bytes.len() > MAX_REMOTE_TEXT_BYTES {
        return Err("文件内容超过 5 MB 上限，无法保存".into());
    }
    let mut f = sftp
        .open_with_flags(
            np.clone(),
            OpenFlags::CREATE | OpenFlags::TRUNCATE | OpenFlags::WRITE,
        )
        .await
        .map_err(|e| format!("打开远程文件 {np} 写入失败：{e}"))?;
    f.write_all(bytes)
        .await
        .map_err(|e| format!("写入远程文件 {np} 失败：{e}"))?;
    f.flush()
        .await
        .map_err(|e| format!("刷新远程文件 {np} 失败：{e}"))?;
    Ok(bytes.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_and_join_remote_paths() {
        assert_eq!(normalize_remote_path(""), "/");
        assert_eq!(normalize_remote_path("///etc/./nginx/../nginx/nginx.conf/"), "/etc/nginx/nginx.conf");
        assert_eq!(normalize_remote_path("/../../root"), "/root");
        assert_eq!(join_remote_path("/", "etc"), "/etc");
        assert_eq!(join_remote_path("/etc/nginx/", "nginx.conf"), "/etc/nginx/nginx.conf");
    }

    #[test]
    fn unix_mode_formatting_and_binary_detection() {
        assert_eq!(format_unix_mode(true, false, 0o755), "drwxr-xr-x");
        assert_eq!(format_unix_mode(false, false, 0o600), "-rw-------");
        assert_eq!(format_unix_mode(false, true, 0o777), "lrwxrwxrwx");

        assert!(!looks_binary("server:\n  port: 8080\n# 中文配置\n".as_bytes()));
        assert!(looks_binary(&[0x7F, b'E', b'L', b'F', 0x00, 0x02]));
    }

    #[test]
    fn leaf_name_rejects_traversal() {
        assert!(validate_leaf_name("nginx.conf").is_ok());
        assert!(validate_leaf_name("..").is_err());
        assert!(validate_leaf_name("a/b").is_err());
        assert!(validate_leaf_name("a\\b").is_err());
        assert!(validate_leaf_name("  ").is_err());
    }
}
