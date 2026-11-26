// GitHub 页：账号与提交身份、仓库列表（标出已在本地的）、克隆到本地。
import { Alert, App, Avatar, Button, Card, Empty, Input, Modal, Space, Table, Tag, Tooltip, Typography } from "antd";
import { CloudDownloadOutlined, FolderOpenOutlined, GithubOutlined, LockOutlined, LogoutOutlined, ReloadOutlined } from "@ant-design/icons";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { useCallback, useEffect, useMemo, useState } from "react";
import { api, errText, type GitHubRepo, type Project } from "../api";
import { IdentityForm } from "../components/IdentityForm";
import { GitHubLoginButton } from "../components/GitHubLogin";
import { joinPath, relativeTime } from "../lib/format";
import { useNav } from "../nav";
import { useStore } from "../store";

/** 项目的远程地址对应的 owner/name（小写），用来判断仓库是否已在本地 */
function remoteKey(remote: string | null): string | null {
  if (!remote) return null;
  const m = remote.trim().match(/github\.com[/:]([^/]+)\/([^/]+?)(\.git)?\/?$/i);
  return m ? `${m[1]}/${m[2]}`.toLowerCase() : null;
}

export function GitHubPage() {
  const store = useStore();
  const nav = useNav();
  const { message, modal } = App.useApp();
  const gh = store.github;
  const [repos, setRepos] = useState<GitHubRepo[] | null>(null);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [q, setQ] = useState("");
  const [clone, setClone] = useState<{ repo: GitHubRepo; parent: string; folder: string } | null>(null);
  const [cloning, setCloning] = useState(false);

  const loadRepos = useCallback(async () => {
    setLoading(true);
    setError(null);
    try {
      setRepos(await api.githubRepos());
    } catch (e) {
      setError(errText(e));
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    if (gh?.loggedIn && repos === null) loadRepos();
  }, [gh?.loggedIn, repos, loadRepos]);

  const local = useMemo(() => {
    const m = new Map<string, Project>();
    for (const p of store.projects) {
      const k = remoteKey(p.gitRemote);
      if (k) m.set(k, p);
    }
    return m;
  }, [store.projects]);

  const shown = useMemo(() => {
    const t = q.trim().toLowerCase();
    return (repos ?? []).filter((r) => !t || r.nameWithOwner.toLowerCase().includes(t) || (r.description ?? "").toLowerCase().includes(t));
  }, [repos, q]);

  const startClone = async (repo: GitHubRepo) => {
    const root = await api.newProjectRoot();
    setClone({ repo, parent: root.path, folder: repo.name });
  };

  const doClone = async () => {
    if (!clone) return;
    setCloning(true);
    try {
      const p = await api.githubClone(clone.repo.nameWithOwner, clone.parent, clone.folder);
      await store.reloadProjects();
      store.refreshGit([p.id]);
      message.success(`已克隆到 ${p.path}`);
      setClone(null);
    } catch (e) {
      message.error(errText(e));
    } finally {
      setCloning(false);
    }
  };

  const logout = () =>
    modal.confirm({
      title: "退出 GitHub 登录？",
      content: "会退出 GitHub CLI（gh）的登录，其他使用 gh 的程序也会一起退出。",
      okText: "退出",
      cancelText: "取消",
      onOk: async () => {
        try {
          await api.githubLogout();
          setRepos(null);
          await store.reloadGithub();
        } catch (e) {
          message.error(errText(e));
        }
      },
    });

  if (!gh) return <div className="page-scroll">正在读取 GitHub 账号…</div>;

  return (
    <div className="page-scroll">
      <Space orientation="vertical" size="middle" style={{ width: "100%" }}>
        <Card size="small" title="GitHub 账号">
          {!gh.ghInstalled ? (
            <Alert
              type="warning"
              showIcon
              title="需要安装 GitHub CLI（gh）"
              description={
                <span>
                  在终端运行 <Typography.Text code>winget install GitHub.cli</Typography.Text>，然后重启本程序。程序通过 gh 使用你的登录，不会自己保存密码或 token。
                </span>
              }
            />
          ) : !gh.loggedIn ? (
            <Space orientation="vertical">
              <Typography.Text>还没有登录。点击“登录 GitHub”会显示一个验证码并打开浏览器，在浏览器里输入验证码、点 Authorize 即可。</Typography.Text>
              {gh.error && <Typography.Text type="secondary">{gh.error}</Typography.Text>}
              <GitHubLoginButton />
            </Space>
          ) : (
            <Space style={{ width: "100%", justifyContent: "space-between" }} wrap>
              <Space>
                <Avatar size={44} src={gh.avatarUrl} icon={<GithubOutlined />} />
                <div>
                  <div>
                    <Typography.Text strong>{gh.name || gh.login}</Typography.Text> <Typography.Text type="secondary">@{gh.login}</Typography.Text>
                  </div>
                  <Typography.Link onClick={() => api.openUrl(gh.htmlUrl)}>{gh.htmlUrl}</Typography.Link>
                </div>
              </Space>
              <Space>
                <Button icon={<ReloadOutlined />} onClick={() => store.reloadGithub()}>
                  刷新
                </Button>
                <Button icon={<LogoutOutlined />} onClick={logout}>
                  退出登录
                </Button>
              </Space>
            </Space>
          )}
        </Card>

        <Card size="small" title="Git 提交身份">
          {!gh.gitName || !gh.gitEmail ? (
            <Alert type="warning" showIcon style={{ marginBottom: 8 }} title="还没有设置提交身份，提交代码前需要先设置" />
          ) : (
            <Typography.Paragraph type="secondary" style={{ marginBottom: 8 }}>
              当前：{gh.gitName} &lt;{gh.gitEmail}&gt;
            </Typography.Paragraph>
          )}
          <IdentityForm />
        </Card>

        {gh.loggedIn && (
          <Card
            size="small"
            title={`我的仓库${repos ? `（${repos.length}）` : ""}`}
            extra={
              <Space>
                <Input.Search allowClear placeholder="搜索仓库" value={q} onChange={(e) => setQ(e.target.value)} style={{ width: 220 }} />
                <Button icon={<ReloadOutlined />} loading={loading} onClick={loadRepos} />
              </Space>
            }
          >
            {error && <Alert type="error" showIcon title={error} style={{ marginBottom: 8, whiteSpace: "pre-wrap" }} />}
            <Table<GitHubRepo>
              rowKey="nameWithOwner"
              size="small"
              loading={loading}
              dataSource={shown}
              pagination={{ pageSize: 50, hideOnSinglePage: true }}
              locale={{ emptyText: <Empty description="没有仓库" /> }}
              columns={[
                {
                  title: "仓库",
                  key: "name",
                  render: (_, r) => (
                    <div>
                      <Space size={4}>
                        <Typography.Link onClick={() => api.openUrl(r.url)}>{r.nameWithOwner}</Typography.Link>
                        {r.isPrivate && (
                          <Tag icon={<LockOutlined />} bordered={false}>
                            私有
                          </Tag>
                        )}
                        {r.isFork && <Tag bordered={false}>Fork</Tag>}
                      </Space>
                      {r.description && (
                        <div>
                          <Typography.Text type="secondary" style={{ fontSize: 12 }}>
                            {r.description}
                          </Typography.Text>
                        </div>
                      )}
                    </div>
                  ),
                },
                { title: "更新", dataIndex: "updatedAt", width: 100, render: (d: string) => relativeTime(d) },
                {
                  title: "本地",
                  key: "local",
                  width: 220,
                  render: (_, r) => {
                    const p = local.get(r.nameWithOwner.toLowerCase());
                    return p ? (
                      <Space>
                        <Tooltip title={p.path}>
                          <Tag color="success">已在本地：{p.name}</Tag>
                        </Tooltip>
                        <Button size="small" onClick={() => nav.browse(p.id, "git")}>
                          查看
                        </Button>
                      </Space>
                    ) : (
                      <Button size="small" icon={<CloudDownloadOutlined />} onClick={() => startClone(r)}>
                        克隆到本地
                      </Button>
                    );
                  },
                },
              ]}
            />
          </Card>
        )}
      </Space>

      <Modal
        open={!!clone}
        title={`克隆 ${clone?.repo.nameWithOwner ?? ""}`}
        okText="克隆"
        cancelText="取消"
        confirmLoading={cloning}
        okButtonProps={{ disabled: !clone?.parent.trim() || !clone?.folder.trim() }}
        onOk={doClone}
        onCancel={() => !cloning && setClone(null)}
      >
        {clone && (
          <Space orientation="vertical" style={{ width: "100%" }}>
            <Typography.Text>放在哪个文件夹下</Typography.Text>
            <Space.Compact style={{ width: "100%" }}>
              <Input value={clone.parent} onChange={(e) => setClone({ ...clone, parent: e.target.value })} placeholder="例如 D:\Projects" />
              <Button
                icon={<FolderOpenOutlined />}
                onClick={async () => {
                  const d = await openDialog({ directory: true });
                  if (typeof d === "string") setClone({ ...clone, parent: d });
                }}
              />
            </Space.Compact>
            <Typography.Text>文件夹名</Typography.Text>
            <Input value={clone.folder} onChange={(e) => setClone({ ...clone, folder: e.target.value })} />
            <Typography.Text type="secondary">
              将克隆到：{clone.parent && clone.folder ? <Typography.Text code>{joinPath(clone.parent.trim(), clone.folder.trim())}</Typography.Text> : "—"}
            </Typography.Text>
            <Typography.Text type="secondary">克隆完成后会自动登记到项目列表。</Typography.Text>
          </Space>
        )}
      </Modal>
    </div>
  );
}
