// 登录 GitHub：在后台运行 gh auth login，不弹终端。界面显示一次性验证码，浏览器授权后自动完成。
import { App, Button, Modal, Result, Space, Spin, Typography } from "antd";
import { CopyOutlined, GithubOutlined } from "@ant-design/icons";
import { listen } from "@tauri-apps/api/event";
import { invoke } from "@tauri-apps/api/core";
import { useEffect, useState } from "react";
import { api, errText } from "../api";
import { useStore } from "../store";

type LoginEvent = { stage: "code"; code: string; url: string } | { stage: "done"; ok: boolean; message: string };

export function GitHubLoginButton({ type = "primary" }: { type?: "primary" | "default" }) {
  const store = useStore();
  const { message } = App.useApp();
  const [open, setOpen] = useState(false);
  const [code, setCode] = useState<{ code: string; url: string } | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    const un = listen<LoginEvent>("github-login", async (e) => {
      const ev = e.payload;
      if (ev.stage === "code") {
        setCode({ code: ev.code, url: ev.url });
        navigator.clipboard.writeText(ev.code).catch(() => {});
      } else if (ev.ok) {
        await store.reloadGithub();
        setOpen(false);
        message.success("已登录 GitHub");
      } else {
        setError(ev.message);
      }
    });
    return () => {
      un.then((f) => f());
    };
  }, [store, message]);

  const start = async () => {
    setCode(null);
    setError(null);
    setOpen(true);
    try {
      await api.githubLogin();
    } catch (e) {
      setError(errText(e));
    }
  };

  const cancel = () => {
    invoke("github_login_cancel").catch(() => {});
    setOpen(false);
  };

  return (
    <>
      <Button type={type} icon={<GithubOutlined />} onClick={start}>
        登录 GitHub
      </Button>
      <Modal open={open} title="登录 GitHub" footer={null} onCancel={cancel} mask={{ closable: false }} width={460}>
        {error ? (
          <Result
            status="error"
            title="登录没有完成"
            subTitle={<span style={{ whiteSpace: "pre-wrap" }}>{error}</span>}
            extra={[
              <Button key="r" type="primary" onClick={start}>
                重试
              </Button>,
              <Button key="c" onClick={cancel}>
                关闭
              </Button>,
            ]}
          />
        ) : !code ? (
          <div style={{ textAlign: "center", padding: 32 }}>
            <Spin />
            <div style={{ marginTop: 12 }}>
              <Typography.Text type="secondary">正在向 GitHub 申请验证码…</Typography.Text>
            </div>
          </div>
        ) : (
          <Space orientation="vertical" style={{ width: "100%" }} size="middle">
            <Typography.Text>已在浏览器打开 GitHub 的验证页面。在页面里输入下面的验证码（已复制到剪贴板），然后点 Authorize：</Typography.Text>
            <div className="login-code selectable">{code.code}</div>
            <Space style={{ width: "100%", justifyContent: "center" }}>
              <Button icon={<CopyOutlined />} onClick={() => navigator.clipboard.writeText(code.code).then(() => message.success("已复制"))}>
                复制验证码
              </Button>
              <Button onClick={() => api.openUrl(code.url).catch((e) => message.error(errText(e)))}>浏览器没打开？手动打开</Button>
            </Space>
            <div style={{ textAlign: "center" }}>
              <Spin size="small" /> <Typography.Text type="secondary">等待你在浏览器里授权，完成后这里会自动关闭</Typography.Text>
            </div>
            <div style={{ textAlign: "right" }}>
              <Button onClick={cancel}>取消登录</Button>
            </div>
          </Space>
        )}
      </Modal>
    </>
  );
}
