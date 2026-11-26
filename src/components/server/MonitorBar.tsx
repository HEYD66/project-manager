// 实时状态监控条：紧凑显示 CPU、内存、磁盘、Load 与运行时长；折叠或非活跃时自动停轮询。
import { Tooltip } from "antd";
import { InfoCircleOutlined } from "@ant-design/icons";
import { useEffect, useState } from "react";
import { api, type ServerMetrics } from "../../api";
import { humanSize } from "../../lib/format";

function formatUptime(sec: number | null): string {
  if (!sec || sec <= 0) return "—";
  const d = Math.floor(sec / 86400);
  const h = Math.floor((sec % 86400) / 3600);
  const m = Math.floor((sec % 3600) / 60);
  if (d > 0) return `${d}天 ${h}小时`;
  if (h > 0) return `${h}小时 ${m}分`;
  return `${m}分钟`;
}

function barTone(pct: number): string {
  if (pct >= 90) return "var(--err)";
  if (pct >= 75) return "var(--warn)";
  return "var(--accent)";
}

function Meter({ label, pct, detail }: { label: string; pct: number; detail: string }) {
  const clamped = Math.max(0, Math.min(100, Math.round(pct)));
  return (
    <Tooltip title={detail}>
      <div className="srv-meter">
        <span className="srv-meter-label">{label}</span>
        <div className="srv-meter-track">
          <div className="srv-meter-fill" style={{ width: `${clamped}%`, background: barTone(clamped) }} />
        </div>
        <span className="srv-meter-val mono num">{clamped}%</span>
      </div>
    </Tooltip>
  );
}

export function MonitorBar({
  sessionId,
  active,
  visible,
}: {
  sessionId: string;
  active: boolean;
  visible: boolean;
}) {
  const [data, setData] = useState<ServerMetrics | null>(null);

  useEffect(() => {
    if (!active || !visible) return;
    let alive = true;
    let timer: ReturnType<typeof setTimeout> | null = null;
    let inFlight = false;

    const schedule = (delayMs: number) => {
      if (!alive) return;
      if (timer) clearTimeout(timer);
      timer = setTimeout(poll, delayMs);
    };

    const poll = async () => {
      if (!alive || inFlight || document.hidden) return;
      inFlight = true;
      try {
        const res = await api.serverMonitorPoll(sessionId);
        if (alive) setData(res);
      } catch {
        // 断线或临时失败不刷屏报错
      } finally {
        inFlight = false;
        // 严格串行：等本轮采集彻底完成后再隔 5 秒发下一轮，绝不重叠堆叠
        schedule(5000);
      }
    };

    const onVis = () => {
      if (!document.hidden && alive && !inFlight) {
        schedule(300);
      }
    };
    document.addEventListener("visibilitychange", onVis);
    poll();

    return () => {
      alive = false;
      document.removeEventListener("visibilitychange", onVis);
      if (timer) clearTimeout(timer);
    };
  }, [sessionId, active, visible]);

  if (!visible) return null;

  if (!data) {
    return (
      <div className="srv-monitor-bar muted-small">
        正在采集服务器运行状态…
      </div>
    );
  }

  if (!data.supported) {
    return (
      <div className="srv-monitor-bar muted-small">
        <InfoCircleOutlined />
        <span>{data.reason || "当前主机暂不支持状态监控"}</span>
      </div>
    );
  }

  const memPct = data.memTotalBytes > 0 ? (data.memUsedBytes / data.memTotalBytes) * 100 : 0;
  const diskPct = data.diskTotalBytes > 0 ? (data.diskUsedBytes / data.diskTotalBytes) * 100 : 0;

  return (
    <div className="srv-monitor-bar">
      <Meter label="CPU" pct={data.cpuPercent} detail={`当前 CPU 占用 ${data.cpuPercent.toFixed(1)}%`} />
      <Meter
        label="内存"
        pct={memPct}
        detail={`内存 ${humanSize(data.memUsedBytes)} / ${humanSize(data.memTotalBytes)}`}
      />
      <Meter
        label={`磁盘(${data.diskMount})`}
        pct={diskPct}
        detail={`${data.diskMount} 已用 ${humanSize(data.diskUsedBytes)} / ${humanSize(data.diskTotalBytes)}`}
      />
      {data.loadAvg && (
        <Tooltip title="1 / 5 / 15 分钟系统平均负载">
          <div className="srv-meter-meta">
            <span className="muted-small">负载</span>
            <span className="mono num">{data.loadAvg.map((x) => x.toFixed(2)).join(" ")}</span>
          </div>
        </Tooltip>
      )}
      <div className="srv-meter-meta srv-meter-right">
        {data.osName && <span className="muted-small">{data.osName}</span>}
        <span className="muted-small">运行 {formatUptime(data.uptimeSec)}</span>
      </div>
    </div>
  );
}
