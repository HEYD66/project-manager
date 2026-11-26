// 后台任务：顶部的任务按钮（带进度），弹出列表可查看进度、取消、打开结果。任务结束时弹出通知。
import { App, Badge, Button, Empty, Popover, Progress, Space, Typography } from "antd";
import { CloseOutlined, CloudUploadOutlined, GithubOutlined, StopOutlined } from "@ant-design/icons";
import { useEffect, useRef } from "react";
import { api, type BgTask } from "../api";
import { humanSize } from "../lib/format";
import { useStore } from "../store";

const STAGE: Record<BgTask["stage"], string> = {
  preparing: "准备中",
  zipping: "正在打包",
  creating: "创建 Release",
  uploading: "正在上传",
  publishing: "正在公开",
  cleaning: "正在清理",
};

function duration(sec: number): string {
  if (!Number.isFinite(sec) || sec <= 0) return "";
  if (sec < 60) return `${Math.ceil(sec)} 秒`;
  if (sec < 3600) return `${Math.floor(sec / 60)} 分 ${Math.ceil(sec % 60)} 秒`;
  return `${Math.floor(sec / 3600)} 小时 ${Math.floor((sec % 3600) / 60)} 分`;
}

/** 总进度百分比：打包阶段看打包进度，上传阶段看全部附件的累计进度 */
export function taskPercent(t: BgTask): number {
  if (t.status === "done") return 100;
  if (t.stage === "zipping") return t.bytesTotal ? Math.floor((t.bytesDone / t.bytesTotal) * 100) : 0;
  return t.allTotal ? Math.min(99, Math.floor((t.allDone / t.allTotal) * 100)) : 0;
}

export function TaskLine({ t, compact }: { t: BgTask; compact?: boolean }) {
  const store = useStore();
  const pct = taskPercent(t);
  const running = t.status === "running";
  const remaining = t.stage === "uploading" && t.speed > 0 ? (t.allTotal - t.allDone) / t.speed : 0;
  return (
    <div className="task-line">
      <Space style={{ width: "100%", justifyContent: "space-between" }}>
        <Typography.Text strong ellipsis style={{ maxWidth: 260 }}>
          {t.title}
        </Typography.Text>
        <Space size={2}>
          {running && (
            <Button size="small" type="text" danger icon={<StopOutlined />} onClick={() => api.cancelTask(t.id)} title="取消" />
          )}
          {t.status === "done" && t.url && (
            <Button size="small" type="link" icon={<GithubOutlined />} onClick={() => api.openUrl(t.url!)}>
              查看
            </Button>
          )}
          {!running && !compact && <Button size="small" type="text" icon={<CloseOutlined />} onClick={() => store.dismissTask(t.id)} title="移除" />}
        </Space>
      </Space>
      <Progress
        percent={pct}
        size="small"
        status={t.status === "failed" ? "exception" : t.status === "cancelled" ? "normal" : t.status === "done" ? "success" : "active"}
      />
      <Typography.Text type={t.status === "failed" ? "danger" : "secondary"} style={{ fontSize: 12, whiteSpace: "pre-wrap" }}>
        {t.status === "done"
          ? "已完成"
          : t.status === "cancelled"
            ? "已取消，已清理上传了一半的内容"
            : t.status === "failed"
              ? t.error
              : [
                  STAGE[t.stage],
                  t.stage === "uploading" && t.fileCount > 1 ? `第 ${t.fileIndex}/${t.fileCount} 个` : "",
                  t.detail,
                  t.bytesTotal ? `${humanSize(t.bytesDone)} / ${humanSize(t.bytesTotal)}` : "",
                  t.speed > 0 ? `${humanSize(t.speed)}/s` : "",
                  remaining ? `剩余约 ${duration(remaining)}` : "",
                ]
                  .filter(Boolean)
                  .join(" · ")}
      </Typography.Text>
    </div>
  );
}

export function TaskCenter() {
  const store = useStore();
  const { notification } = App.useApp();
  const seen = useRef(new Map<number, string>());
  const running = store.tasks.filter((t) => t.status === "running");

  // 任务结束时通知一次
  useEffect(() => {
    for (const t of store.tasks) {
      const prev = seen.current.get(t.id);
      seen.current.set(t.id, t.status);
      if (prev === "running" && t.status !== "running") {
        if (t.status === "done")
          notification.success({
            message: "上传完成",
            description: t.title,
            btn: t.url ? <Button size="small" type="primary" onClick={() => api.openUrl(t.url!)}>在 GitHub 上查看</Button> : undefined,
            duration: 10,
          });
        else if (t.status === "failed") notification.error({ message: "上传失败", description: `${t.title}\n${t.error ?? ""}`, duration: 0 });
      }
    }
  }, [store.tasks, notification]);

  if (!store.tasks.length) return null;
  const main = running[0];
  const pct = main ? taskPercent(main) : 100;

  return (
    <Popover
      trigger="click"
      placement="bottomRight"
      title="后台任务"
      content={
        <div style={{ width: 380, maxHeight: 420, overflow: "auto" }}>
          {store.tasks.length ? store.tasks.map((t) => <TaskLine key={t.id} t={t} />) : <Empty />}
        </div>
      }
    >
      <Badge count={running.length} size="small">
        <Button icon={<CloudUploadOutlined />} className="task-button">
          {main ? (
            <span className="task-mini">
              上传中 {pct}%
              <span className="task-mini-bar" style={{ width: `${pct}%` }} />
            </span>
          ) : (
            "任务"
          )}
        </Button>
      </Badge>
    </Popover>
  );
}
