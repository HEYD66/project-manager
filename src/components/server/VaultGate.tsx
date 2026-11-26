// 主密码保险库门控与安全管理：首次设置主密码、按需解锁、修改主密码、重置保险库。
import { Alert, App, Button, Form, Input, Modal, Select, Space, Typography } from "antd";
import { KeyOutlined, LockOutlined, SafetyCertificateOutlined, UnlockOutlined, WarningOutlined } from "@ant-design/icons";
import { useState } from "react";
import { api, errText, type ServerVaultStatus } from "../../api";

const IDLE_OPTIONS = [
  { value: 15, label: "空闲 15 分钟自动锁定" },
  { value: 30, label: "空闲 30 分钟自动锁定（推荐）" },
  { value: 60, label: "空闲 60 分钟自动锁定" },
  { value: 0, label: "仅手动锁定" },
];

export function VaultGate({
  status,
  onChanged,
}: {
  status: ServerVaultStatus;
  onChanged: (next: ServerVaultStatus) => void;
}) {
  const { message, modal } = App.useApp();
  const [password, setPassword] = useState("");
  const [confirm, setConfirm] = useState("");
  const [idleMinutes, setIdleMinutes] = useState(status.idleLockMinutes || 30);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const handleInit = async () => {
    setError(null);
    if (password.length < 4) {
      setError("主密码至少 4 位字符");
      return;
    }
    if (password !== confirm) {
      setError("两次输入的主密码不一致");
      return;
    }
    setBusy(true);
    try {
      const next = await api.serverVaultInit(password, idleMinutes);
      setPassword("");
      setConfirm("");
      message.success("保险库已启用并解锁");
      onChanged(next);
    } catch (e) {
      setError(errText(e));
    } finally {
      setBusy(false);
    }
  };

  const handleUnlock = async () => {
    setError(null);
    if (!password) {
      setError("请输入主密码");
      return;
    }
    setBusy(true);
    try {
      const next = await api.serverVaultUnlock(password);
      setPassword("");
      message.success("已解锁服务器保险库");
      onChanged(next);
    } catch (e) {
      setError(errText(e));
    } finally {
      setBusy(false);
    }
  };

  const askReset = () => {
    modal.confirm({
      title: "忘记主密码并重置保险库？",
      icon: <WarningOutlined style={{ color: "var(--err)" }} />,
      width: 480,
      okText: "确认清空凭证并重置",
      okButtonProps: { danger: true },
      cancelText: "取消",
      content: (
        <Space orientation="vertical" size={8} style={{ width: "100%" }}>
          <div>重置会清空所有已加密保存的服务器密码、私钥口令与入库私钥，并允许你重新设置主密码。</div>
          <Alert
            type="info"
            showIcon
            title={`已登记的 ${status.serverCount} 台服务器主机地址、分组和备注会保留，重设密码后逐台重新填写凭证即可。`}
          />
        </Space>
      ),
      onOk: async () => {
        try {
          const next = await api.serverVaultReset();
          setPassword("");
          setConfirm("");
          setError(null);
          message.warning("已重置保险库，请重新设置主密码");
          onChanged(next);
        } catch (e) {
          message.error(errText(e));
        }
      },
    });
  };

  return (
    <div className="srv-gate-wrap">
      <div className="srv-gate-card">
        <div className="srv-gate-head">
          <span className="srv-gate-badge">
            {status.initialized ? <LockOutlined /> : <SafetyCertificateOutlined />}
          </span>
          <div>
            <div className="srv-gate-title">
              {status.initialized ? "解锁服务器保险库" : "首次使用：设置主密码"}
            </div>
            <div className="muted-small">
              {status.initialized
                ? `已加密管理 ${status.serverCount} 台服务器，平时使用项目管理不会要求解锁`
                : "主密码用 Argon2id + AES-256-GCM 加密服务器密码与私钥，拷贝便携目录到其他电脑输入同一主密码即可解密"}
            </div>
          </div>
        </div>

        {error && <Alert type="error" showIcon title={error} style={{ marginBottom: 14 }} />}

        {status.initialized ? (
          <Form layout="vertical" onFinish={handleUnlock}>
            <Form.Item label="主密码" style={{ marginBottom: 14 }}>
              <Input.Password
                autoFocus
                size="large"
                prefix={<KeyOutlined />}
                placeholder="输入主密码解锁"
                value={password}
                onChange={(e) => setPassword(e.target.value)}
              />
            </Form.Item>
            <div className="srv-gate-actions">
              <Button type="link" size="small" onClick={askReset} style={{ paddingInline: 0 }}>
                忘记主密码？重置保险库
              </Button>
              <Button type="primary" htmlType="submit" icon={<UnlockOutlined />} loading={busy}>
                解锁
              </Button>
            </div>
          </Form>
        ) : (
          <Form layout="vertical" onFinish={handleInit}>
            <Form.Item label="设置主密码" required style={{ marginBottom: 12 }}>
              <Input.Password
                autoFocus
                prefix={<KeyOutlined />}
                placeholder="至少 4 位，建议字母与数字组合"
                value={password}
                onChange={(e) => setPassword(e.target.value)}
              />
            </Form.Item>
            <Form.Item label="确认主密码" required style={{ marginBottom: 12 }}>
              <Input.Password
                prefix={<KeyOutlined />}
                placeholder="再次输入主密码"
                value={confirm}
                onChange={(e) => setConfirm(e.target.value)}
              />
            </Form.Item>
            <Form.Item label="空闲自动锁定" style={{ marginBottom: 16 }}>
              <Select value={idleMinutes} onChange={setIdleMinutes} options={IDLE_OPTIONS} />
            </Form.Item>
            <div className="srv-gate-actions">
              <Typography.Text type="secondary" style={{ fontSize: 12 }}>
                主密码不落盘、不上传；请妥善牢记
              </Typography.Text>
              <Button type="primary" htmlType="submit" icon={<SafetyCertificateOutlined />} loading={busy}>
                启用并进入
              </Button>
            </div>
          </Form>
        )}
      </div>
    </div>
  );
}

/** 修改主密码 & 空闲锁定设置弹窗 */
export function VaultSecurityModal({
  open,
  status,
  onClose,
  onChanged,
}: {
  open: boolean;
  status: ServerVaultStatus;
  onClose: () => void;
  onChanged: (next: ServerVaultStatus) => void;
}) {
  const { message } = App.useApp();
  const [idleMinutes, setIdleMinutes] = useState(status.idleLockMinutes);
  const [oldPwd, setOldPwd] = useState("");
  const [newPwd, setNewPwd] = useState("");
  const [confirm, setConfirm] = useState("");
  const [busy, setBusy] = useState(false);

  const saveIdle = async (val: number) => {
    setIdleMinutes(val);
    try {
      const next = await api.serverVaultSetIdle(val);
      onChanged(next);
      message.success("已更新自动锁定策略");
    } catch (e) {
      message.error(errText(e));
    }
  };

  const changePassword = async () => {
    if (!oldPwd || !newPwd) {
      message.warning("请填写当前主密码和新主密码");
      return;
    }
    if (newPwd.length < 4) {
      message.warning("新主密码至少 4 位字符");
      return;
    }
    if (newPwd !== confirm) {
      message.warning("两次输入的新主密码不一致");
      return;
    }
    setBusy(true);
    try {
      await api.serverVaultChangePassword(oldPwd, newPwd);
      setOldPwd("");
      setNewPwd("");
      setConfirm("");
      message.success("主密码已修改，所有服务器凭证已重新加密");
      onClose();
    } catch (e) {
      message.error(errText(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <Modal open={open} title="保险库安全设置" onCancel={onClose} footer={null} width={460} destroyOnHidden>
      <Form layout="vertical">
        <Form.Item label="空闲自动锁定" extra="切到项目管理等其他页面期间若无服务器操作，到期后自动清空内存密钥">
          <Select value={idleMinutes} onChange={saveIdle} options={IDLE_OPTIONS} />
        </Form.Item>
        <div className="srv-sec-divider">修改主密码</div>
        <Form.Item label="当前主密码" style={{ marginBottom: 10 }}>
          <Input.Password value={oldPwd} onChange={(e) => setOldPwd(e.target.value)} placeholder="输入当前主密码" />
        </Form.Item>
        <Form.Item label="新主密码" style={{ marginBottom: 10 }}>
          <Input.Password value={newPwd} onChange={(e) => setNewPwd(e.target.value)} placeholder="输入新主密码（至少 4 位）" />
        </Form.Item>
        <Form.Item label="确认新主密码" style={{ marginBottom: 16 }}>
          <Input.Password value={confirm} onChange={(e) => setConfirm(e.target.value)} placeholder="再次输入新主密码" />
        </Form.Item>
        <div style={{ display: "flex", justifyContent: "flex-end", gap: 8 }}>
          <Button onClick={onClose}>关闭</Button>
          <Button type="primary" loading={busy} onClick={changePassword}>
            更新主密码
          </Button>
        </div>
      </Form>
    </Modal>
  );
}
