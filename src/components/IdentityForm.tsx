// 设置 Git 提交身份（user.name / user.email）。没有身份时 git commit 会失败。
import { App, Button, Input, Space, Typography } from "antd";
import { useEffect, useState } from "react";
import { api, errText } from "../api";
import { useStore } from "../store";

export function IdentityForm({ onDone }: { onDone?: () => void }) {
  const store = useStore();
  const { message } = App.useApp();
  const gh = store.github;
  const [name, setName] = useState("");
  const [email, setEmail] = useState("");
  const [saving, setSaving] = useState(false);

  useEffect(() => {
    setName(gh?.gitName || gh?.name || gh?.login || "");
    setEmail(gh?.gitEmail || gh?.noreplyEmail || "");
  }, [gh]);

  const save = async () => {
    setSaving(true);
    try {
      await api.gitSetIdentity(name, email);
      await store.reloadGithub();
      message.success("已设置提交身份");
      onDone?.();
    } catch (e) {
      message.error(errText(e));
    } finally {
      setSaving(false);
    }
  };

  return (
    <Space orientation="vertical" style={{ width: "100%" }}>
      <Space.Compact style={{ width: "100%" }}>
        <Input style={{ width: "35%" }} value={name} onChange={(e) => setName(e.target.value)} placeholder="名字" />
        <Input value={email} onChange={(e) => setEmail(e.target.value)} placeholder="邮箱" />
        <Button type="primary" loading={saving} onClick={save}>
          保存
        </Button>
      </Space.Compact>
      <Typography.Text type="secondary" style={{ fontSize: 12 }}>
        写入全局 Git 配置（git config --global），每次提交都会署这个名字和邮箱。
        {gh?.noreplyEmail && (
          <>
            {" "}
            推荐用 GitHub 隐私邮箱，不会公开你的真实邮箱：
            <Typography.Link onClick={() => setEmail(gh.noreplyEmail)}>{gh.noreplyEmail}</Typography.Link>
          </>
        )}
      </Typography.Text>
    </Space>
  );
}
