//! Linux 轻量级运行状态采集：复用现有 SSH 会话通过只读 `/proc` 与 POSIX `df -Pk` 采集 CPU、内存、磁盘、负载与运行时长。

use std::time::Duration;

use crate::util::now;

use super::ssh::run_exec_output;
use super::terminal::ActiveSession;
use super::ServerMetrics;

const METRICS_CMD: &str = "sh -c 'head -n 1 /proc/stat; echo \"---MEM---\"; grep -E \"^(MemTotal|MemAvailable|MemFree|Buffers|Cached):\" /proc/meminfo; echo \"---LOAD---\"; cat /proc/loadavg; echo \"---UP---\"; cat /proc/uptime; echo \"---DF---\"; df -Pk / | tail -n 1; echo \"---OS---\"; grep -E \"^PRETTY_NAME=\" /etc/os-release 2>/dev/null | head -n 1'";

fn unsupported(reason: impl Into<String>, os_name: Option<String>) -> ServerMetrics {
    ServerMetrics {
        supported: false,
        reason: Some(reason.into()),
        os_name,
        uptime_sec: None,
        cpu_percent: 0.0,
        load_avg: None,
        mem_used_bytes: 0,
        mem_total_bytes: 0,
        disk_used_bytes: 0,
        disk_total_bytes: 0,
        disk_mount: "/".into(),
        sampled_at: now(),
    }
}

/// 解析 `/proc/stat` 第一行 `cpu ...` 返回 `(idle_jiffies, total_jiffies)`。
fn parse_cpu_line(line: &str) -> Option<(u64, u64)> {
    let mut parts = line.split_whitespace();
    if parts.next()? != "cpu" {
        return None;
    }
    let vals: Vec<u64> = parts.filter_map(|p| p.parse::<u64>().ok()).collect();
    if vals.len() < 4 {
        return None;
    }
    let idle = vals[3].saturating_add(*vals.get(4).unwrap_or(&0));
    let total: u64 = vals.iter().copied().sum();
    Some((idle, total))
}

fn parse_meminfo_kb(block: &str) -> Option<(u64, u64)> {
    let mut total = None;
    let mut avail = None;
    let mut free = 0u64;
    let mut buffers = 0u64;
    let mut cached = 0u64;
    for line in block.lines() {
        let mut parts = line.split_whitespace();
        let key = parts.next().unwrap_or("");
        let val = parts.next().and_then(|v| v.parse::<u64>().ok()).unwrap_or(0);
        match key {
            "MemTotal:" => total = Some(val),
            "MemAvailable:" => avail = Some(val),
            "MemFree:" => free = val,
            "Buffers:" => buffers = val,
            "Cached:" => cached = val,
            _ => {}
        }
    }
    let total_kb = total?;
    if total_kb == 0 {
        return None;
    }
    let avail_kb = avail.unwrap_or_else(|| free.saturating_add(buffers).saturating_add(cached));
    let used_kb = total_kb.saturating_sub(avail_kb.min(total_kb));
    Some((used_kb * 1024, total_kb * 1024))
}

fn parse_loadavg(block: &str) -> Option<[f64; 3]> {
    let mut parts = block.split_whitespace();
    let a = parts.next()?.parse::<f64>().ok()?;
    let b = parts.next()?.parse::<f64>().ok()?;
    let c = parts.next()?.parse::<f64>().ok()?;
    Some([a, b, c])
}

fn parse_uptime(block: &str) -> Option<u64> {
    let first = block.split_whitespace().next()?;
    let secs = first.parse::<f64>().ok()?;
    if secs.is_finite() && secs >= 0.0 {
        Some(secs as u64)
    } else {
        None
    }
}

fn parse_df_pk(block: &str) -> Option<(u64, u64, String)> {
    let line = block.lines().map(str::trim).find(|l| !l.is_empty())?;
    let cols: Vec<&str> = line.split_whitespace().collect();
    if cols.len() < 6 {
        return None;
    }
    let total_kb = cols[1].parse::<u64>().ok()?;
    let used_kb = cols[2].parse::<u64>().ok()?;
    let mount = cols[5].to_string();
    Some((used_kb * 1024, total_kb * 1024, mount))
}

fn parse_os_name(block: &str) -> Option<String> {
    let line = block.lines().find(|l| l.starts_with("PRETTY_NAME="))?;
    let val = line.trim_start_matches("PRETTY_NAME=").trim().trim_matches('"');
    if val.is_empty() {
        None
    } else {
        Some(val.to_string())
    }
}

/// 纯解析函数：将单次采集输出解析为 `ServerMetrics`，并结合 `prev_cpu` 计算 CPU 差值占比。
pub fn parse_linux_metrics(raw: &str, prev_cpu: &mut Option<(u64, u64)>) -> Option<ServerMetrics> {
    let split_section = |tag: &str| -> (&str, &str) {
        if let Some((a, b)) = raw.split_once(tag) {
            (a, b)
        } else {
            ("", "")
        }
    };
    let (cpu_part, rest) = split_section("---MEM---");
    if rest.is_empty() {
        return None;
    }
    let (mem_part, rest) = rest.split_once("---LOAD---")?;
    let (load_part, rest) = rest.split_once("---UP---")?;
    let (up_part, rest) = rest.split_once("---DF---")?;
    let (df_part, os_part) = rest.split_once("---OS---").unwrap_or((rest, ""));

    let cpu_cur = cpu_part.lines().find_map(parse_cpu_line)?;
    let cpu_percent = match *prev_cpu {
        Some((prev_idle, prev_total)) if cpu_cur.1 > prev_total => {
            let d_total = cpu_cur.1 - prev_total;
            let d_idle = cpu_cur.0.saturating_sub(prev_idle);
            let busy = d_total.saturating_sub(d_idle) as f64;
            ((busy / d_total as f64) * 100.0).clamp(0.0, 100.0)
        }
        _ if cpu_cur.1 > 0 => {
            let busy = cpu_cur.1.saturating_sub(cpu_cur.0) as f64;
            ((busy / cpu_cur.1 as f64) * 100.0).clamp(0.0, 100.0)
        }
        _ => 0.0,
    };
    *prev_cpu = Some(cpu_cur);

    let (mem_used, mem_total) = parse_meminfo_kb(mem_part)?;
    let (disk_used, disk_total, disk_mount) = parse_df_pk(df_part).unwrap_or((0, 0, "/".into()));

    Some(ServerMetrics {
        supported: true,
        reason: None,
        os_name: parse_os_name(os_part),
        uptime_sec: parse_uptime(up_part),
        cpu_percent: (cpu_percent * 10.0).round() / 10.0,
        load_avg: parse_loadavg(load_part),
        mem_used_bytes: mem_used,
        mem_total_bytes: mem_total,
        disk_used_bytes: disk_used,
        disk_total_bytes: disk_total,
        disk_mount,
        sampled_at: now(),
    })
}

pub async fn poll_session_metrics(session: &ActiveSession) -> ServerMetrics {
    if session.os_hint == "windows" {
        return unsupported(
            "Windows OpenSSH 节点暂不支持 Linux /proc 状态采集，终端与 SFTP 正常可用",
            Some("Windows / OpenSSH".into()),
        );
    }
    let Ok(out) = run_exec_output(&session.handle, METRICS_CMD, Duration::from_secs(4)).await else {
        return unsupported("暂时无法采集系统状态（命令执行超时或连接忙）", None);
    };
    let mut prev = session.prev_cpu.lock().ok().and_then(|g| *g);
    match parse_linux_metrics(&out, &mut prev) {
        Some(metrics) => {
            if let Ok(mut g) = session.prev_cpu.lock() {
                *g = prev;
            }
            metrics
        }
        None => unsupported("当前主机系统暂不支持标准 Linux /proc 状态采集", None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_UBUNTU_1: &str = "\
cpu  1000 0 500 8500 0 0 0 0 0 0
---MEM---
MemTotal:       16384000 kB
MemFree:         2000000 kB
MemAvailable:    9216000 kB
Buffers:          500000 kB
Cached:          6500000 kB
---LOAD---
0.42 0.38 0.35 1/256 1234
---UP---
123456.78 240000.12
---DF---
/dev/vda2 100000000 45000000 50000000 48% /
---OS---
PRETTY_NAME=\"Ubuntu 24.04.1 LTS\"
";

    const SAMPLE_UBUNTU_2: &str = "\
cpu  1300 0 600 9100 0 0 0 0 0 0
---MEM---
MemTotal:       16384000 kB
MemFree:         2000000 kB
Buffers:          500000 kB
Cached:          5500000 kB
---LOAD---
0.55 0.40 0.36 2/256 1235
---UP---
123459.78 240000.12
---DF---
/dev/vda2 100000000 45000000 50000000 48% /
---OS---
PRETTY_NAME=\"Alpine Linux v3.20\"
";

    #[test]
    fn parses_linux_metrics_and_computes_cpu_delta() {
        let mut prev = None;
        let m1 = parse_linux_metrics(SAMPLE_UBUNTU_1, &mut prev).unwrap();
        assert!(m1.supported);
        assert_eq!(m1.cpu_percent, 15.0);
        assert_eq!(m1.os_name.as_deref(), Some("Ubuntu 24.04.1 LTS"));
        assert_eq!(m1.uptime_sec, Some(123456));
        assert_eq!(m1.load_avg, Some([0.42, 0.38, 0.35]));
        assert_eq!(m1.mem_total_bytes, 16384000 * 1024);
        assert_eq!(m1.mem_used_bytes, (16384000 - 9216000) * 1024);
        assert_eq!(m1.disk_mount, "/");

        // 第二帧：delta total = 1000，delta idle = 600 => CPU = 40.0%；且无 MemAvailable 时退回 Free+Buffers+Cached
        let m2 = parse_linux_metrics(SAMPLE_UBUNTU_2, &mut prev).unwrap();
        assert_eq!(m2.cpu_percent, 40.0);
        assert_eq!(m2.mem_used_bytes, (16384000 - 8000000) * 1024);
        assert_eq!(m2.os_name.as_deref(), Some("Alpine Linux v3.20"));
    }

    #[test]
    fn non_linux_output_returns_none_for_graceful_fallback() {
        let mut prev = None;
        assert!(parse_linux_metrics("Microsoft Windows [Version 10.0]", &mut prev).is_none());
    }
}
