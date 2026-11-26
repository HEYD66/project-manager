// 服务器资产清单：分组筛选、关键词搜索、紧凑表格、连通性测试、一键连接/外部终端、脱敏导出。
import { Alert, App, Button, Dropdown, Empty, Input, Segmented, Space, Table, Tag, Tooltip } from "antd";
import type { ColumnsType } from "antd/es/table";
import {
  ApiOutlined,
  CodeOutlined,
  DeleteOutlined,
  EditOutlined,
  ExportOutlined,
  LockOutlined,
  MoreOutlined,
  PlusOutlined,
  SafetyCertificateOutlined,
  SearchOutlined,
  ThunderboltOutlined,
  WindowsOutlined,
} from "@ant-design/icons";
import { save as saveDialog } from "@tauri-apps/plugin-dialog";
import { useEffect, useMemo, useRef, useState } from "react";
import { api, errText, SERVER_AUTH_LABEL, type ServerItem, type ServerTestResult } from "../../api";
import { fullTime, relativeTime } from "../../lib/format";
import { Dot } from "../Chips";

export function ServerList({
  servers,
  loading,
  error,
  activeServerIds,
  connectingId,
  onReload,
  onAdd,
  onEdit,
  onDelete,
  onConnect,
  onOpenSecurity,
  onLock,
}: {
  servers: ServerItem[];
  loading: boolean;
  error: string | null;
  activeServerIds: Set<number>;
  connectingId: number | null;
  onReload: () => void;
  onAdd: () => void;
  onEdit: (s: ServerItem) => void;
  onDelete: (s: ServerItem) => void;
  onConnect: (s: ServerItem) => void;
  onOpenSecurity: () => void;
  onLock: () => void;
}) {
  const { message } = App.useApp();
  const [query, setQuery] = useState("");
  const [group, setGroup] = useState<string>("__all__");
  const [testingId, setTestingId] = useState<number | null>(null);
  const [testMap, setTestMap] = useState<Record<number, ServerTestResult>>({});
  const wrapRef = useRef<HTMLDivElement>(null);
  const [wrapWidth, setWrapWidth] = useState(1100);

  useEffect(() => {
    const el = wrapRef.current;
    if (!el) return;
    const ro = new ResizeObserver((entries) => {
      const w = entries[0]?.contentRect.width;
      if (w) setWrapWidth(w);
    });
    ro.observe(el);
    return () => ro.disconnect();
  }, []);

  const groups = useMemo(() => {
    const set = new Set<string>();
    for (const s of servers) if (s.groupName) set.add(s.groupName);
    return [...set];
  }, [servers]);

  const filtered = useMemo(() => {
    const q = query.trim().toLowerCase();
    return servers.filter((s) => {
      if (group !== "__all__" && (s.groupName || "未分组") !== group) return false;
      if (!q) return true;
      return (
        s.name.toLowerCase().includes(q) ||
        s.host.toLowerCase().includes(q) ||
        s.username.toLowerCase().includes(q) ||
        s.notes.toLowerCase().includes(q) ||
        s.tags.some((t) => t.toLowerCase().includes(q))
      );
    });
  }, [servers, query, group]);

  const runTest = async (s: ServerItem) => {
    setTestingId(s.id);
    try {
      const r = await api.serverTest(s.id);
      setTestMap((m) => ({ ...m, [s.id]: r }));
      if (r.ok) message.success(`${s.name} 连通正常（${r.latencyMs ?? 0} ms）`);
      else message.warning(`${s.name}：${r.error || "无法连通"}`);
    } catch (e) {
      const err = errText(e);
      setTestMap((m) => ({ ...m, [s.id]: { ok: false, latencyMs: null, banner: null, error: err } }));
      message.error(err);
    } finally {
      setTestingId(null);
    }
  };

  const openExternal = async (s: ServerItem) => {
    try {
      await api.serverOpenExternalWt(s.id);
      message.success(`已在外部 Windows Terminal 中打开 ${s.name}`);
    } catch (e) {
      message.error(errText(e));
    }
  };

  const exportJson = async () => {
    try {
      const dst = await saveDialog({
        title: "导出服务器清单（不含密码与私钥）",
        defaultPath: "servers-export.json",
        filters: [{ name: "JSON", extensions: ["json"] }],
      });
      if (!dst) return;
      const count = await api.serverExportJson(dst);
      message.success(`已脱敏导出 ${count} 台服务器配置（不含密码与私钥）`);
    } catch (e) {
      message.error(errText(e));
    }
  };

  const showTags = wrapWidth >= 1020;
  const showAuth = wrapWidth >= 880;
  const showStatus = wrapWidth >= 760;

  const columns: ColumnsType<ServerItem> = [
    {
      title: "名称与备注",
      key: "name",
      ellipsis: true,
      render: (_, r) => {
        const online = activeServerIds.has(r.id);
        return (
          <div className="srv-name-cell">
            <div className="srv-name-row">
              <Dot tone={online ? "ok" : "neutral"} />
              <span className="srv-name-text" onClick={() => onConnect(r)}>
                {r.name}
              </span>
              {online && <Tag color="success" style={{ marginInlineEnd: 0 }}>已连接</Tag>}
              {r.groupName && <span className="srv-group-pill">{r.groupName}</span>}
            </div>
            {r.notes && (
              <Tooltip title={r.notes} placement="bottomLeft">
                <div className="srv-note-line">{r.notes}</div>
              </Tooltip>
            )}
          </div>
        );
      },
    },
    {
      title: "主机地址",
      key: "host",
      width: 205,
      ellipsis: true,
      render: (_, r) => (
        <div className="mono srv-addr">
          <span>
            {r.username}@{r.host}
          </span>
          {r.port !== 22 && <span className="muted-small">:{r.port}</span>}
        </div>
      ),
    },
    ...(showAuth
      ? [
          {
            title: "认证",
            key: "auth",
            width: 102,
            render: (_: unknown, r: ServerItem) => (
              <Tooltip title={r.authKind === "key_path" ? r.keyPath || "未指定路径" : undefined}>
                <span className="srv-auth-pill">{SERVER_AUTH_LABEL[r.authKind]}</span>
              </Tooltip>
            ),
          },
        ]
      : []),
    ...(showTags
      ? [
          {
            title: "标签",
            key: "tags",
            width: 168,
            render: (_: unknown, r: ServerItem) => {
              const shown = r.tags.slice(0, 2);
              const extra = r.tags.slice(2);
              return (
                <div className="srv-tags-cell">
                  {shown.map((t) => (
                    <Tag key={t} style={{ marginInlineEnd: 0 }}>
                      {t}
                    </Tag>
                  ))}
                  {extra.length > 0 && (
                    <Tooltip title={r.tags.join("、")}>
                      <Tag style={{ marginInlineEnd: 0 }}>+{extra.length}</Tag>
                    </Tooltip>
                  )}
                </div>
              );
            },
          },
        ]
      : []),
    ...(showStatus
      ? [
          {
            title: "连通 / 最近连接",
            key: "status",
            width: 122,
            render: (_: unknown, r: ServerItem) => {
              const t = testMap[r.id];
              if (t) {
                return (
                  <Tooltip title={t.ok ? t.banner ?? "握手正常" : t.error}>
                    <span className={`mono ${t.ok ? "srv-ping-ok" : "srv-ping-err"}`}>
                      {t.ok ? `连通 ${t.latencyMs ?? 0}ms` : "测试失败"}
                    </span>
                  </Tooltip>
                );
              }
              return r.lastConnectedAt ? (
                <Tooltip title={fullTime(r.lastConnectedAt)}>
                  <span className="muted-small">{relativeTime(r.lastConnectedAt)}</span>
                </Tooltip>
              ) : (
                <span className="muted-small">从未连接</span>
              );
            },
          },
        ]
      : []),
    {
      title: "操作",
      key: "actions",
      width: 186,
      align: "right",
      render: (_, r) => (
        <Space size={4}>
          <Button
            type="primary"
            size="small"
            icon={<CodeOutlined />}
            loading={connectingId === r.id}
            onClick={() => onConnect(r)}
          >
            {activeServerIds.has(r.id) ? "切到终端" : "连接"}
          </Button>
          <Tooltip title="测试连通性">
            <Button
              size="small"
              icon={<ThunderboltOutlined />}
              loading={testingId === r.id}
              onClick={() => runTest(r)}
            />
          </Tooltip>
          <Tooltip title="用外部 Windows Terminal 打开">
            <Button size="small" icon={<WindowsOutlined />} onClick={() => openExternal(r)} />
          </Tooltip>
          <Dropdown
            trigger={["click"]}
            menu={{
              items: [
                { key: "edit", icon: <EditOutlined />, label: "编辑配置", onClick: () => onEdit(r) },
                { type: "divider" },
                { key: "del", icon: <DeleteOutlined />, label: "删除服务器", danger: true, onClick: () => onDelete(r) },
              ],
            }}
          >
            <Button size="small" icon={<MoreOutlined />} />
          </Dropdown>
        </Space>
      ),
    },
  ];

  const groupOptions = useMemo(() => {
    const hasUngrouped = servers.some((s) => !s.groupName);
    const list = [{ label: `全部 (${servers.length})`, value: "__all__" }];
    for (const g of groups) {
      list.push({ label: `${g} (${servers.filter((s) => s.groupName === g).length})`, value: g });
    }
    if (hasUngrouped && groups.length > 0) {
      list.push({ label: `未分组 (${servers.filter((s) => !s.groupName).length})`, value: "未分组" });
    }
    return list;
  }, [servers, groups]);

  return (
    <div ref={wrapRef} className="srv-list-page">
      <div className="srv-list-toolbar">
        <Input
          allowClear
          prefix={<SearchOutlined />}
          placeholder="搜索名称 / IP / 用户名 / 标签 / 备注"
          value={query}
          onChange={(e) => setQuery(e.target.value)}
          style={{ width: 260, minWidth: 180 }}
        />
        <Space size={6} wrap>
          <Tooltip title="导出服务器列表 JSON（自动脱敏，不含密码与私钥）">
            <Button icon={<ExportOutlined />} onClick={exportJson} disabled={servers.length === 0}>
              脱敏导出
            </Button>
          </Tooltip>
          <Tooltip title="主密码与自动锁定设置">
            <Button icon={<SafetyCertificateOutlined />} onClick={onOpenSecurity}>
              安全
            </Button>
          </Tooltip>
          <Tooltip title="立即清空内存密钥并锁定服务器页面">
            <Button icon={<LockOutlined />} onClick={onLock}>
              锁定
            </Button>
          </Tooltip>
          <Button type="primary" icon={<PlusOutlined />} onClick={onAdd}>
            添加服务器
          </Button>
        </Space>
      </div>

      {groupOptions.length > 1 && (
        <div className="srv-group-bar">
          <Segmented value={group} onChange={(v) => setGroup(String(v))} options={groupOptions} />
        </div>
      )}

      {error && (
        <Alert
          type="error"
          showIcon
          title="读取服务器列表失败"
          description={error}
          action={
            <Button size="small" onClick={onReload}>
              重试
            </Button>
          }
          style={{ marginBottom: 12 }}
        />
      )}

      {error && servers.length === 0 ? null : !error && servers.length === 0 && !loading ? (
        <div className="srv-empty-box">
          <Empty
            image={Empty.PRESENTED_IMAGE_SIMPLE}
            description={
              <Space orientation="vertical" size={4}>
                <span>还没有登记任何服务器</span>
                <span className="muted-small">支持密码、本机私钥路径或加密存入便携库的私钥，一键打开终端与 SFTP</span>
              </Space>
            }
          >
            <Button type="primary" icon={<PlusOutlined />} onClick={onAdd}>
              添加第一台服务器
            </Button>
          </Empty>
        </div>
      ) : (
        <Table<ServerItem>
          rowKey="id"
          size="small"
          tableLayout="fixed"
          loading={loading}
          dataSource={filtered}
          columns={columns}
          pagination={false}
          locale={{ emptyText: "没有符合筛选条件的服务器" }}
          onRow={(record) => ({
            onDoubleClick: () => onConnect(record),
          })}
        />
      )}

      {servers.length > 0 && (
        <div className="srv-list-foot muted-small">
          <ApiOutlined /> 双击任意行可直接打开一体化工作台（终端 + SFTP + 状态监控 + 快捷命令）；切到项目管理页时已打开的终端会话会保持在线。
        </div>
      )}
    </div>
  );
}
