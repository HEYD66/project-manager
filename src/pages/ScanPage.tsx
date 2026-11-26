// 扫描页：管理扫描目录、发起扫描（含整盘扫描）、显示进度、勾选候选项目导入。
import { Alert, App, Button, Card, Checkbox, Empty, List, Modal, Progress, Space, Statistic, Table, Tag, Typography } from "antd";
import { DeleteOutlined, FolderAddOutlined, HddOutlined, PlayCircleOutlined, StopOutlined } from "@ant-design/icons";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { useEffect, useMemo, useState } from "react";
import { api, errText, type Candidate, type Drive, type ScanProgress } from "../api";
import { humanSize } from "../lib/format";
import { useStore } from "../store";

export function ScanPage() {
  const store = useStore();
  const { message } = App.useApp();
  const [roots, setRoots] = useState<string[]>([]);
  const [scanning, setScanning] = useState(false);
  const [progress, setProgress] = useState<ScanProgress | null>(null);
  const [selected, setSelected] = useState<string[]>([]);
  const [driveModal, setDriveModal] = useState(false);
  const [drives, setDrives] = useState<Drive[]>([]);
  const [driveSel, setDriveSel] = useState<string[]>([]);
  const result = store.scan.result;

  useEffect(() => {
    api.getScanRoots().then(setRoots).catch((e) => message.error(errText(e)));
  }, [message]);

  const saveRoots = async (next: string[]) => {
    try {
      setRoots(await api.setScanRoots(next));
    } catch (e) {
      message.error(errText(e));
    }
  };

  const addRoot = async () => {
    const dir = await openDialog({ directory: true, multiple: true, title: "选择要扫描的目录" });
    if (!dir) return;
    const list = Array.isArray(dir) ? dir : [dir];
    saveRoots([...roots, ...list.filter((d) => !roots.some((r) => r.toLowerCase() === d.toLowerCase()))]);
  };

  const run = async (targets: string[]) => {
    if (!targets.length) {
      message.warning("请先添加要扫描的目录");
      return;
    }
    setScanning(true);
    setProgress(null);
    setSelected([]);
    try {
      const r = await api.scan(targets, setProgress);
      store.setScan({ result: r });
      setSelected(r.candidates.filter((c) => !c.registered).map((c) => c.path));
      if (r.cancelled) message.info("扫描已取消，下面是已经找到的项目");
      else message.success(`扫描完成，找到 ${r.candidates.length} 个项目`);
    } catch (e) {
      message.error(errText(e));
    } finally {
      setScanning(false);
    }
  };

  const openDrives = async () => {
    const d = await api.listDrives();
    setDrives(d);
    setDriveSel(d.filter((x) => x.fixed && !x.root.toUpperCase().startsWith("C:")).map((x) => x.root));
    setDriveModal(true);
  };

  const importSelected = async () => {
    try {
      const r = await api.addProjects(selected);
      await store.reloadProjects();
      store.refreshGit(r.added);
      if (result) {
        const set = new Set(selected.map((s) => s.toLowerCase()));
        store.setScan({
          result: {
            ...result,
            candidates: result.candidates.map((c) => (set.has(c.path.toLowerCase()) ? { ...c, registered: true } : c)),
          },
        });
      }
      setSelected([]);
      if (r.failed.length) message.warning(`导入 ${r.added.length} 个，${r.failed.length} 个失败：${r.failed[0]}`);
      else message.success(`已导入 ${r.added.length} 个项目`);
    } catch (e) {
      message.error(errText(e));
    }
  };

  const unregistered = useMemo(() => result?.candidates.filter((c) => !c.registered) ?? [], [result]);

  return (
    <div className="page-scroll">
      <Space orientation="vertical" size="middle" style={{ width: "100%" }}>
        <Card
          size="small"
          title="扫描目录"
          extra={
            <Space>
              <Button icon={<FolderAddOutlined />} onClick={addRoot} disabled={scanning}>
                添加目录
              </Button>
              <Button icon={<HddOutlined />} onClick={openDrives} disabled={scanning}>
                整盘扫描…
              </Button>
              <Button type="primary" icon={<PlayCircleOutlined />} onClick={() => run(roots)} loading={scanning} disabled={!roots.length}>
                开始扫描
              </Button>
            </Space>
          }
        >
          {roots.length === 0 ? (
            <Empty image={Empty.PRESENTED_IMAGE_SIMPLE} description="还没有扫描目录。添加存放项目的目录，例如 D:\Projects" />
          ) : (
            <List
              size="small"
              dataSource={roots}
              renderItem={(r) => (
                <List.Item
                  actions={[
                    <Button key="del" size="small" type="text" danger icon={<DeleteOutlined />} disabled={scanning} onClick={() => saveRoots(roots.filter((x) => x !== r))} />,
                  ]}
                >
                  {r}
                </List.Item>
              )}
            />
          )}
          <Typography.Paragraph type="secondary" style={{ marginTop: 8, marginBottom: 0 }}>
            识别规则和排除目录可以在 设置 → 扫描 中修改。识别出一个项目后不会再进入它的子目录，也不会跟随符号链接。
          </Typography.Paragraph>
        </Card>

        {(scanning || progress) && (
          <Card size="small" title={scanning ? "正在扫描…" : "上次扫描"}>
            <Space size="large" align="center" wrap>
              <Statistic title="已扫描目录" value={progress?.dirsScanned ?? 0} />
              <Statistic title="发现项目" value={progress?.found ?? 0} />
              <Statistic title="无法访问（已跳过）" value={progress?.errors ?? 0} />
              {scanning && (
                <Button danger icon={<StopOutlined />} onClick={() => api.cancelScan()}>
                  取消
                </Button>
              )}
            </Space>
            {scanning && (
              <>
                <Progress percent={100} status="active" showInfo={false} />
                <Typography.Text type="secondary" ellipsis style={{ display: "block" }}>
                  {progress?.current || "准备中…"}
                </Typography.Text>
              </>
            )}
          </Card>
        )}

        {result && (
          <Card
            size="small"
            title={`扫描结果：${result.candidates.length} 个项目（未登记 ${unregistered.length} 个）`}
            extra={
              <Space>
                <Button size="small" onClick={() => setSelected(unregistered.map((c) => c.path))}>
                  全选未登记
                </Button>
                <Button size="small" onClick={() => setSelected([])}>
                  全不选
                </Button>
                <Button type="primary" disabled={!selected.length} onClick={importSelected}>
                  导入所选（{selected.length}）
                </Button>
              </Space>
            }
          >
            {result.cancelled && <Alert type="info" showIcon title="扫描被取消，结果可能不完整" style={{ marginBottom: 8 }} />}
            <Table<Candidate>
              rowKey="path"
              size="small"
              dataSource={result.candidates}
              pagination={{ pageSize: 100, hideOnSinglePage: true }}
              rowSelection={{
                selectedRowKeys: selected,
                onChange: (k) => setSelected(k.map(String)),
                getCheckboxProps: (c) => ({ disabled: c.registered }),
              }}
              rowClassName={(c) => (c.registered ? "row-registered" : "")}
              columns={[
                {
                  title: "名称",
                  dataIndex: "name",
                  width: 220,
                  render: (n: string, c) => (
                    <Space>
                      {n}
                      {c.registered && <Tag>已登记</Tag>}
                    </Space>
                  ),
                },
                { title: "路径", dataIndex: "path", ellipsis: true },
                { title: "技术栈", dataIndex: "stacks", width: 140, render: (s: string[]) => s.map((x) => <Tag key={x}>{x}</Tag>) },
                { title: "标志文件", dataIndex: "markers", width: 220, render: (m: string[]) => <Typography.Text type="secondary">{m.join(", ")}</Typography.Text> },
              ]}
            />
          </Card>
        )}
      </Space>

      <Modal
        open={driveModal}
        title="整盘扫描"
        okText="开始扫描"
        cancelText="取消"
        okButtonProps={{ disabled: !driveSel.length }}
        onCancel={() => setDriveModal(false)}
        onOk={() => {
          setDriveModal(false);
          run(driveSel);
        }}
      >
        <Typography.Paragraph type="secondary">
          整盘扫描会跳过 Windows、Program Files、AppData、node_modules 等目录。C 盘默认不勾选，需要时可以手动勾上。第一次扫描可能需要几分钟，可以随时取消。
        </Typography.Paragraph>
        <Checkbox.Group value={driveSel} onChange={(v) => setDriveSel(v as string[])} style={{ display: "flex", flexDirection: "column", gap: 8 }}>
          {drives.map((d) => (
            <Checkbox key={d.root} value={d.root}>
              {d.root} {d.fixed ? "本地磁盘" : "可移动/网络磁盘"}
              {d.free !== null && <Typography.Text type="secondary">（可用 {humanSize(d.free)}）</Typography.Text>}
            </Checkbox>
          ))}
        </Checkbox.Group>
      </Modal>
    </div>
  );
}
