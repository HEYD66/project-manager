// 右侧滑出快捷命令面板：分组管理、增删改查、一键“填入命令行”或“直接执行”。
import { App, AutoComplete, Button, Drawer, Empty, Form, Input, Modal, Segmented, Space, Switch, Tooltip } from "antd";
import { DeleteOutlined, EditOutlined, EnterOutlined, PlusOutlined, SearchOutlined, SendOutlined } from "@ant-design/icons";
import { useEffect, useMemo, useState } from "react";
import { api, errText, type ServerSnippet, type ServerSnippetSaveReq } from "../../api";

export function SnippetDrawer({
  open,
  onClose,
  onSend,
}: {
  open: boolean;
  onClose: () => void;
  onSend: (command: string, autoEnter: boolean) => void;
}) {
  const { message, modal } = App.useApp();
  const [items, setItems] = useState<ServerSnippet[]>([]);
  const [group, setGroup] = useState("__all__");
  const [query, setQuery] = useState("");
  const [editing, setEditing] = useState<ServerSnippet | "new" | null>(null);
  const [form] = Form.useForm<ServerSnippetSaveReq>();

  const reload = async () => {
    try {
      setItems(await api.serverSnippetList());
    } catch (e) {
      message.error(errText(e));
    }
  };

  useEffect(() => {
    if (open) reload();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [open]);

  const groups = useMemo(() => [...new Set(items.map((x) => x.groupName || "常用"))], [items]);

  const filtered = useMemo(() => {
    const q = query.trim().toLowerCase();
    return items.filter((it) => {
      if (group !== "__all__" && (it.groupName || "常用") !== group) return false;
      if (!q) return true;
      return (
        it.name.toLowerCase().includes(q) ||
        it.command.toLowerCase().includes(q) ||
        it.description.toLowerCase().includes(q)
      );
    });
  }, [items, group, query]);

  const openForm = (target: ServerSnippet | "new") => {
    setEditing(target);
    if (target === "new") {
      form.resetFields();
      form.setFieldsValue({ groupName: groups[0] ?? "常用", autoEnter: true, description: "" });
    } else {
      form.setFieldsValue({
        id: target.id,
        groupName: target.groupName,
        name: target.name,
        command: target.command,
        description: target.description,
        autoEnter: target.autoEnter,
      });
    }
  };

  const submitForm = async () => {
    try {
      const vals = await form.validateFields();
      await api.serverSnippetSave({
        ...vals,
        id: editing && editing !== "new" ? editing.id : null,
        groupName: vals.groupName || "常用",
        description: vals.description || "",
      });
      message.success(editing === "new" ? "已添加快捷命令" : "已保存快捷命令");
      setEditing(null);
      reload();
    } catch (e) {
      if (e && typeof e === "object" && "errorFields" in e) return;
      message.error(errText(e));
    }
  };

  const askDelete = (it: ServerSnippet) => {
    modal.confirm({
      title: `删除快捷命令「${it.name}」？`,
      okText: "删除",
      okButtonProps: { danger: true },
      cancelText: "取消",
      onOk: async () => {
        await api.serverSnippetDelete(it.id);
        message.success("已删除");
        reload();
      },
    });
  };

  return (
    <>
      <Drawer
        open={open}
        title="快捷运维命令"
        placement="right"
        size="default"
        onClose={onClose}
        extra={
          <Button type="primary" size="small" icon={<PlusOutlined />} onClick={() => openForm("new")}>
            新增命令
          </Button>
        }
      >
        <Space orientation="vertical" size={10} style={{ width: "100%" }}>
          <Input
            allowClear
            prefix={<SearchOutlined />}
            placeholder="搜索命令名称或内容"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
          />
          {groups.length > 1 && (
            <Segmented
              size="small"
              block
              value={group}
              onChange={(v) => setGroup(String(v))}
              options={[
                { value: "__all__", label: "全部" },
                ...groups.map((g) => ({ value: g, label: g })),
              ]}
            />
          )}

          {filtered.length === 0 ? (
            <Empty image={Empty.PRESENTED_IMAGE_SIMPLE} description="暂无快捷命令" />
          ) : (
            <div className="srv-snippet-list">
              {filtered.map((it) => (
                <div key={it.id} className="srv-snippet-card">
                  <div className="srv-snippet-head">
                    <span className="srv-snippet-name">{it.name}</span>
                    <Space size={2}>
                      <Tooltip title="编辑">
                        <Button size="small" type="text" icon={<EditOutlined />} onClick={() => openForm(it)} />
                      </Tooltip>
                      <Tooltip title="删除">
                        <Button size="small" type="text" danger icon={<DeleteOutlined />} onClick={() => askDelete(it)} />
                      </Tooltip>
                    </Space>
                  </div>
                  <div className="srv-snippet-cmd mono selectable">{it.command}</div>
                  {it.description && <div className="muted-small">{it.description}</div>}
                  <div className="srv-snippet-actions">
                    <Button size="small" icon={<SendOutlined />} onClick={() => onSend(it.command, false)}>
                      仅填入
                    </Button>
                    <Button
                      size="small"
                      type={it.autoEnter ? "primary" : "default"}
                      icon={<EnterOutlined />}
                      onClick={() => onSend(it.command, true)}
                    >
                      发送并执行
                    </Button>
                  </div>
                </div>
              ))}
            </div>
          )}
        </Space>
      </Drawer>

      <Modal
        open={Boolean(editing)}
        title={editing === "new" ? "新增快捷命令" : "编辑快捷命令"}
        onCancel={() => setEditing(null)}
        onOk={submitForm}
        okText="保存"
        cancelText="取消"
        width={480}
        destroyOnHidden
      >
        <Form form={form} layout="vertical">
          <div className="srv-form-row">
            <Form.Item label="名称" name="name" rules={[{ required: true, message: "请输入名称" }]} style={{ flex: 1.4 }}>
              <Input placeholder="例如：查看 Nginx 日志" />
            </Form.Item>
            <Form.Item label="分组" name="groupName" style={{ flex: 1 }}>
              <AutoComplete placeholder="系统诊断 / 容器" options={groups.map((g) => ({ value: g }))} />
            </Form.Item>
          </div>
          <Form.Item label="命令内容" name="command" rules={[{ required: true, message: "请输入命令" }]}>
            <Input.TextArea rows={3} className="mono" placeholder="例如：tail -n 50 /var/log/nginx/error.log" />
          </Form.Item>
          <Form.Item label="说明（可选）" name="description">
            <Input placeholder="一句话说明用途或注意事项" />
          </Form.Item>
          <Form.Item label="默认高亮「发送并执行」" name="autoEnter" valuePropName="checked" extra="高风险命令建议关闭，避免手误直接回车执行">
            <Switch />
          </Form.Item>
        </Form>
      </Modal>
    </>
  );
}
