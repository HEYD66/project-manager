// 右侧滑出一键端口隧道抽屉（SSH 本地端口转发）：管理常用服务端口，一键开启/停止，一键在浏览器打开或复制本机访问地址。
import { Alert, App, Button, Drawer, Empty, Form, Input, InputNumber, Modal, Space, Switch, Tag, Tooltip } from "antd";
import {
  CopyOutlined,
  DeleteOutlined,
  EditOutlined,
  GlobalOutlined,
  PlayCircleOutlined,
  PlusOutlined,
  StopOutlined,
} from "@ant-design/icons";
import { useCallback, useEffect, useState } from "react";
import { api, errText, type ServerTunnel, type ServerTunnelSaveReq } from "../../api";
import { Dot } from "../Chips";

const PRESETS: { label: string; name: string; port: number; browser: boolean }[] = [
  { label: "Web 8080", name: "Web 服务 (8080)", port: 8080, browser: true },
  { label: "前端 3000", name: "Web 开发服务 (3000)", port: 3000, browser: true },
  { label: "Jupyter 8888", name: "Jupyter Lab", port: 8888, browser: true },
  { label: "MySQL 3306", name: "MySQL 数据库", port: 3306, browser: false },
  { label: "Redis 6379", name: "Redis 缓存", port: 6379, browser: false },
  { label: "PG 5432", name: "PostgreSQL", port: 5432, browser: false },
];

export function TunnelDrawer({
  open,
  serverId,
  sessionId,
  connected,
  onClose,
  onActiveCountChange,
}: {
  open: boolean;
  serverId: number;
  sessionId: string;
  connected: boolean;
  onClose: () => void;
  onActiveCountChange: (count: number) => void;
}) {
  const { message, modal } = App.useApp();
  const [items, setItems] = useState<ServerTunnel[]>([]);
  const [busyId, setBusyId] = useState<number | null>(null);
  const [editing, setEditing] = useState<ServerTunnel | "new" | null>(null);
  const [form] = Form.useForm<ServerTunnelSaveReq>();

  const reload = useCallback(async () => {
    try {
      const list = await api.serverTunnelList(serverId);
      setItems(list);
      onActiveCountChange(list.filter((t) => t.active).length);
    } catch (e) {
      message.error(errText(e));
    }
  }, [serverId, message, onActiveCountChange]);

  useEffect(() => {
    if (!open) return;
    let alive = true;
    let timer: ReturnType<typeof setTimeout> | null = null;
    const tick = async () => {
      if (!alive) return;
      await reload();
      if (alive) timer = setTimeout(tick, 3000);
    };
    tick();
    return () => {
      alive = false;
      if (timer) clearTimeout(timer);
    };
  }, [open, reload]);

  const openForm = (target: ServerTunnel | "new") => {
    setEditing(target);
    if (target === "new") {
      form.resetFields();
      form.setFieldsValue({
        serverId,
        name: "",
        remoteHost: "127.0.0.1",
        remotePort: 8080,
        localPort: 8080,
        openInBrowser: true,
      });
    } else {
      form.setFieldsValue({
        id: target.id,
        serverId: target.serverId,
        name: target.name,
        localPort: target.localPort,
        remoteHost: target.remoteHost,
        remotePort: target.remotePort,
        openInBrowser: target.openInBrowser,
      });
    }
  };

  const applyPreset = (p: (typeof PRESETS)[number]) => {
    form.setFieldsValue({
      name: p.name,
      remoteHost: "127.0.0.1",
      remotePort: p.port,
      localPort: p.port,
      openInBrowser: p.browser,
    });
  };

  const submitForm = async () => {
    try {
      const vals = await form.validateFields();
      const saved = await api.serverTunnelSave({
        ...vals,
        id: editing && editing !== "new" ? editing.id : null,
        serverId,
        remoteHost: vals.remoteHost?.trim() || "127.0.0.1",
      });
      setEditing(null);
      message.success(editing === "new" ? `已添加隧道「${saved.name}」` : "已更新隧道配置");
      reload();
    } catch (e) {
      if (e && typeof e === "object" && "errorFields" in e) return;
      message.error(errText(e));
    }
  };

  const toggleTunnel = async (t: ServerTunnel) => {
    setBusyId(t.id);
    try {
      if (t.active) {
        await api.serverTunnelStop(t.id);
        message.info(`已关闭隧道「${t.name}」`);
      } else {
        if (!connected) {
          message.warning("当前 SSH 连接已断开，请先重连服务器");
          return;
        }
        const started = await api.serverTunnelStart(sessionId, t.id);
        const port = started.boundPort ?? started.localPort;
        message.success(`隧道已打通：本机 127.0.0.1:${port} → 服务器 ${started.remoteHost}:${started.remotePort}`);
      }
      await reload();
    } catch (e) {
      message.error(errText(e));
    } finally {
      setBusyId(null);
    }
  };

  const askDelete = (t: ServerTunnel) => {
    modal.confirm({
      title: `删除隧道「${t.name}」？`,
      content: t.active ? "删除同时会立即停止正在转发的本地端口。" : undefined,
      okText: "删除",
      okButtonProps: { danger: true },
      cancelText: "取消",
      onOk: async () => {
        await api.serverTunnelDelete(t.id);
        message.success("已删除隧道");
        reload();
      },
    });
  };

  const copyAddr = async (port: number) => {
    const addr = `127.0.0.1:${port}`;
    await navigator.clipboard.writeText(addr).catch(() => {});
    message.success(`已复制 ${addr}`);
  };

  const openBrowser = async (port: number) => {
    try {
      await api.openUrl(`http://127.0.0.1:${port}`);
    } catch (e) {
      message.error(errText(e));
    }
  };

  return (
    <>
      <Drawer
        open={open}
        title="一键端口隧道"
        placement="right"
        size="default"
        onClose={onClose}
        extra={
          <Button type="primary" size="small" icon={<PlusOutlined />} onClick={() => openForm("new")}>
            新增隧道
          </Button>
        }
      >
        <Space orientation="vertical" size={10} style={{ width: "100%" }}>
          <Alert
            type="info"
            showIcon
            title="本机安全直连服务器上的内网服务"
            description="仅监听本机 127.0.0.1，流量全程经当前 SSH 连接加密转发；断开 SSH 时自动释放本地端口。"
          />

          {items.length === 0 ? (
            <Empty
              image={Empty.PRESENTED_IMAGE_SIMPLE}
              description="还没有为这台服务器配置隧道"
            >
              <Button type="primary" icon={<PlusOutlined />} onClick={() => openForm("new")}>
                添加第一条隧道
              </Button>
            </Empty>
          ) : (
            <div className="srv-snippet-list">
              {items.map((t) => {
                const port = t.boundPort ?? t.localPort;
                return (
                  <div key={t.id} className="srv-snippet-card">
                    <div className="srv-snippet-head">
                      <Space size={6}>
                        <Dot tone={t.active ? "ok" : "neutral"} />
                        <span className="srv-snippet-name">{t.name}</span>
                        {t.active && (
                          <Tag color="success" style={{ marginInlineEnd: 0 }}>
                            已打通{t.activeConns > 0 ? ` · ${t.activeConns} 连接` : ""}
                          </Tag>
                        )}
                      </Space>
                      <Space size={2}>
                        <Tooltip title="编辑">
                          <Button
                            size="small"
                            type="text"
                            icon={<EditOutlined />}
                            disabled={t.active}
                            onClick={() => openForm(t)}
                          />
                        </Tooltip>
                        <Tooltip title="删除">
                          <Button size="small" type="text" danger icon={<DeleteOutlined />} onClick={() => askDelete(t)} />
                        </Tooltip>
                      </Space>
                    </div>

                    <div className="srv-snippet-cmd mono selectable">
                      本机 127.0.0.1:{port || "自动"} → 远端 {t.remoteHost}:{t.remotePort}
                    </div>

                    {t.lastError && (
                      <div style={{ fontSize: 12, color: "var(--err)" }}>{t.lastError}</div>
                    )}

                    <div className="srv-snippet-actions">
                      {t.active && port > 0 && (
                        <>
                          <Button size="small" icon={<CopyOutlined />} onClick={() => copyAddr(port)}>
                            复制地址
                          </Button>
                          {t.openInBrowser && (
                            <Button size="small" icon={<GlobalOutlined />} onClick={() => openBrowser(port)}>
                              浏览器打开
                            </Button>
                          )}
                        </>
                      )}
                      <Button
                        size="small"
                        type={t.active ? "default" : "primary"}
                        danger={t.active}
                        loading={busyId === t.id}
                        icon={t.active ? <StopOutlined /> : <PlayCircleOutlined />}
                        onClick={() => toggleTunnel(t)}
                      >
                        {t.active ? "关闭隧道" : "一键打通"}
                      </Button>
                    </div>
                  </div>
                );
              })}
            </div>
          )}
        </Space>
      </Drawer>

      <Modal
        open={Boolean(editing)}
        title={editing === "new" ? "新增端口隧道" : "编辑端口隧道"}
        onCancel={() => setEditing(null)}
        onOk={submitForm}
        okText="保存"
        cancelText="取消"
        width={480}
        destroyOnHidden
      >
        <Form form={form} layout="vertical">
          {editing === "new" && (
            <Form.Item label="常用服务快捷填入" style={{ marginBottom: 10 }}>
              <Space size={[6, 6]} wrap>
                {PRESETS.map((p) => (
                  <Button key={p.label} size="small" onClick={() => applyPreset(p)}>
                    {p.label}
                  </Button>
                ))}
              </Space>
            </Form.Item>
          )}
          <Form.Item label="隧道名称" name="name" rules={[{ required: true, message: "请填写易识别的名称" }]}>
            <Input placeholder="例如：模型 WebUI / 后台管理 / MySQL" />
          </Form.Item>
          <div className="srv-form-row">
            <Form.Item
              label="服务器目标主机"
              name="remoteHost"
              rules={[{ required: true, message: "必填" }]}
              style={{ flex: 1.3 }}
            >
              <Input className="mono" placeholder="127.0.0.1" />
            </Form.Item>
            <Form.Item
              label="服务器服务端口"
              name="remotePort"
              rules={[{ required: true, message: "必填" }]}
              style={{ flex: 1 }}
            >
              <InputNumber min={1} max={65535} style={{ width: "100%" }} />
            </Form.Item>
          </div>
          <Form.Item
            label="本机监听端口"
            name="localPort"
            rules={[{ required: true, message: "必填" }]}
            extra="默认与服务器端口一致；填 0 表示启动时自动分配一个空闲端口"
          >
            <InputNumber min={0} max={65535} style={{ width: "100%" }} />
          </Form.Item>
          <Form.Item label="打通后显示「浏览器打开」按钮" name="openInBrowser" valuePropName="checked">
            <Switch />
          </Form.Item>
        </Form>
      </Modal>
    </>
  );
}
