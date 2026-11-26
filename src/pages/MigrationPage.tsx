// 迁移页：迁移计划预览（可改目标路径）、执行进度、历史记录与撤销。
import { Alert, App, Button, Card, Empty, Input, Progress, Space, Table, Tabs, Tag, Tooltip, Typography } from "antd";
import { HistoryOutlined, ReloadOutlined, RollbackOutlined, SwapOutlined } from "@ant-design/icons";
import { useCallback, useEffect, useMemo, useState } from "react";
import { api, errText, MIG_STATUS_LABEL, type MigEvent, type MigrationRow, type MigStatus, type PlanItem } from "../api";
import { fullTime, humanSize } from "../lib/format";
import { useNav } from "../nav";
import { useStore } from "../store";

const STATUS_TAG: Record<MigStatus, string> = {
  planned: "default",
  copying: "processing",
  verifying: "processing",
  deleting_source: "processing",
  done: "success",
  failed: "error",
  rolled_back: "warning",
  cancelled: "default",
  undone: "purple",
};

interface RunState {
  status?: MigStatus;
  error?: string | null;
  bytesDone?: number;
  bytesTotal?: number;
}

function RiskTags({ item }: { item: PlanItem }) {
  if (!item.risks.length) return <Tag color="success">无风险</Tag>;
  return (
    <Space size={[4, 4]} wrap>
      {item.risks.map((r, i) => (
        <Tooltip key={i} title={r.message}>
          <Tag color={r.level === "error" ? "error" : "warning"}>{r.message.length > 18 ? r.message.slice(0, 18) + "…" : r.message}</Tag>
        </Tooltip>
      ))}
    </Space>
  );
}

function PlanTab() {
  const nav = useNav();
  const store = useStore();
  const { message, modal } = App.useApp();
  const [items, setItems] = useState<PlanItem[]>([]);
  const [overrides, setOverrides] = useState<Record<number, string>>({});
  const [checked, setChecked] = useState<number[]>([]);
  const [loading, setLoading] = useState(false);
  const [running, setRunning] = useState(false);
  const [run, setRun] = useState<Record<number, RunState>>({});
  const [summary, setSummary] = useState<{ done: number; failed: number } | null>(null);
  const ids = nav.migrateIds;
  const s = store.settings;
  // 实际使用的迁移根目录（设置里留空时和新建项目同一个文件夹）
  const [migRoot, setMigRoot] = useState("");
  useEffect(() => {
    api.newProjectRoot().then((r) => setMigRoot(r.migrationPath)).catch(() => {});
  }, [s?.migrationRoot, s?.newProjectRoot]);

  const plan = useCallback(
    async (ov: Record<number, string>) => {
      if (!ids.length) return;
      setLoading(true);
      try {
        const r = await api.planMigration(ids.map((id) => ({ projectId: id, dst: ov[id] ?? null })));
        setItems(r);
        setChecked((c) => {
          const okIds = r.filter((x) => x.ok).map((x) => x.projectId);
          return c.length ? c.filter((id) => okIds.includes(id)) : okIds;
        });
      } catch (e) {
        message.error(errText(e));
      } finally {
        setLoading(false);
      }
    },
    [ids, message],
  );

  useEffect(() => {
    setOverrides({});
    setRun({});
    setSummary(null);
    setChecked([]);
    plan({});
  }, [ids, s?.migrationRoot, s?.pathTemplate]); // eslint-disable-line react-hooks/exhaustive-deps

  const execute = () => {
    const chosen = items.filter((i) => checked.includes(i.projectId) && i.ok);
    if (!chosen.length) return;
    const warns = chosen.flatMap((i) => i.risks.filter((r) => r.level === "warn").map((r) => `${i.name}：${r.message}`));
    const total = chosen.reduce((a, b) => a + b.bytes, 0);
    modal.confirm({
      title: `迁移 ${chosen.length} 个项目（共 ${humanSize(total)}）？`,
      width: 560,
      content: (
        <div>
          <p>每个项目会先复制到新位置并逐个文件校验，校验通过后原目录移入回收站，项目路径自动更新。中途失败会删除副本，原目录保持不动。</p>
          <p>迁移前请关闭正在使用这些项目的编辑器和终端。</p>
          {warns.length > 0 && (
            <Alert
              type="warning"
              showIcon
              title="需要注意"
              description={
                <ul style={{ margin: 0, paddingLeft: 18 }}>
                  {warns.slice(0, 8).map((w, i) => (
                    <li key={i}>{w}</li>
                  ))}
                  {warns.length > 8 && <li>……共 {warns.length} 条</li>}
                </ul>
              }
            />
          )}
        </div>
      ),
      okText: "开始迁移",
      cancelText: "取消",
      onOk: () => start(chosen),
    });
  };

  const start = async (chosen: PlanItem[]) => {
    setRunning(true);
    setSummary(null);
    const midToPid: Record<number, number> = {};
    const onEvent = (e: MigEvent) => {
      if (e.type === "status") {
        midToPid[e.migrationId] = e.projectId;
        setRun((r) => ({ ...r, [e.projectId]: { ...r[e.projectId], status: e.status, error: e.error } }));
      } else if (e.type === "progress") {
        const pid = midToPid[e.migrationId];
        if (pid !== undefined)
          setRun((r) => ({ ...r, [pid]: { ...r[pid], bytesDone: e.bytesDone, bytesTotal: e.bytesTotal } }));
      } else if (e.type === "finished") {
        setSummary({ done: e.done, failed: e.failed });
      }
    };
    try {
      await api.executeMigration(chosen.map((i) => ({ projectId: i.projectId, dst: i.dst })), onEvent);
    } catch (e) {
      message.error(errText(e));
    } finally {
      setRunning(false);
      await store.reloadProjects();
      store.refreshGit(chosen.map((c) => c.projectId));
    }
  };

  if (!ids.length) {
    return (
      <Empty style={{ marginTop: 60 }} description="在项目列表中勾选项目，然后点底部的“迁移…”；也可以在项目上右键选择“迁移…”">
        <Button onClick={() => nav.setPage("projects")}>去项目列表</Button>
      </Empty>
    );
  }

  const finished = summary !== null;

  return (
    <Space orientation="vertical" style={{ width: "100%" }}>
      <Card size="small">
        <Space wrap style={{ justifyContent: "space-between", width: "100%" }}>
          <Space orientation="vertical" size={0}>
            <Typography.Text>
              迁移根目录：<Typography.Text code>{migRoot}</Typography.Text>
              {!s?.migrationRoot?.trim() && <Typography.Text type="secondary">（和新建项目同一个文件夹）</Typography.Text>}
            </Typography.Text>
            <Typography.Text>
              路径模板：<Typography.Text code>{s?.pathTemplate}</Typography.Text>
              <Button type="link" size="small" onClick={() => nav.setPage("settings")}>
                修改
              </Button>
            </Typography.Text>
          </Space>
          <Space>
            <Button icon={<ReloadOutlined />} onClick={() => plan(overrides)} disabled={running} loading={loading}>
              重新检查
            </Button>
            <Button type="primary" icon={<SwapOutlined />} onClick={execute} disabled={running || finished || !checked.length} loading={running}>
              开始迁移（{checked.length}）
            </Button>
          </Space>
        </Space>
      </Card>
      {summary && (
        <Alert
          type={summary.failed ? "warning" : "success"}
          showIcon
          title={`迁移结束：成功 ${summary.done} 个，失败 ${summary.failed} 个`}
          description="可以在“历史记录”中查看详情或撤销这一批迁移。"
        />
      )}
      <Table<PlanItem>
        rowKey="projectId"
        size="small"
        loading={loading}
        dataSource={items}
        pagination={false}
        rowSelection={{
          selectedRowKeys: checked,
          onChange: (k) => setChecked(k.map(Number)),
          getCheckboxProps: (i) => ({ disabled: !i.ok || running || finished }),
        }}
        columns={[
          { title: "项目", dataIndex: "name", width: 140, ellipsis: true },
          {
            title: "原路径 → 目标路径",
            key: "paths",
            render: (_, i) => (
              <div>
                <Typography.Text type="secondary" style={{ fontSize: 12 }}>
                  {i.src}
                </Typography.Text>
                <Input
                  size="small"
                  disabled={running || finished}
                  value={overrides[i.projectId] ?? i.dst}
                  placeholder="目标路径"
                  onChange={(e) => setOverrides((o) => ({ ...o, [i.projectId]: e.target.value }))}
                  onBlur={() => overrides[i.projectId] !== undefined && overrides[i.projectId] !== i.dst && plan(overrides)}
                  onPressEnter={() => plan(overrides)}
                />
              </div>
            ),
          },
          { title: "大小", key: "size", width: 110, render: (_, i) => `${humanSize(i.bytes)} / ${i.files} 个文件` },
          { title: "检查结果", key: "risks", width: 260, render: (_, i) => <RiskTags item={i} /> },
          {
            title: "进度",
            key: "run",
            width: 170,
            render: (_, i) => {
              const r = run[i.projectId];
              if (!r?.status) return null;
              const pct = r.status === "copying" && r.bytesTotal ? Math.floor(((r.bytesDone ?? 0) / r.bytesTotal) * 100) : null;
              return (
                <div>
                  <Tooltip title={r.error}>
                    <Tag color={STATUS_TAG[r.status]}>{MIG_STATUS_LABEL[r.status]}</Tag>
                  </Tooltip>
                  {pct !== null && <Progress size="small" percent={pct} />}
                  {r.error && (
                    <Typography.Text type="danger" style={{ fontSize: 12 }} ellipsis={{ tooltip: r.error }}>
                      {r.error}
                    </Typography.Text>
                  )}
                </div>
              );
            },
          },
        ]}
      />
    </Space>
  );
}

interface Batch {
  batchId: string;
  kind: "migrate" | "undo";
  createdAt: string;
  rows: MigrationRow[];
}

function HistoryTab({ active }: { active: boolean }) {
  const store = useStore();
  const { message, modal } = App.useApp();
  const [rows, setRows] = useState<MigrationRow[]>([]);
  const [busy, setBusy] = useState(false);

  const load = useCallback(async () => {
    try {
      setRows(await api.listMigrations());
    } catch (e) {
      message.error(errText(e));
    }
  }, [message]);

  useEffect(() => {
    if (active) load();
  }, [active, load]);

  const batches = useMemo(() => {
    const m = new Map<string, Batch>();
    for (const r of rows) {
      const b = m.get(r.batchId) ?? { batchId: r.batchId, kind: r.kind, createdAt: r.createdAt, rows: [] };
      b.rows.push(r);
      m.set(r.batchId, b);
    }
    return [...m.values()].sort((a, b) => b.createdAt.localeCompare(a.createdAt));
  }, [rows]);

  const undo = (b: Batch) => {
    const n = b.rows.filter((r) => r.status === "done").length;
    modal.confirm({
      title: `撤销这一批迁移（${n} 个项目）？`,
      content: "会把项目从新位置迁回原路径：同样先复制、校验，再把新位置的目录移入回收站。原路径已被占用的项目会被跳过。",
      okText: "撤销",
      cancelText: "取消",
      onOk: async () => {
        setBusy(true);
        try {
          let res = { done: 0, failed: 0 };
          await api.undoBatch(b.batchId, (e) => {
            if (e.type === "finished") res = { done: e.done, failed: e.failed };
          });
          if (res.failed) message.warning(`撤销完成：成功 ${res.done} 个，失败 ${res.failed} 个，失败原因见记录`);
          else message.success(`已撤销 ${res.done} 个项目`);
        } catch (e) {
          message.error(errText(e));
        } finally {
          setBusy(false);
          load();
          store.reloadProjects();
        }
      },
    });
  };

  if (!batches.length) return <Empty style={{ marginTop: 60 }} description="还没有迁移记录" />;

  return (
    <Space orientation="vertical" style={{ width: "100%" }}>
      <Button icon={<ReloadOutlined />} onClick={load}>
        刷新
      </Button>
      {batches.map((b) => {
        const canUndo = b.kind === "migrate" && b.rows.some((r) => r.status === "done");
        const done = b.rows.filter((r) => r.status === "done" || r.status === "undone").length;
        return (
          <Card
            key={b.batchId}
            size="small"
            title={
              <Space>
                {b.kind === "undo" ? <RollbackOutlined /> : <HistoryOutlined />}
                {b.kind === "undo" ? "撤销" : "迁移"} · {fullTime(b.createdAt)}
                <Typography.Text type="secondary">
                  {b.rows.length} 项，成功 {done} 项
                </Typography.Text>
              </Space>
            }
            extra={
              canUndo && (
                <Button size="small" icon={<RollbackOutlined />} loading={busy} onClick={() => undo(b)}>
                  撤销此批
                </Button>
              )
            }
          >
            <Table<MigrationRow>
              rowKey="id"
              size="small"
              pagination={false}
              dataSource={b.rows}
              columns={[
                { title: "项目", dataIndex: "projectName", width: 140, ellipsis: true },
                {
                  title: "路径",
                  key: "p",
                  render: (_, r) => (
                    <div style={{ fontSize: 12 }}>
                      <div>{r.src}</div>
                      <div>→ {r.dst}</div>
                    </div>
                  ),
                },
                {
                  title: "状态",
                  dataIndex: "status",
                  width: 100,
                  render: (st: MigStatus) => <Tag color={STATUS_TAG[st]}>{MIG_STATUS_LABEL[st]}</Tag>,
                },
                { title: "大小", key: "b", width: 90, render: (_, r) => (r.bytes ? humanSize(r.bytes) : "—") },
                {
                  title: "耗时",
                  key: "t",
                  width: 80,
                  render: (_, r) =>
                    r.startedAt && r.finishedAt
                      ? `${Math.max(0, Math.round((new Date(r.finishedAt).getTime() - new Date(r.startedAt).getTime()) / 1000))} 秒`
                      : "—",
                },
                {
                  title: "错误",
                  dataIndex: "error",
                  width: 220,
                  render: (e: string | null) =>
                    e ? (
                      <Typography.Text type="danger" style={{ fontSize: 12 }} ellipsis={{ tooltip: e }}>
                        {e}
                      </Typography.Text>
                    ) : null,
                },
              ]}
            />
          </Card>
        );
      })}
    </Space>
  );
}

export function MigrationPage() {
  const [tab, setTab] = useState("plan");
  return (
    <div className="page-scroll">
      <Tabs
        activeKey={tab}
        onChange={setTab}
        items={[
          { key: "plan", label: "迁移计划", children: <PlanTab /> },
          { key: "history", label: "历史记录", children: <HistoryTab active={tab === "history"} /> },
        ]}
      />
    </div>
  );
}
