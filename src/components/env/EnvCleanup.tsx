// 运行环境 → 清理：项目里的旧产物、全局缓存里的旧版本、下载缓存、能整个删掉的依赖文件夹。勾选后永久删除，删前列出来确认。
import { Alert, App, Button, Card, Empty, Modal, Switch, Table, Tooltip } from "antd";
import { useMemo, useState, type Key } from "react";
import { api, errText, type EnvArtifact, type EnvCache, type EnvStale } from "../../api";
import { fullTime, humanSize, relativeTime } from "../../lib/format";
import { useStore } from "../../store";
import { Chip } from "../Chips";
import { TestDirs, TEST_DIR_HINT, TestDirWarning } from "./TestDirs";
import { CleanResults, coveringFolder, SizeText, STALE_KIND_LABEL, StaleName, SumText, sumSize, useEnv, type LabeledResult } from "./shared";

const IDLE_DAYS = 30;
const KIND_RANK = { package: 0, build: 1, tool: 2, global: 3 } as const;

export function EnvCleanup() {
  const { scan, reload } = useEnv();
  const store = useStore();
  const { message } = App.useApp();
  const [picked, setPicked] = useState<string[]>([]);
  const [idleOnly, setIdleOnly] = useState(false);
  const [confirming, setConfirming] = useState(false);
  const [running, setRunning] = useState(false);
  const [results, setResults] = useState<LabeledResult[] | null>(null);

  const project = (id: number) => store.projects.find((p) => p.id === id);
  const opened = (id: number) => {
    const t = project(id)?.lastOpenedAt;
    return t ? new Date(t).getTime() : 0;
  };
  const idleBefore = Date.now() - IDLE_DAYS * 86_400_000;

  // 最久没打开的排前面；同一个项目里大的排前面
  const artifacts = useMemo(
    () =>
      [...scan.artifacts]
        .sort((a, b) => opened(a.projectId) - opened(b.projectId) || (b.bytes ?? 0) - (a.bytes ?? 0))
        .filter((a) => !idleOnly || opened(a.projectId) < idleBefore),
    [scan.artifacts, idleOnly, store.projects], // eslint-disable-line react-hooks/exhaustive-deps
  );
  const projectStale = useMemo(
    () => scan.stale.filter((s) => s.projectId !== null).sort((a, b) => KIND_RANK[a.kind] - KIND_RANK[b.kind] || (b.bytes ?? 0) - (a.bytes ?? 0)),
    [scan.stale],
  );
  const globalStale = scan.stale.filter((s) => s.projectId === null);

  const pickedFolders = [...scan.artifacts, ...scan.testDirs].filter((a) => picked.includes(a.id)).map((a) => a.path);
  const coveredBy = (s: EnvStale) => coveringFolder(s.path, pickedFolders);

  const all = [...scan.stale, ...scan.caches, ...scan.artifacts, ...scan.testDirs];
  const chosen = all.filter((x) => picked.includes(x.id));
  const chosenSize = sumSize(chosen);
  const label = (id: string) => {
    const s = scan.stale.find((x) => x.id === id);
    if (s) return s.projectId === null ? s.name : `${project(s.projectId)?.name ?? "项目"} 的 ${s.name}`;
    const c = scan.caches.find((x) => x.id === id);
    if (c) return c.name;
    const a = [...scan.artifacts, ...scan.testDirs].find((x) => x.id === id);
    return a ? `${project(a.projectId)?.name ?? "项目"} 的 ${a.name}` : id;
  };

  const run = async () => {
    setRunning(true);
    try {
      const r = await api.envClean(chosen.map((x) => x.id));
      setResults(r.map((x) => ({ ...x, label: label(x.id) })));
      setConfirming(false);
      setPicked((old) => old.filter((id) => !r.some((x) => x.id === id && x.ok)));
      await reload();
    } catch (e) {
      message.error(errText(e));
    } finally {
      setRunning(false);
    }
  };

  // 选了整个删掉的文件夹，里面的旧产物就不再单独勾
  const select = (ids: string[], scope: string[]) =>
    setPicked((old) => {
      const next = [...old.filter((id) => !scope.includes(id)), ...ids];
      const folders = [...scan.artifacts, ...scan.testDirs].filter((a) => next.includes(a.id)).map((a) => a.path);
      return next.filter((id) => {
        const s = scan.stale.find((x) => x.id === id);
        return !s || !coveringFolder(s.path, folders);
      });
    });
  const idsOf = (xs: { id: string }[]) => xs.map((x) => x.id);
  const selection = <T extends { id: string }>(rows: T[], disabled?: (r: T) => boolean) => ({
    selectedRowKeys: picked.filter((id) => rows.some((r) => r.id === id)),
    onChange: (keys: Key[]) => select(keys as string[], idsOf(rows)),
    getCheckboxProps: disabled ? (r: T) => ({ disabled: disabled(r) }) : undefined,
  });
  const reasonCell = (s: EnvStale) => {
    const folder = coveredBy(s);
    return folder ? <span className="muted-small">整个 {folder.split("\\").pop()} 会被删掉，包含这一项</span> : <span className="muted-small">{s.reason}</span>;
  };

  return (
    <>
      <Card
        size="small"
        title="项目里的旧产物"
        extra={
          <span className="muted-small">
            共 <SumText items={projectStale} />
          </span>
        }
      >
        <div className="env-card-intro">版本更新后留下的旧东西，在用的不碰：安装包每个程序留最新 2 个版本；编译缓存只删用不到的旧记录；工具缓存删了会自动重建。</div>
        <Table<EnvStale>
          rowKey="id"
          size="small"
          pagination={false}
          dataSource={projectStale}
          locale={{ emptyText: <Empty image={Empty.PRESENTED_IMAGE_SIMPLE} description="已登记的项目里没有旧产物" /> }}
          rowSelection={selection(projectStale, (s) => !!coveredBy(s))}
          columns={[
            { title: "项目", key: "project", width: 170, ellipsis: true, render: (_, s) => <span className="env-name">{project(s.projectId!)?.name ?? "（已移除的项目）"}</span> },
            { title: "类型", key: "kind", width: 130, render: (_, s) => <span className="muted-small">{STALE_KIND_LABEL[s.kind]}</span> },
            { title: "内容", key: "name", ellipsis: { showTitle: false }, render: (_, s) => <StaleName it={s} /> },
            { title: "说明", key: "reason", width: 280, ellipsis: true, responsive: ["xl"], render: (_, s) => reasonCell(s) },
            { title: "大小", dataIndex: "bytes", width: 96, align: "right", render: (b: number | null) => <SizeText bytes={b} /> },
          ]}
        />
      </Card>

      {scan.testDirs.length > 0 && (
        <Card size="small" title="历史测试目录（整份删除）">
          <div className="env-card-intro">{TEST_DIR_HINT}</div>
          <TestDirs rows={scan.testDirs} picked={picked} onSelect={(keys) => select(keys, idsOf(scan.testDirs))} projectName={(id) => project(id)?.name ?? "（已移除的项目）"} />
        </Card>
      )}

      <Card
        size="small"
        title="全局缓存里的旧版本"
        extra={
          <span className="muted-small">
            共 <SumText items={globalStale} />
          </span>
        }
      >
        <div className="env-card-intro">各工具下载过的旧版本。项目在用的版本和最新 2 个版本会保留。</div>
        <Table<EnvStale>
          rowKey="id"
          size="small"
          pagination={false}
          dataSource={globalStale}
          locale={{ emptyText: <Empty image={Empty.PRESENTED_IMAGE_SIMPLE} description="全局缓存里没有旧版本" /> }}
          rowSelection={selection(globalStale)}
          columns={[
            { title: "缓存", key: "name", width: 170, ellipsis: { showTitle: false }, render: (_, s) => <StaleName it={s} /> },
            { title: "删哪些", key: "files", ellipsis: true, render: (_, s) => <span className="muted-small">{s.files.join("、")}</span> },
            { title: "保留", key: "reason", width: 280, ellipsis: true, responsive: ["xl"], render: (_, s) => <span className="muted-small">{s.reason}</span> },
            { title: "大小", dataIndex: "bytes", width: 96, align: "right", render: (b: number | null) => <SizeText bytes={b} /> },
          ]}
        />
      </Card>

      <Card
        size="small"
        title="下载缓存"
        extra={
          <span className="muted-small">
            共 <SumText items={scan.caches} />
          </span>
        }
      >
        <div className="env-card-intro">各工具下载过的安装包，整个清空。删了不影响已经装好的东西，以后再装同样的包要重新下载。</div>
        <Table<EnvCache>
          rowKey="id"
          size="small"
          pagination={false}
          dataSource={scan.caches}
          locale={{ emptyText: <Empty image={Empty.PRESENTED_IMAGE_SIMPLE} description="没有找到缓存" /> }}
          rowSelection={selection(scan.caches)}
          columns={[
            {
              title: "缓存",
              key: "name",
              width: 170,
              render: (_, c) => (
                <Tooltip title={c.description} placement="right">
                  <span className="env-name">{c.name}</span>
                </Tooltip>
              ),
            },
            { title: "位置", dataIndex: "path", ellipsis: true, responsive: ["xl"], render: (p: string) => <span className="mono env-path-text">{p}</span> },
            { title: "大小", dataIndex: "bytes", width: 96, align: "right", render: (b: number | null) => <SizeText bytes={b} /> },
            { title: "清理方式", dataIndex: "method", width: 260, ellipsis: true, render: (m: string) => <span className="mono env-path-text">{m}</span> },
          ]}
        />
      </Card>

      <Card
        size="small"
        title="项目里的依赖文件夹（整个删掉）"
        extra={
          <span className="env-card-extra">
            <span className="muted-small">只看 {IDLE_DAYS} 天没打开的</span>
            <Switch size="small" checked={idleOnly} onChange={setIdleOnly} />
            <span className="muted-small">
              共 <SumText items={scan.artifacts} />
            </span>
          </span>
        }
      >
        <div className="env-card-intro">node_modules、.venv、编译输出这类文件夹整个删掉，不会碰源码，删了要重新安装或编译。最久没打开的项目排在前面。</div>
        <Table<EnvArtifact>
          rowKey="id"
          size="small"
          pagination={false}
          dataSource={artifacts}
          locale={{ emptyText: <Empty image={Empty.PRESENTED_IMAGE_SIMPLE} description={idleOnly ? `没有 ${IDLE_DAYS} 天没打开的项目` : "已登记的项目里没有依赖文件夹"} /> }}
          rowSelection={selection(artifacts)}
          columns={[
            {
              title: "项目",
              key: "project",
              width: 170,
              ellipsis: true,
              render: (_, a) => <span className="env-name">{project(a.projectId)?.name ?? "（已移除的项目）"}</span>,
            },
            {
              title: "文件夹",
              key: "name",
              width: 150,
              render: (_, a) => (
                <Tooltip title={<span className="mono">{a.path}</span>}>
                  <Chip face="teal" className="env-folder-chip">
                    {a.name}
                  </Chip>
                </Tooltip>
              ),
            },
            { title: "位置", dataIndex: "path", ellipsis: true, responsive: ["xl"], render: (p: string) => <span className="mono env-path-text">{p}</span> },
            {
              title: "最近打开",
              key: "opened",
              width: 100,
              render: (_, a) => {
                const t = project(a.projectId)?.lastOpenedAt;
                return t ? (
                  <Tooltip title={fullTime(t)}>
                    <span className="time-cell">{relativeTime(t)}</span>
                  </Tooltip>
                ) : (
                  <span className="muted-small">没打开过</span>
                );
              },
            },
            { title: "大小", dataIndex: "bytes", width: 96, align: "right", render: (b: number | null) => <SizeText bytes={b} /> },
            { title: "删了怎么恢复", dataIndex: "restore", width: 190, ellipsis: true, responsive: ["xl"], render: (r: string) => <span className="muted-small">{r}</span> },
          ]}
        />
      </Card>

      <div className={`env-footer${chosen.length ? " is-active" : ""}`}>
        <span>
          {chosen.length ? (
            <>
              已选 {chosen.length} 项，共 <SumText items={chosen} />
            </>
          ) : (
            <span className="muted-small">勾选要清理的旧产物、缓存或文件夹</span>
          )}
        </span>
        <span className="env-card-extra">
          {chosen.length > 0 && <Button onClick={() => setPicked([])}>清空选择</Button>}
          <Button type="primary" danger disabled={!chosen.length} onClick={() => setConfirming(true)}>
            永久删除…
          </Button>
        </span>
      </div>

      <Modal
        open={confirming}
        title={`永久删除这 ${chosen.length} 项？`}
        okText="永久删除"
        okButtonProps={{ danger: true }}
        cancelText="取消"
        confirmLoading={running}
        onOk={run}
        onCancel={() => !running && setConfirming(false)}
        width={720}
      >
        <Alert
          type="warning"
          showIcon
          title="直接删除，不进回收站"
          description={chosen.some((x) => scan.testDirs.some((d) => d.id === x.id)) ? <TestDirWarning /> : "只删除下面列出的旧产物、缓存和依赖文件夹，无法找回。请先关闭对应程序。"}
        />
        <div className="env-confirm-list">
          {chosen.map((x) => (
            <div key={x.id} className="env-confirm-row">
              <span>
                <div>{label(x.id)}</div>
                <div className="env-meta mono">{x.path}</div>
                {"files" in x && <div className="env-meta">删：{x.files.join("、")}</div>}
                {"status" in x && <div className="env-meta">删除整份测试目录及其全部内容</div>}
                {"restore" in x && <div className="env-meta">恢复：{x.restore}</div>}
              </span>
              <SizeText bytes={x.bytes} />
            </div>
          ))}
        </div>
        <div className="env-confirm-total">
          合计 {humanSize(chosenSize.bytes)}
          {chosenSize.pending > 0 && "（有的还在算，实际会更多）"}
        </div>
      </Modal>

      <Modal open={!!results} title="清理结果" footer={<Button onClick={() => setResults(null)}>知道了</Button>} onCancel={() => setResults(null)} width={640}>
        {results && <CleanResults results={results} />}
      </Modal>
    </>
  );
}
