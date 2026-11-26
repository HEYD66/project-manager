// 发布 GitHub Release：选择仓库、填版本号和说明、选择要附带的构建产物（可把文件夹打包成 zip）。
import { Alert, App, Button, Checkbox, Divider, Empty, Input, Modal, Radio, Result, Select, Space, Spin, Tag, Typography } from "antd";
import { DeleteOutlined, GithubOutlined, PaperClipOutlined, PlusOutlined, RocketOutlined, StopOutlined } from "@ant-design/icons";
import { TaskLine } from "./TaskCenter";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { useEffect, useMemo, useState } from "react";
import { api, errText, type GitHubRepo, type Project, type ReleaseInfoResp } from "../api";
import { humanSize, relativeTime } from "../lib/format";
import { useNav } from "../nav";
import { useStore } from "../store";

const MAX_ASSET = 2 * 1024 * 1024 * 1024 - 1;
const TAG_RE = /^[A-Za-z0-9][A-Za-z0-9._\-/]{0,99}$/;
const baseName = (p: string) => p.split(/[\\/]/).pop() ?? p;

function suggestRepoName(name: string): string {
  const s = name.replace(/[^A-Za-z0-9._-]+/g, "-").replace(/-+/g, "-").replace(/^-|-$/g, "");
  return s || "my-release";
}

export function ReleaseModal({ project, onClose }: { project: Project | null; onClose: () => void }) {
  const store = useStore();
  const nav = useNav();
  const { message } = App.useApp();
  const gh = store.github;
  const [info, setInfo] = useState<ReleaseInfoResp | null>(null);
  const [loadErr, setLoadErr] = useState<string | null>(null);
  const [repos, setRepos] = useState<GitHubRepo[] | null>(null);
  const [repo, setRepo] = useState<string | null>(null);
  const [newRepo, setNewRepo] = useState<{ name: string; private: boolean; desc: string } | null>(null);
  const [creatingRepo, setCreatingRepo] = useState(false);

  const [tag, setTag] = useState("");
  const [title, setTitle] = useState("");
  const [notes, setNotes] = useState("");
  const [draft, setDraft] = useState(false);
  const [prerelease, setPrerelease] = useState(false);
  const [append, setAppend] = useState(false);
  const [picked, setPicked] = useState<string[]>([]);
  const [extra, setExtra] = useState<{ path: string; size: number | null }[]>([]);
  const [zipOn, setZipOn] = useState(false);
  const [zipName, setZipName] = useState("");
  const [excludeBrowser, setExcludeBrowser] = useState(true);

  const [taskId, setTaskId] = useState<number | null>(null);
  const [starting, setStarting] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const task = store.tasks.find((t) => t.id === taskId);
  const busy = starting || task?.status === "running";
  const doneUrl = task?.status === "done" ? task.url : null;

  useEffect(() => {
    if (!project) return;
    setInfo(null);
    setLoadErr(null);
    setError(null);
    setTaskId(null);
    setExtra([]);
    setZipOn(false);
    setDraft(false);
    setPrerelease(false);
    setAppend(false);
    setNotes("");
    setNewRepo(null);
    api
      .releaseInfo(project.id)
      .then((r) => {
        setInfo(r);
        setRepo(r.repo);
        setTag(r.suggestedTag);
        setTitle("");
        // 默认选中最近一次构建的产物：和最新文件相差 10 分钟以内的都算
        const times = r.artifacts.map((a) => (a.modified ? new Date(a.modified).getTime() : 0));
        const newest = Math.max(0, ...times);
        setPicked(r.artifacts.filter((_, i) => newest - times[i] <= 10 * 60 * 1000).map((a) => a.path));
        setZipName(baseName(r.projectPath));
        if (!r.fromRemote) api.githubRepos().then(setRepos).catch(() => setRepos([]));
      })
      .catch((e) => setLoadErr(errText(e)));
  }, [project?.id]); // eslint-disable-line react-hooks/exhaustive-deps

  const chooseRepo = async (r: string | null) => {
    setRepo(r);
    if (project) await api.releaseSetRepo(project.id, r).catch(() => {});
  };

  const createRepo = async () => {
    if (!project || !newRepo) return;
    setCreatingRepo(true);
    try {
      const full = await api.releaseCreateRepo(project.id, newRepo.name.trim(), newRepo.private, newRepo.desc);
      setRepo(full);
      setRepos((rs) => [{ name: newRepo.name, nameWithOwner: full, description: newRepo.desc, isPrivate: newRepo.private, isFork: false, url: `https://github.com/${full}`, updatedAt: new Date().toISOString() }, ...(rs ?? [])]);
      setNewRepo(null);
      message.success(`已创建仓库 ${full}`);
    } catch (e) {
      message.error(errText(e));
    } finally {
      setCreatingRepo(false);
    }
  };

  const addFiles = async () => {
    const f = await openDialog({ multiple: true, title: "选择要上传的文件" });
    if (!f) return;
    const list = (Array.isArray(f) ? f : [f]).filter((p) => !extra.some((x) => x.path === p) && !picked.includes(p));
    const sizes = await api.fileSizes(list);
    setExtra((x) => [...x, ...list.map((p, i) => ({ path: p, size: sizes[i] }))]);
  };

  // 汇总并检查附件
  const assets = useMemo(() => {
    const fromDetected = (info?.artifacts ?? []).filter((a) => picked.includes(a.path)).map((a) => ({ path: a.path, size: a.size as number | null }));
    return [...fromDetected, ...extra];
  }, [info, picked, extra]);
  const problems = useMemo(() => {
    const p: string[] = [];
    const names = new Map<string, number>();
    for (const a of assets) {
      const n = baseName(a.path).toLowerCase();
      names.set(n, (names.get(n) ?? 0) + 1);
      if (a.size === null) p.push(`找不到文件：${a.path}`);
      else if (a.size > MAX_ASSET) p.push(`${baseName(a.path)} 超过 2 GB，GitHub 不接受`);
      if (n.includes("#")) p.push(`文件名里不能有 #：${baseName(a.path)}`);
    }
    if (zipOn) {
      const zn = `${zipName.trim().replace(/\.zip$/i, "")}.zip`.toLowerCase();
      names.set(zn, (names.get(zn) ?? 0) + 1);
      if (!zipName.trim() || /[<>:"/\\|?*#]/.test(zipName)) p.push("zip 文件名不能为空，也不能包含 < > : \" / \\ | ? * #");
    }
    for (const [n, c] of names) if (c > 1) p.push(`有 ${c} 个附件都叫 ${n}，GitHub 要求附件名不重复`);
    if (!assets.length && !zipOn) p.push("请至少选择一个要上传的文件");
    return p;
  }, [assets, zipOn, zipName]);
  const total = assets.reduce((s, a) => s + (a.size ?? 0), 0);
  const tagExists = !!info?.releases.some((r) => r.tagName === tag.trim());
  const tagOk = TAG_RE.test(tag.trim()) && !tag.includes("..") && !/[./]$/.test(tag.trim());

  const publish = async () => {
    if (!project || !repo) return;
    setStarting(true);
    setError(null);
    try {
      const id = await api.releaseStart(
        project.id,
        {
          repo,
          tag: tag.trim(),
          title: title.trim(),
          notes,
          draft,
          prerelease,
          files: assets.map((a) => a.path),
          zipFolder: zipOn ? { path: info!.projectPath, name: zipName.trim(), excludeBrowser } : null,
          appendIfExists: append,
        },
      );
      setTaskId(id);
    } catch (e) {
      setError(errText(e));
    } finally {
      setStarting(false);
    }
  };

  // 任务失败或取消时，把原因显示在弹窗里，表单保留，可以改完再试
  useEffect(() => {
    if (task?.status === "failed") setError(task.error);
    if (task?.status === "done") store.reloadProjects();
  }, [task?.status]); // eslint-disable-line react-hooks/exhaustive-deps

  const open = project !== null;
  let body;
  if (!gh) body = <Spin />;
  else if (!gh.loggedIn)
    body = (
      <Alert
        type="info"
        showIcon
        title="还没有登录 GitHub"
        action={
          <Button
            onClick={() => {
              onClose();
              nav.setPage("github");
            }}
          >
            去登录
          </Button>
        }
      />
    );
  else if (loadErr) body = <Alert type="error" showIcon title={loadErr} />;
  else if (!info) body = <Spin style={{ display: "block", margin: 40 }} />;
  else if (doneUrl)
    body = (
      <Result
        status="success"
        title={draft ? "草稿已保存" : "已发布"}
        subTitle={doneUrl}
        extra={[
          <Button key="o" type="primary" icon={<GithubOutlined />} onClick={() => api.openUrl(doneUrl)}>
            在 GitHub 上查看
          </Button>,
          <Button key="c" onClick={onClose}>
            关闭
          </Button>,
        ]}
      />
    );
  else
    body = (
      <Space orientation="vertical" style={{ width: "100%" }} size="small">
        <Typography.Paragraph type="secondary" style={{ marginBottom: 4 }}>
          构建产物（exe、安装包、zip）作为 Release 的附件上传，不进入仓库的提交历史。单个附件最大 2 GB。
        </Typography.Paragraph>

        <Typography.Text strong>仓库</Typography.Text>
        {info.fromRemote ? (
          <Space>
            <Typography.Link onClick={() => api.openUrl(`https://github.com/${info.repo}`)}>{info.repo}</Typography.Link>
            <Typography.Text type="secondary">（项目关联的远程仓库）</Typography.Text>
          </Space>
        ) : newRepo ? (
          <Space orientation="vertical" style={{ width: "100%" }}>
            <Input addonBefore={`github.com/${gh.login}/`} value={newRepo.name} onChange={(e) => setNewRepo({ ...newRepo, name: e.target.value })} />
            <Input placeholder="仓库简介（可选）" value={newRepo.desc} onChange={(e) => setNewRepo({ ...newRepo, desc: e.target.value })} />
            <Space>
              <Radio.Group value={newRepo.private} onChange={(e) => setNewRepo({ ...newRepo, private: e.target.value })}>
                <Radio value={true}>私有</Radio>
                <Radio value={false}>公开</Radio>
              </Radio.Group>
              <Button type="primary" loading={creatingRepo} disabled={!/^[A-Za-z0-9._-]+$/.test(newRepo.name)} onClick={createRepo}>
                创建仓库
              </Button>
              <Button onClick={() => setNewRepo(null)}>取消</Button>
            </Space>
            <Typography.Text type="secondary" style={{ fontSize: 12 }}>
              新仓库里只有一个 README，项目文件不会被上传到仓库。私有仓库的 Release 也只有你能下载。
            </Typography.Text>
          </Space>
        ) : (
          <Space.Compact style={{ width: "100%" }}>
            <Select
              showSearch
              style={{ flex: 1 }}
              loading={repos === null}
              placeholder="选择用来发布的仓库"
              value={repo ?? undefined}
              onChange={(v) => chooseRepo(v)}
              options={(repos ?? []).map((r) => ({ value: r.nameWithOwner, label: `${r.nameWithOwner}${r.isPrivate ? "（私有）" : ""}` }))}
            />
            <Button icon={<PlusOutlined />} onClick={() => setNewRepo({ name: suggestRepoName(baseName(info.projectPath)), private: true, desc: info.projectName })}>
              新建仓库
            </Button>
          </Space.Compact>
        )}
        {info.releasesError && <Alert type="warning" showIcon title={info.releasesError} style={{ whiteSpace: "pre-wrap" }} />}
        {info.releases.length > 0 && (
          <Typography.Text type="secondary" style={{ fontSize: 12 }}>
            已有版本：
            {info.releases.slice(0, 6).map((r) => (
              <Tag key={r.tagName} color={r.isLatest ? "green" : r.isDraft ? "default" : undefined} bordered={false}>
                {r.tagName}
                {r.isDraft ? "（草稿）" : r.isPrerelease ? "（预发布）" : ""}
                {r.publishedAt ? ` · ${relativeTime(r.publishedAt)}` : ""}
              </Tag>
            ))}
          </Typography.Text>
        )}

        <Divider style={{ margin: "8px 0" }} />
        <Space style={{ width: "100%" }} styles={{ item: { flex: 1 } }}>
          <div>
            <Typography.Text strong>版本号</Typography.Text>
            <Input value={tag} onChange={(e) => setTag(e.target.value)} status={tag && !tagOk ? "error" : undefined} placeholder="例如 v1.0.0" />
          </div>
          <div>
            <Typography.Text strong>标题</Typography.Text>
            <Input value={title} onChange={(e) => setTitle(e.target.value)} placeholder={`默认和版本号相同`} />
          </div>
        </Space>
        {tag && !tagOk && <Typography.Text type="danger">版本号只能用字母、数字和 . _ - /，并以字母或数字开头</Typography.Text>}
        {tagExists && (
          <Checkbox checked={append} onChange={(e) => setAppend(e.target.checked)}>
            {tag.trim()} 已经存在：把附件追加到这个 Release（同名附件不会被覆盖）
          </Checkbox>
        )}
        <Input.TextArea value={notes} onChange={(e) => setNotes(e.target.value)} placeholder="更新说明（可选，支持 Markdown）" autoSize={{ minRows: 2, maxRows: 6 }} />
        <Space>
          <Checkbox checked={draft} onChange={(e) => setDraft(e.target.checked)}>
            保存为草稿（不公开）
          </Checkbox>
          <Checkbox checked={prerelease} onChange={(e) => setPrerelease(e.target.checked)}>
            标记为预发布
          </Checkbox>
        </Space>

        <Divider style={{ margin: "8px 0" }} />
        <Space style={{ justifyContent: "space-between", width: "100%" }}>
          <Typography.Text strong>
            <PaperClipOutlined /> 附件
          </Typography.Text>
          <Button size="small" icon={<PlusOutlined />} onClick={addFiles}>
            添加文件…
          </Button>
        </Space>
        {info.artifacts.length === 0 && extra.length === 0 ? (
          <Empty image={Empty.PRESENTED_IMAGE_SIMPLE} description="没有在项目里找到构建产物，可以手动添加文件，或把整个文件夹打包成 zip" style={{ margin: 4 }} />
        ) : (
          <div className="sync-files">
            {info.artifacts.map((a) => (
              <Checkbox key={a.path} checked={picked.includes(a.path)} onChange={(e) => setPicked((p) => (e.target.checked ? [...p, a.path] : p.filter((x) => x !== a.path)))}>
                <Typography.Text style={{ fontSize: 12 }}>{a.rel}</Typography.Text>{" "}
                <Typography.Text type={a.size > MAX_ASSET ? "danger" : "secondary"} style={{ fontSize: 12 }}>
                  {humanSize(a.size)} · {relativeTime(a.modified)}
                </Typography.Text>
              </Checkbox>
            ))}
            {extra.map((x) => (
              <Space key={x.path} size={4}>
                <Typography.Text style={{ fontSize: 12 }} ellipsis={{ tooltip: x.path }}>
                  {x.path}
                </Typography.Text>
                <Typography.Text type={x.size === null || x.size > MAX_ASSET ? "danger" : "secondary"} style={{ fontSize: 12 }}>
                  {x.size === null ? "找不到" : humanSize(x.size)}
                </Typography.Text>
                <Button size="small" type="text" icon={<DeleteOutlined />} onClick={() => setExtra((e) => e.filter((y) => y.path !== x.path))} />
              </Space>
            ))}
          </div>
        )}
        <Checkbox
          checked={zipOn}
          onChange={(e) => {
            setZipOn(e.target.checked);
            // zip 里已经包含项目里的文件，取消单独勾选的项目内产物，避免重复上传
            if (e.target.checked) setPicked([]);
          }}
        >
          把整个项目文件夹打包成 zip 一起上传（适合便携版程序）
        </Checkbox>
        {zipOn && (
          <Space orientation="vertical" style={{ width: "100%", paddingLeft: 24 }}>
            <Input addonAfter=".zip" value={zipName} onChange={(e) => setZipName(e.target.value)} />
            <Checkbox checked={excludeBrowser} onChange={(e) => setExcludeBrowser(e.target.checked)}>
              排除浏览器缓存和登录数据（Cache、Cookies、Local Storage、Login Data 等）
            </Checkbox>
            {info.hasBrowserData && (
              <Alert
                type={excludeBrowser ? "info" : "error"}
                showIcon
                title={
                  excludeBrowser
                    ? "文件夹里有内嵌浏览器的数据（例如 Data/chromium），打包时会排除缓存和登录信息，程序设置等其他文件照常保留。"
                    : "不排除的话，下载这个 zip 的人能拿到你的 Cookie 和登录状态。"
                }
              />
            )}
            <Typography.Text type="secondary" style={{ fontSize: 12 }}>
              zip 里已经包含项目里的全部文件，所以上面单独勾选的项目内文件已经取消。.git 文件夹总是会被排除。打包后的 zip 也不能超过 2 GB。
            </Typography.Text>
          </Space>
        )}
        <Typography.Text type="secondary">
          共 {assets.length + (zipOn ? 1 : 0)} 个附件{assets.length ? `，已选文件 ${humanSize(total)}` : ""}
          {zipOn ? " + 打包的 zip" : ""}
        </Typography.Text>
        {problems.length > 0 && (assets.length > 0 || zipOn) && <Alert type="error" showIcon title={problems[0]} />}
        {(assets.some((a) => /[^\x20-\x7e]/.test(baseName(a.path))) || (zipOn && /[^\x20-\x7e]/.test(zipName))) && (
          <Typography.Text type="secondary" style={{ fontSize: 12 }}>
            提示：GitHub 会把附件文件名里的中文替换掉，下载下来的文件名会变。Release 页面上会用原来的中文名显示；想让下载的文件名也正确，请用英文文件名。
          </Typography.Text>
        )}
        {error && <Alert type="error" showIcon closable onClose={() => setError(null)} title={error} style={{ whiteSpace: "pre-wrap" }} />}
        {task && task.status === "running" && (
          <div className="task-box">
            <TaskLine t={task} compact />
            <Typography.Text type="secondary" style={{ fontSize: 12 }}>
              可以关闭这个窗口，上传会在后台继续，进度显示在右上角的任务按钮里。新版本会先建成草稿，全部附件上传完才公开；取消或失败时会自动删除这个草稿。
            </Typography.Text>
          </div>
        )}
        {task?.status === "cancelled" && <Alert type="info" showIcon title="已取消，上传了一半的内容已清理" />}
      </Space>
    );

  const canPublish = !!repo && tagOk && (!tagExists || append) && problems.length === 0 && !busy;
  return (
    <Modal
      open={open}
      width={720}
      title={
        <Space>
          <RocketOutlined />
          发布 Release：{project?.name}
        </Space>
      }
      onCancel={onClose}
      footer={
        doneUrl || !info || !gh?.loggedIn
          ? null
          : busy
            ? [
                <Button key="s" danger icon={<StopOutlined />} disabled={!task} onClick={() => task && api.cancelTask(task.id)}>
                  取消上传
                </Button>,
                <Button key="b" type="primary" onClick={onClose}>
                  转到后台
                </Button>,
              ]
            : [
                <Button key="c" onClick={onClose}>
                  取消
                </Button>,
                <Button key="p" type="primary" icon={<RocketOutlined />} disabled={!canPublish} onClick={publish}>
                  {draft ? "保存草稿" : "发布"}
                </Button>,
              ]
      }
    >
      {body}
    </Modal>
  );
}
