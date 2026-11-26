// SSH 主机指纹（TOFU）首次确认与指纹变更强警告弹窗。
import { Alert, Button, Descriptions, Modal, Space, Typography } from "antd";
import { SafetyOutlined, WarningOutlined } from "@ant-design/icons";
import type { HostKeyPrompt } from "../../api";

export function HostKeyModal({
  prompt,
  serverName,
  busy,
  onAccept,
  onCancel,
}: {
  prompt: HostKeyPrompt | null;
  serverName: string;
  busy: boolean;
  onAccept: (fingerprint: string) => void;
  onCancel: () => void;
}) {
  if (!prompt) return null;
  const changed = prompt.kind === "changed";

  return (
    <Modal
      open
      width={560}
      title={
        <Space>
          {changed ? (
            <WarningOutlined style={{ color: "var(--err)" }} />
          ) : (
            <SafetyOutlined style={{ color: "var(--accent)" }} />
          )}
          <span>{changed ? "警告：服务器主机指纹已变化" : "首次连接：确认服务器主机指纹"}</span>
        </Space>
      }
      onCancel={onCancel}
      footer={[
        <Button key="cancel" onClick={onCancel} disabled={busy}>
          取消连接
        </Button>,
        <Button
          key="ok"
          type="primary"
          danger={changed}
          loading={busy}
          onClick={() => onAccept(prompt.fingerprint)}
        >
          {changed ? "我已核实风险，信任新指纹并继续" : "信任此主机并继续连接"}
        </Button>,
      ]}
    >
      <Space orientation="vertical" size={12} style={{ width: "100%" }}>
        {changed ? (
          <Alert
            type="error"
            showIcon
            title="远程主机身份与上次记录不一致"
            description="如果该服务器近期重装了系统或更换了 SSH 密钥，这属于正常变化；否则可能存在网络劫持或中间人攻击，请先通过云厂商控制台核对指纹。"
          />
        ) : (
          <Alert
            type="info"
            showIcon
            title={`首次连接「${serverName}」，请核对主机指纹`}
            description="确认信任后，程序会将此指纹记录在本地数据库，后续连接自动校验通过。"
          />
        )}

        <Descriptions bordered size="small" column={1}>
          <Descriptions.Item label="目标地址">
            <span className="mono selectable">{prompt.hostPort}</span>
          </Descriptions.Item>
          <Descriptions.Item label="密钥算法">
            <span className="mono selectable">{prompt.keyType}</span>
          </Descriptions.Item>
          {changed && prompt.previousFingerprint && (
            <Descriptions.Item label="旧指纹">
              <Typography.Text type="secondary" className="mono selectable" style={{ wordBreak: "break-all" }}>
                {prompt.previousFingerprint}
              </Typography.Text>
            </Descriptions.Item>
          )}
          <Descriptions.Item label={changed ? "当前新指纹" : "主机指纹"}>
            <Typography.Text strong className="mono selectable" style={{ wordBreak: "break-all" }}>
              {prompt.fingerprint}
            </Typography.Text>
          </Descriptions.Item>
        </Descriptions>
      </Space>
    </Modal>
  );
}
