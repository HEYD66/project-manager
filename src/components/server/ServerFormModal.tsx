// 新增 / 编辑服务器弹窗：支持密码、仅记本机私钥路径、加密存入便携库私钥三种认证方式。
import { App, AutoComplete, Button, Form, Input, InputNumber, Modal, Radio, Select, Space, Typography } from "antd";
import { FolderOpenOutlined } from "@ant-design/icons";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { useEffect, useState } from "react";
import { api, errText, type ServerAuthKind, type ServerItem, type ServerSaveReq } from "../../api";

export function ServerFormModal({
  open,
  editing,
  groups,
  allTags,
  onClose,
  onSaved,
}: {
  open: boolean;
  editing: ServerItem | null;
  groups: string[];
  allTags: string[];
  onClose: () => void;
  onSaved: (item: ServerItem) => void;
}) {
  const { message } = App.useApp();
  const [form] = Form.useForm<ServerSaveReq>();
  const [authKind, setAuthKind] = useState<ServerAuthKind>("password");
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    if (!open) return;
    if (editing) {
      setAuthKind(editing.authKind);
      form.setFieldsValue({
        id: editing.id,
        name: editing.name,
        groupName: editing.groupName,
        host: editing.host,
        port: editing.port,
        username: editing.username,
        authKind: editing.authKind,
        keyPath: editing.keyPath,
        password: "",
        keyContent: "",
        passphrase: "",
        keepSecret: true,
        tags: editing.tags,
        notes: editing.notes,
      });
    } else {
      setAuthKind("password");
      form.resetFields();
      form.setFieldsValue({
        port: 22,
        username: "root",
        authKind: "password",
        groupName: groups[0] ?? "",
        tags: [],
        notes: "",
        keepSecret: false,
      });
    }
  }, [open, editing, form, groups]);

  const pickKeyFile = async () => {
    try {
      const defaultPath = await api.serverPickKeyDir().catch(() => undefined);
      const picked = await openDialog({
        title: "选择 SSH 私钥文件",
        multiple: false,
        directory: false,
        defaultPath,
      });
      if (typeof picked === "string" && picked) {
        if (authKind === "key_path") {
          form.setFieldValue("keyPath", picked);
        } else {
          const pem = await api.serverReadKeyFile(picked);
          form.setFieldValue("keyContent", pem);
          message.info("已载入所选私钥文件，保存后将加密写入便携数据库");
        }
      }
    } catch (e) {
      message.error(errText(e));
    }
  };

  const submit = async () => {
    try {
      const vals = await form.validateFields();
      setBusy(true);
      const saved = await api.serverSave({
        ...vals,
        id: editing?.id ?? null,
        authKind,
        keepSecret: editing ? true : false,
        tags: vals.tags ?? [],
        notes: vals.notes ?? "",
        groupName: vals.groupName ?? "",
      });
      message.success(editing ? "已更新服务器配置" : "已添加服务器");
      onSaved(saved);
      onClose();
    } catch (e) {
      if (e && typeof e === "object" && "errorFields" in e) return;
      message.error(errText(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <Modal
      open={open}
      title={editing ? `编辑服务器 · ${editing.name}` : "添加服务器"}
      onCancel={onClose}
      onOk={submit}
      okText="保存"
      cancelText="取消"
      confirmLoading={busy}
      width={560}
      destroyOnHidden
    >
      <Form form={form} layout="vertical" size="middle">
        <div className="srv-form-row">
          <Form.Item label="名称" name="name" rules={[{ required: true, message: "请填写易识别的名称" }]} style={{ flex: 1.3 }}>
            <Input placeholder="例如：华东生产 API 主节点" />
          </Form.Item>
          <Form.Item label="分组" name="groupName" style={{ flex: 1 }}>
            <AutoComplete
              placeholder="例如：生产集群"
              options={groups.map((g) => ({ value: g }))}
              allowClear
            />
          </Form.Item>
        </div>

        <div className="srv-form-row">
          <Form.Item label="主机地址" name="host" rules={[{ required: true, message: "请输入 IP 或域名" }]} style={{ flex: 2 }}>
            <Input className="mono" placeholder="192.168.1.10 或 example.com" />
          </Form.Item>
          <Form.Item label="端口" name="port" rules={[{ required: true, message: "必填" }]} style={{ width: 96 }}>
            <InputNumber min={1} max={65535} style={{ width: "100%" }} />
          </Form.Item>
          <Form.Item label="用户名" name="username" rules={[{ required: true, message: "请输入用户名" }]} style={{ flex: 1 }}>
            <Input className="mono" placeholder="root" />
          </Form.Item>
        </div>

        <Form.Item label="认证方式" style={{ marginBottom: 10 }}>
          <Radio.Group
            value={authKind}
            onChange={(e) => {
              setAuthKind(e.target.value);
              form.setFieldValue("authKind", e.target.value);
            }}
            optionType="button"
            options={[
              { value: "password", label: "密码" },
              { value: "key_embedded", label: "便携加密私钥（推荐）" },
              { value: "key_path", label: "仅记本机私钥路径" },
            ]}
          />
        </Form.Item>

        {authKind === "password" && (
          <Form.Item
            label="登录密码"
            name="password"
            extra={editing?.hasSecret ? "已加密保存原密码；留空表示保持不变" : "将用主密码 AES-256-GCM 加密后写入本地数据库"}
          >
            <Input.Password placeholder={editing?.hasSecret ? "留空则保留原密码" : "输入 SSH 登录密码"} />
          </Form.Item>
        )}

        {authKind === "key_embedded" && (
          <>
            <Form.Item
              label={
                <Space size={8}>
                  <span>SSH 私钥内容</span>
                  <Button size="small" type="link" icon={<FolderOpenOutlined />} onClick={pickKeyFile} style={{ padding: 0, height: "auto" }}>
                    从 ~/.ssh 导入文件
                  </Button>
                </Space>
              }
              name="keyContent"
              extra={editing?.hasSecret && editing.authKind === "key_embedded" ? "已加密存入便携库；留空表示保持原私钥不变" : "私钥内容加密存入便携数据库，拷贝到其他电脑也可直接连接"}
            >
              <Input.TextArea rows={3} className="mono" placeholder="粘贴私钥全文或点击上方从 ~/.ssh 导入" />
            </Form.Item>
            <Form.Item label="私钥口令（Passphrase，无则留空）" name="passphrase">
              <Input.Password placeholder="私钥有加密口令时填写" />
            </Form.Item>
          </>
        )}

        {authKind === "key_path" && (
          <>
            <Form.Item label="本机私钥路径" name="keyPath" rules={[{ required: true, message: "请选择或填写私钥文件路径" }]}>
              <Input
                className="mono"
                placeholder="C:\Users\你的用户名\.ssh\id_ed25519"
                suffix={
                  <Button size="small" type="text" icon={<FolderOpenOutlined />} onClick={pickKeyFile}>
                    浏览
                  </Button>
                }
              />
            </Form.Item>
            <Form.Item label="私钥口令（Passphrase，无则留空）" name="passphrase">
              <Input.Password placeholder="私钥有加密口令时填写（同样加密保存）" />
            </Form.Item>
          </>
        )}

        <Form.Item label="标签" name="tags" style={{ marginBottom: 10 }}>
          <Select
            mode="tags"
            placeholder="输入回车添加标签，如：Ubuntu、核心、内网"
            options={allTags.map((t) => ({ value: t, label: t }))}
          />
        </Form.Item>

        <Form.Item label="备注" name="notes" style={{ marginBottom: 4 }}>
          <Input.TextArea rows={2} placeholder="记录承载的服务、关键路径或操作注意事项" />
        </Form.Item>
        <Typography.Text type="secondary" style={{ fontSize: 12 }}>
          导出服务器清单 JSON 时会自动脱敏，不包含密码、私钥内容和口令。
        </Typography.Text>
      </Form>
    </Modal>
  );
}
