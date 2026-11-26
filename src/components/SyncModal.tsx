// 项目的 GitHub 同步弹窗：
// - 还没有远程仓库：上传到 GitHub（创建仓库 + 提交全部文件 + 推送）
// - 已有远程仓库：提交并推送 / 只提交 / 推送 / 拉取
import { Alert, App, Button, Checkbox, Descriptions, Input, Modal, Radio, Space, Spin, Tag, Typography } from "antd";
import { CloudDownloadOutlined, CloudUploadOutlined, GithubOutlined, ReloadOutlined } from "@ant-design/icons";
import { useCallback, useEffect, useState } from "react";
import { api, errText, type GitInfo, type Project, type PublishPreview, type SyncAction } from "../api";
import { gitSummary, humanSize } from "../lib/format";
import { useStore } from "../store";
import { IdentityForm } from "./IdentityForm";
import { GitHubLoginButton } from "./GitHubLogin";
import { useNav } from "../nav";
import { Chip, FILE_TONE } from "./Chips";

const STATUS_LABEL: Record<string, string> = { A: "新增", M: "修改", D: "删除", R: "重命名", C: "复制", T: "类型", "?": "新文件", U: "冲突" };

function defaultMessage(): string {
  const d = new Date();
  const pad = (n: number) => String(n).padStart(2, "0");
  return `更新 ${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

function FilesPreview({ pv }: { pv: PublishPreview["pending"] }) {
  if (pv.total === 0) return <Typography.Text type="secondary">没有未提交的改动</Typography.Text>;
  return (
    <div>
      <Typography.Text type="secondary">
        共 {pv.total} 个文件，{humanSize(pv.totalBytes)}
        {pv.total > pv.files.length ? `（只列出前 ${pv.files.length} 个）` : ""}
      </Typography.Text>
      <div className="sync-files">
        {pv.files.map((f) => (
          <div key={f.path} className="git-file">
            <Chip dot={FILE_TONE[f.status] ?? "neutral"} className="git-file-status">
              {STATUS_LABEL[f.status] ?? f.status}
            </Chip>
            <Typography.Text className="git-file-path" ellipsis={{ tooltip: f.path }}>
              {f.path}
            </Typography.Text>
          </div>
        ))}
      </div>
    </div>
  );
}

export function SyncModal({ project, onClose }: { project: Project | null; onClose: () => void }) {
  const store = useStore();
  const nav = useNav();
  const { message } = App.useApp();
  const gh = store.github;
  const [pv, setPv] = useState<PublishPreview | null>(null);
  const [info, setInfo] = useState<GitInfo | undefined>(undefined);
  const [loading, setLoading] = useState(false);
  const [busy, setBusy] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [needIdentity, setNeedIdentity] = useState(false);
  // 发布表单
  const [repoName, setRepoName] = useState("");
  const [desc, setDesc] = useState("");
  const [priv, setPriv] = useState(true);
  const [withIgnore, setWithIgnore] = useState(true);
  const [msg, setMsg] = useState("");

  const hasRemote = !!(info?.remote ?? pv?.pending.remote);
  const open = project !== null;

  const load = useCallback(
    async (ignore = withIgnore) => {
      if (!project) return;
      setLoading(true);
      setError(null);
      try {
        const [p] = await Promise.all([api.githubPending(project.id, ignore), store.refreshGit([project.id])]);
        setPv(p);
        setRepoName((n) => n || p.suggestedName);
      } catch (e) {
        setError(errText(e));
      } finally {
        setLoading(false);
      }
    },
    [project, withIgnore, store],
  );

  useEffect(() => {
    if (!project) return;
    setPv(null);
    setRepoName("");
    setDesc(project.notes.split("\n")[0]?.slice(0, 200) ?? "");
    setPriv(true);
    setWithIgnore(true);
    setNeedIdentity(false);
    setMsg("");
    load(true);
    if (!store.github) store.reloadGithub();
  }, [project?.id]); // eslint-disable-line react-hooks/exhaustive-deps

  useEffect(() => {
    if (project) setInfo(store.git[project.id]);
  }, [project, store.git]);

  const handle = async (label: string, fn: () => Promise<string>) => {
    setBusy(label);
    setError(null);
    try {
      const r = await fn();
      message.success(r);
      setMsg("");
      await store.reloadProjects();
      await load();
      return true;
    } catch (e) {
      const t = errText(e);
      if (t.includes("IDENTITY_MISSING")) setNeedIdentity(true);
      else setError(t);
      await load();
      return false;
    } finally {
      setBusy(null);
    }
  };

  const sync = (a: SyncAction, label: string) => handle(label, () => api.githubSync(project!.id, a, msg.trim() || defaultMessage()));

  const publish = async () => {
    const ok = await handle("publish", () =>
      api.githubPublish(project!.id, {
        repoName: repoName.trim(),
        description: desc,
        private: priv,
        message: msg.trim() || "初始提交",
        writeGitignore: withIgnore,
      }),
    );
    if (ok) store.refreshGit([project!.id]);
  };

  const tooBig = pv?.pending.large.filter((f) => f.size > 100 * 1024 * 1024) ?? [];
  const s = gitSummary(info);

  let body;
  if (!gh) body = <Spin />;
  else if (!gh.ghInstalled)
    body = (
      <Alert
        type="warning"
        showIcon
        title="需要先安装 GitHub CLI（gh）"
        description={
          <span>
            在终端运行 <Typography.Text code>winget install GitHub.cli</Typography.Text>，装好后重启本程序。程序通过 gh 使用你的 GitHub 登录，不会自己保存密码或 token。
          </span>
        }
      />
    );
  else if (!gh.loggedIn)
    body = (
      <Alert
        type="info"
        showIcon
        title="还没有登录 GitHub"
        description={
          <Space orientation="vertical">
            <span>点击下面的按钮，会显示一个验证码并打开浏览器，在浏览器里授权后自动完成登录。</span>
            <GitHubLoginButton />
          </Space>
        }
      />
    );
  else if (!pv) body = loading ? <Spin /> : null;
  else if (!hasRemote)
    body = (
      <Space orientation="vertical" style={{ width: "100%" }} size="middle">
        <Typography.Text>
          在 <b>{gh.login}</b> 账号下创建一个新仓库，把这个项目的全部文件提交并上传。
          {!pv.pending.isRepo && "项目还不是 Git 仓库，会先初始化。"}
        </Typography.Text>
        <Space.Compact style={{ width: "100%" }}>
          <Input addonBefore={`github.com/${gh.login}/`} value={repoName} onChange={(e) => setRepoName(e.target.value)} placeholder="仓库名" />
        </Space.Compact>
        <Input value={desc} onChange={(e) => setDesc(e.target.value)} placeholder="仓库简介（可选）" />
        <Radio.Group value={priv} onChange={(e) => setPriv(e.target.value)}>
          <Radio value={true}>私有（只有你能看到）</Radio>
          <Radio value={false}>公开（所有人可见）</Radio>
        </Radio.Group>
        <Input value={msg} onChange={(e) => setMsg(e.target.value)} placeholder="提交说明，默认“初始提交”" />
        {!pv.pending.hasGitignore && (
          <Checkbox
            checked={withIgnore}
            onChange={(e) => {
              setWithIgnore(e.target.checked);
              load(e.target.checked);
            }}
          >
            生成 .gitignore，排除 node_modules、.venv、target、.env 等不该上传的文件（按技术栈：{project?.stacks.join("、") || "通用"}）
          </Checkbox>
        )}
        {pv.pending.large.length > 0 && (
          <Alert
            type={tooBig.length ? "error" : "warning"}
            showIcon
            action={
              <Button
                size="small"
                onClick={() => {
                  const id = project!.id;
                  onClose();
                  nav.release(id);
                }}
              >
                改为发布 Release
              </Button>
            }
            title={
              tooBig.length
                ? "有文件超过 100 MB，仓库不接受。构建产物（exe、安装包）应该作为 Release 附件上传"
                : "有较大的文件，上传会比较慢。如果是构建产物，建议作为 Release 附件上传"
            }
            description={pv.pending.large.slice(0, 5).map((f) => (
              <div key={f.path}>
                {f.path}（{humanSize(f.size)}）
              </div>
            ))}
          />
        )}
        <div>
          <Typography.Text strong>将要上传的文件</Typography.Text>
          <FilesPreview pv={pv.pending} />
        </div>
        {!priv && pv.pending.files.some((f) => /(^|\/)\.env($|\.)/.test(f.path)) && (
          <Alert type="error" showIcon title="文件里有 .env，可能包含密码或密钥。公开仓库请务必先把它排除。" />
        )}
      </Space>
    );
  else
    body = (
      <Space orientation="vertical" style={{ width: "100%" }} size="middle">
        <Descriptions size="small" column={1} bordered>
          <Descriptions.Item label="远程仓库">
            <Typography.Link onClick={() => api.githubOpenWeb(project!.id).catch((e) => message.error(errText(e)))}>{info?.remote ?? pv.pending.remote}</Typography.Link>
          </Descriptions.Item>
          <Descriptions.Item label="当前分支">
            {s ? (
              <Space>
                {s.branch}
                <Typography.Text type={s.clean ? "success" : "warning"}>{s.marks}</Typography.Text>
                {info?.upstream ? <Typography.Text type="secondary">跟踪 {info.upstream}</Typography.Text> : <Tag>没有远程分支，推送时会创建</Tag>}
              </Space>
            ) : (
              "—"
            )}
          </Descriptions.Item>
        </Descriptions>
        {info && info.behind > 0 && <Alert type="warning" showIcon title={`远程有 ${info.behind} 个新提交，建议先拉取再推送`} />}
        <FilesPreview pv={pv.pending} />
        {tooBig.length > 0 && <Alert type="error" showIcon title={`${tooBig[0].path} 超过 100 MB，GitHub 会拒收，请先加入 .gitignore`} />}
        <Input.TextArea
          value={msg}
          onChange={(e) => setMsg(e.target.value)}
          placeholder={`提交说明（留空则用“${defaultMessage()}”）`}
          autoSize={{ minRows: 2, maxRows: 5 }}
          disabled={pv.pending.total === 0}
        />
      </Space>
    );

  const ready = !!(gh?.loggedIn && pv);
  const footer = !ready
    ? [
        <Button key="c" onClick={onClose}>
          关闭
        </Button>,
      ]
    : !hasRemote
      ? [
          <Button key="c" onClick={onClose}>
            取消
          </Button>,
          <Button key="p" type="primary" icon={<CloudUploadOutlined />} loading={busy === "publish"} disabled={!repoName.trim() || tooBig.length > 0 || busy !== null} onClick={publish}>
            上传到 GitHub
          </Button>,
        ]
      : [
          <Button key="f" icon={<ReloadOutlined />} loading={busy === "fetch"} disabled={busy !== null} onClick={() => sync("fetch", "fetch")}>
            检查远程
          </Button>,
          <Button key="pl" icon={<CloudDownloadOutlined />} loading={busy === "pull"} disabled={busy !== null || !info?.upstream} onClick={() => sync("pull", "pull")}>
            拉取{info?.behind ? `（${info.behind}）` : ""}
          </Button>,
          <Button key="ps" loading={busy === "push"} disabled={busy !== null || (!!info?.upstream && !info.ahead)} onClick={() => sync("push", "push")}>
            推送{info?.ahead ? `（${info.ahead}）` : ""}
          </Button>,
          <Button key="cm" loading={busy === "commit"} disabled={busy !== null || pv.pending.total === 0 || tooBig.length > 0} onClick={() => sync("commit", "commit")}>
            只提交
          </Button>,
          <Button key="cp" type="primary" icon={<CloudUploadOutlined />} loading={busy === "commitPush"} disabled={busy !== null || pv.pending.total === 0 || tooBig.length > 0} onClick={() => sync("commitPush", "commitPush")}>
            提交并推送
          </Button>,
        ];

  return (
    <Modal
      open={open}
      title={
        <Space>
          <GithubOutlined />
          {hasRemote ? "同步到 GitHub" : "上传到 GitHub"}：{project?.name}
        </Space>
      }
      onCancel={busy ? undefined : onClose}
      closable={!busy}
      mask={{ closable: !busy }}
      width={680}
      footer={footer}
    >
      {needIdentity && (
        <Alert
          type="warning"
          showIcon
          style={{ marginBottom: 12 }}
          title="提交前需要设置 Git 提交身份"
          description={<IdentityForm onDone={() => setNeedIdentity(false)} />}
        />
      )}
      {error && <Alert type="error" showIcon closable onClose={() => setError(null)} style={{ marginBottom: 12, whiteSpace: "pre-wrap" }} title={error} />}
      <Spin spinning={loading && !!pv}>{body}</Spin>
    </Modal>
  );
}
