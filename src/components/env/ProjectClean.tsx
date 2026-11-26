// 文件浏览里的“清理”：这个项目的旧产物（默认全选）和能整个删掉的依赖文件夹（默认不选），永久删除。
// 识别规则和删除走的都是运行环境页的清理，这里只是按项目过滤后的入口。
import { Alert, App, Button, Empty, Modal, Spin, Table, Tooltip } from "antd";
import { ClearOutlined } from "@ant-design/icons";
import { useState, type Key } from "react";
import { api, errText, type EnvArtifact, type EnvProjectClean, type EnvStale, type Project } from "../../api";
import { humanSize } from "../../lib/format";
import { Chip } from "../Chips";
import { TestDirs, TEST_DIR_HINT, TestDirWarning } from "./TestDirs";
import { CleanResults, coveringFolder, STALE_KIND_LABEL, StaleName, type LabeledResult } from "./shared";

export function ProjectCleanButton({ project, onDone }: { project: Project; onDone: () => void }) {
  const { message } = App.useApp();
  const [open, setOpen] = useState(false);
  const [data, setData] = useState<EnvProjectClean | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [picked, setPicked] = useState<string[]>([]);
  const [running, setRunning] = useState(false);
  const [confirming, setConfirming] = useState(false);
  const [results, setResults] = useState<LabeledResult[] | null>(null);

  const start = async () => {
    setOpen(true);
    setData(null);
    setError(null);
    setResults(null);
    setConfirming(false);
    try {
      const d = await api.envProjectClean(project.id);
      setData(d);
      setPicked(d.stale.map((s) => s.id));
    } catch (e) {
      setError(errText(e));
    }
  };

  const stale = data?.stale ?? [];
  const artifacts = data?.artifacts ?? [];
  const testDirs = data?.testDirs ?? [];
  const folders = [...artifacts, ...testDirs].filter((a) => picked.includes(a.id)).map((a) => a.path);
  const coveredBy = (s: EnvStale) => coveringFolder(s.path, folders);
  const chosen = [...stale, ...artifacts, ...testDirs].filter((x) => picked.includes(x.id));
  const chosenTestDirs = testDirs.filter((d) => picked.includes(d.id));
  const total = chosen.reduce((s, x) => s + (x.bytes ?? 0), 0);

  // 选了整个删掉的文件夹，里面的旧产物就不再单独勾；取消后恢复原来的勾选
  const select = (keys: Key[], scope: { id: string }[]) =>
    setPicked((old) => {
      const next = [...old.filter((id) => !scope.some((x) => x.id === id)), ...(keys as string[])];
      const fs = [...artifacts, ...testDirs].filter((a) => next.includes(a.id)).map((a) => a.path);
      const freed = scope !== stale ? stale.filter((s) => !coveringFolder(s.path, fs) && coveringFolder(s.path, folders)).map((s) => s.id) : [];
      return [...next, ...freed].filter((id) => {
        const s = stale.find((x) => x.id === id);
        return !s || !coveringFolder(s.path, fs);
      });
    });

  const run = async () => {
    setRunning(true);
    try {
      const r = await api.envClean(chosen.map((x) => x.id));
      setConfirming(false);
      setResults(r.map((x) => ({ ...x, label: [...stale, ...artifacts, ...testDirs].find((a) => a.id === x.id)?.name ?? x.id })));
      onDone();
    } catch (e) {
      message.error(errText(e));
    } finally {
      setRunning(false);
    }
  };

  const close = () => !running && setOpen(false);
  const listing = !results && !error && data !== null && stale.length + artifacts.length + testDirs.length > 0;

  return (
    <>
      <Tooltip title="清理旧产物、浏览器缓存和历史测试目录，腾出空间">
        <Button icon={<ClearOutlined />} onClick={start}>
          清理
        </Button>
      </Tooltip>
      <Modal
        open={open}
        title={results ? "清理结果" : `清理“${project.name}”`}
        width={760}
        onCancel={close}
        footer={
          listing ? (
            <>
              <Button onClick={close} disabled={running}>
                取消
              </Button>
              <Button type="primary" danger disabled={!chosen.length} loading={running} onClick={() => setConfirming(true)}>
                永久删除{chosen.length ? `（${humanSize(total)}）` : ""}
              </Button>
            </>
          ) : (
            <Button onClick={close}>{results ? "知道了" : "关闭"}</Button>
          )
        }
      >
        {results ? (
          <CleanResults results={results} />
        ) : error ? (
          <Alert type="error" showIcon title={`没能列出可以清理的东西：${error}`} />
        ) : data === null ? (
          <div className="env-modal-loading">
            <Spin size="small" /> 正在找旧版本和能清理的文件夹，并计算大小…
          </div>
        ) : !listing ? (
          <Empty
            image={Empty.PRESENTED_IMAGE_SIMPLE}
            description={
              <>
                <div>未找到当前规则支持的清理项</div>
                <div className="muted-small">会找：旧安装包、编译和工具缓存、依赖文件夹，以及根目录下符合命名和结构的测试数据目录。未识别到不代表没有历史文件。</div>
              </>
            }
          />
        ) : (
          <>
            <Alert
              type="warning"
              showIcon
              title="直接删除，不进回收站"
              description="普通清理项是旧产物和可重建缓存；整份历史测试目录可能含账号和业务数据，需要手动选择。请先关闭对应程序。"
            />
            <div className="env-modal-section">
              <span>旧产物</span>
              <span className="muted-small">安装包留最新 2 个版本；编译缓存只删用不到的旧记录；工具缓存会自动重建</span>
            </div>
            {stale.length ? (
              <Table<EnvStale>
                rowKey="id"
                size="small"
                pagination={false}
                dataSource={stale}
                rowSelection={{
                  selectedRowKeys: picked.filter((id) => stale.some((s) => s.id === id)),
                  onChange: (keys) => select(keys, stale),
                  getCheckboxProps: (s) => ({ disabled: !!coveredBy(s) }),
                }}
                columns={[
                  { title: "类型", key: "kind", width: 120, render: (_, s) => <span className="muted-small">{STALE_KIND_LABEL[s.kind]}</span> },
                  { title: "内容", key: "name", width: 190, ellipsis: { showTitle: false }, render: (_, s) => <StaleName it={s} /> },
                  {
                    title: "说明",
                    key: "reason",
                    ellipsis: true,
                    render: (_, s) => {
                      const folder = coveredBy(s);
                      return <span className="muted-small">{folder ? `整个 ${folder.split("\\").pop()} 会被删掉，包含这一项` : s.reason}</span>;
                    },
                  },
                  { title: "大小", dataIndex: "bytes", width: 90, align: "right", render: (b: number | null) => <span className="num">{humanSize(b ?? 0)}</span> },
                ]}
              />
            ) : (
              <div className="env-modal-none muted-small">没有找到旧产物</div>
            )}
            {testDirs.length > 0 && (
              <>
                <div className="env-modal-section"><span>历史测试目录（整份删除）</span></div>
                <p className="muted-small">{TEST_DIR_HINT}</p>
                <TestDirs rows={testDirs} picked={picked} onSelect={(keys) => select(keys, testDirs)} />
              </>
            )}
            {artifacts.length > 0 && (
              <>
                <div className="env-modal-section">
                  <span>整个删掉</span>
                  <span className="muted-small">默认不选；删了要重新安装或编译</span>
                </div>
                <Table<EnvArtifact>
                  rowKey="id"
                  size="small"
                  pagination={false}
                  dataSource={artifacts}
                  rowSelection={{ selectedRowKeys: picked.filter((id) => artifacts.some((a) => a.id === id)), onChange: (keys) => select(keys, artifacts) }}
                  columns={[
                    {
                      title: "文件夹",
                      key: "name",
                      width: 190,
                      render: (_, a) => (
                        <Tooltip title={<span className="mono">{a.path}</span>}>
                          <Chip face="teal" className="env-folder-chip">
                            {a.name}
                          </Chip>
                        </Tooltip>
                      ),
                    },
                    { title: "删了怎么恢复", dataIndex: "restore", ellipsis: true, render: (r: string) => <span className="muted-small">{r}</span> },
                    { title: "大小", dataIndex: "bytes", width: 90, align: "right", render: (b: number | null) => <span className="num">{humanSize(b ?? 0)}</span> },
                  ]}
                />
              </>
            )}
          </>
        )}
      </Modal>
      <Modal
        open={confirming}
        title={`永久删除这 ${chosen.length} 项？`}
        okText="确认永久删除"
        okButtonProps={{ danger: true }}
        cancelText="取消"
        confirmLoading={running}
        onOk={run}
        onCancel={() => !running && setConfirming(false)}
        width={720}
      >
        <Alert type="warning" showIcon title="直接删除，不进回收站" description={chosenTestDirs.length ? <TestDirWarning /> : "只删除下面列出的旧产物和缓存。"} />
        <div className="env-confirm-list">
          {chosen.map((x) => (
            <div key={x.id} className="env-confirm-row">
              <span>
                <div>{x.name}</div>
                <div className="env-meta mono">{x.path}</div>
                {"files" in x && <div className="env-meta">只删：{x.files.join("、")}</div>}
                {"status" in x && <div className="env-meta">删除整份测试目录及其全部内容</div>}
              </span>
              <span>{humanSize(x.bytes ?? 0)}</span>
            </div>
          ))}
        </div>
      </Modal>
    </>
  );
}
