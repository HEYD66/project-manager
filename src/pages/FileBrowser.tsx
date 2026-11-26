// 程序内的文件浏览器：双击文件夹进入，双击文件用默认程序打开。
import { Alert, App, Breadcrumb, Button, Dropdown, Empty, Segmented, Space, Switch, Table, Typography } from "antd";
import type { MenuProps, TableProps } from "antd";
import {
  ArrowLeftOutlined,
  ArrowUpOutlined,
  BranchesOutlined,
  CloudUploadOutlined,
  CodeOutlined,
  CopyOutlined,
  EditOutlined,
  EyeOutlined,
  FileOutlined,
  FolderOpenOutlined,
  FolderFilled,
  FolderOutlined,
  LinkOutlined,
  ReloadOutlined,
  RocketOutlined,
} from "@ant-design/icons";
import { BlankMenu } from "../components/BlankMenu";
import { EditorPane, useOpenInEditor } from "../components/editor/EditorPane";
import { useEditor } from "../components/editor/EditorStore";
import { GitHistory } from "../components/GitHistory";
import { createContext, useCallback, useContext, useEffect, useState, type HTMLAttributes } from "react";
import { api, errText, type DirEntry, type Listing } from "../api";
import { useProjectActions } from "../components/actions";
import { ProjectCleanButton } from "../components/env/ProjectClean";
import { OpenButton } from "../components/OpenButton";
import { forgetEnvScan } from "./EnvPage";
import { fullTime, humanSize, joinPath } from "../lib/format";
import { useNav, type BrowseTab } from "../nav";
import { useStore } from "../store";

const MenuCtx = createContext<(rel: string) => MenuProps | undefined>(() => undefined);

function ContextRow(props: HTMLAttributes<HTMLTableRowElement> & { "data-row-key"?: string }) {
  const getMenu = useContext(MenuCtx);
  const key = props["data-row-key"];
  const menu = key === undefined ? undefined : getMenu(String(key));
  if (!menu) return <tr {...props} />;
  return (
    <Dropdown trigger={["contextMenu"]} menu={menu}>
      <tr {...props} />
    </Dropdown>
  );
}

export function FileBrowser() {
  const nav = useNav();
  const store = useStore();
  const actions = useProjectActions();
  const { message } = App.useApp();
  const project = store.projects.find((p) => p.id === nav.browseId);
  const editor = useEditor();
  const openInEditor = useOpenInEditor();
  const [rel, setRel] = useState("");
  const [listing, setListing] = useState<Listing | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(false);
  const [active, setActive] = useState<string | null>(null);
  const showHidden = store.settings?.showHidden ?? false;

  useEffect(() => setRel(""), [nav.browseId]);

  const load = useCallback(async () => {
    if (!project) return;
    setLoading(true);
    try {
      setListing(await api.listDir(project.id, rel, showHidden));
      setError(null);
    } catch (e) {
      setError(errText(e));
      setListing(null);
    } finally {
      setLoading(false);
    }
  }, [project?.id, rel, showHidden]);

  useEffect(() => {
    load();
  }, [load]);

  const up = () => setRel((r) => r.split("/").slice(0, -1).join("/"));

  const openEntry = async (e: DirEntry) => {
    if (!project) return;
    if (e.isDir) {
      setRel(e.relPath);
      setActive(null);
      return;
    }
    // 文本文件在内置编辑器里打开，其他文件交给系统默认程序
    if (await openInEditor(project.id, e.relPath)) nav.setBrowseTab("edit");
  };

  // Backspace 返回上一级，Enter 打开选中项
  useEffect(() => {
    const onKey = (ev: KeyboardEvent) => {
      if (nav.browseTab !== "files") {
        if (ev.key === "Backspace" && !["INPUT", "TEXTAREA"].includes((ev.target as HTMLElement).tagName)) nav.setPage("projects");
        return;
      }
      const t = ev.target as HTMLElement;
      if (t.tagName === "INPUT" || t.tagName === "TEXTAREA") return;
      if (ev.key === "Backspace") {
        ev.preventDefault();
        if (rel) up();
        else nav.setPage("projects");
      } else if (ev.key === "Enter" && active && listing) {
        const e = listing.entries.find((x) => x.relPath === active);
        if (e) openEntry(e);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  });

  if (!project) {
    return <Empty style={{ marginTop: 80 }} description="项目不存在" />;
  }

  const segs = rel ? rel.split("/") : [];
  const crumbs = [
    { title: <a onClick={() => setRel("")}>{project.name}</a> },
    ...segs.map((s, i) => ({
      title: i === segs.length - 1 ? s : <a onClick={() => setRel(segs.slice(0, i + 1).join("/"))}>{s}</a>,
    })),
  ];

  const getMenu = (r: string): MenuProps | undefined => {
    const e = listing?.entries.find((x) => x.relPath === r);
    if (!e) return undefined;
    return {
      items: [
        { key: "open", label: e.isDir ? "进入" : "在内置编辑器中打开" },
        { key: "shell", label: "用系统默认程序打开" },
        { key: "reveal", label: "在资源管理器中显示" },
        { key: "copy", label: "复制路径" },
      ],
      onClick: async ({ key }) => {
        try {
          if (key === "open") await openEntry(e);
          else if (key === "shell") await api.openEntry(project.id, e.relPath);
          else if (key === "reveal") await api.revealEntry(project.id, e.relPath);
          else if (key === "copy") {
            await navigator.clipboard.writeText(joinPath(project.path, e.relPath));
            message.success("已复制路径");
          }
        } catch (err) {
          message.error(errText(err));
        }
      },
    };
  };

  const columns: TableProps<DirEntry>["columns"] = [
    {
      title: "名称",
      key: "name",
      ellipsis: true,
      render: (_, e) => (
        <Space>
          {e.isDir ? <FolderFilled className="file-icon file-icon-dir" /> : <FileOutlined className="file-icon" />}
          <Typography.Text type={e.hidden ? "secondary" : undefined}>{e.name}</Typography.Text>
          {e.isLink && <LinkOutlined title="链接" />}
        </Space>
      ),
    },
    { title: "大小", key: "size", width: 110, render: (_, e) => (e.isDir ? "" : humanSize(e.size)) },
    { title: "修改时间", key: "modified", width: 180, render: (_, e) => fullTime(e.modified) },
  ];

  const isGit = nav.browseTab === "git";
  const dirtyCount = editor.files.filter((f) => f.projectId === project.id && f.dirty).length;
  const tabSwitch = (
    <Segmented
      value={nav.browseTab}
      onChange={(v) => nav.setBrowseTab(v as BrowseTab)}
      options={[
        { value: "files", icon: <FolderOutlined />, label: "文件" },
        { value: "edit", icon: <EditOutlined />, label: dirtyCount ? `编辑器 ●${dirtyCount}` : "编辑器" },
        { value: "git", icon: <BranchesOutlined />, label: "Git 历史" },
      ]}
    />
  );

  if (nav.browseTab === "edit") {
    return (
      <div className="browser-page">
        <div className="browser-toolbar">
          <Space>
            <Button icon={<ArrowLeftOutlined />} onClick={() => nav.setPage("projects")}>
              返回列表
            </Button>
            {tabSwitch}
          </Space>
          <OpenButton p={project} actions={actions} size="middle" />
        </div>
        <EditorPane project={project} />
      </div>
    );
  }

  if (isGit) {
    return (
      <div className="browser-page">
        <div className="browser-toolbar">
          <Space>
            <Button icon={<ArrowLeftOutlined />} onClick={() => nav.setPage("projects")}>
              返回列表
            </Button>
            {tabSwitch}
            <Typography.Text strong>{project.name}</Typography.Text>
          </Space>
          <Space>
            <Button icon={<CloudUploadOutlined />} onClick={() => nav.sync(project.id)}>
              {store.git[project.id]?.remote ? "同步到远程" : "上传到 GitHub"}
            </Button>
            <Button icon={<RocketOutlined />} onClick={() => nav.release(project.id)}>
              发布 Release
            </Button>
            <OpenButton p={project} actions={actions} size="middle" />
          </Space>
        </div>
        <GitHistory project={project} />
      </div>
    );
  }

  return (
    <div className="browser-page">
      <div className="browser-toolbar">
        <Space>
          <Button icon={<ArrowLeftOutlined />} onClick={() => nav.setPage("projects")}>
            返回列表
          </Button>
          {tabSwitch}
          <Button icon={<ArrowUpOutlined />} disabled={!rel} onClick={up} title="上一级（Backspace）" />
          <Breadcrumb items={crumbs} />
        </Space>
        <Space>
          <ProjectCleanButton
            project={project}
            onDone={() => {
              forgetEnvScan();
              load();
            }}
          />
          <span>
            显示隐藏文件{listing && listing.hiddenCount > 0 ? `（${listing.hiddenCount}）` : ""}{" "}
            <Switch size="small" checked={showHidden} onChange={(v) => store.saveSettings({ showHidden: v })} />
          </span>
          <Button icon={<ReloadOutlined />} onClick={load} />
          <OpenButton p={project} actions={actions} size="middle" />
        </Space>
      </div>
      {error && <Alert type="error" showIcon title={error} style={{ margin: 12 }} />}
      {listing && listing.omitted > 0 && (
        <Alert type="info" showIcon style={{ margin: "0 12px 8px" }} title={`这个文件夹有 ${listing.total} 项，只显示前 ${listing.entries.length} 项，还有 ${listing.omitted} 项未显示。`} />
      )}
      <BlankMenu
        className="browser-body"
        items={[
          { key: "refresh", icon: <ReloadOutlined />, label: "刷新" },
          ...(rel ? [{ key: "up", icon: <ArrowUpOutlined />, label: "返回上一级" }] : []),
          { type: "divider" },
          { key: "explorer", icon: <FolderOpenOutlined />, label: "在资源管理器中打开当前文件夹" },
          { key: "copy", icon: <CopyOutlined />, label: "复制当前文件夹路径" },
          { key: "hidden", icon: <EyeOutlined />, label: showHidden ? "不显示隐藏文件" : "显示隐藏文件" },
          { type: "divider" },
          { key: "git", icon: <BranchesOutlined />, label: "查看 Git 历史" },
          { key: "openProject", icon: <CodeOutlined />, label: `用 ${actions.launcherName(actions.defaultLauncherId(project))} 打开项目` },
        ]}
        onClick={async (key) => {
          try {
            if (key === "refresh") await load();
            else if (key === "up") up();
            else if (key === "explorer") await api.openEntry(project.id, rel);
            else if (key === "copy") {
              await navigator.clipboard.writeText(joinPath(project.path, rel));
              message.success("已复制路径");
            } else if (key === "hidden") await store.saveSettings({ showHidden: !showHidden });
            else if (key === "git") nav.setBrowseTab("git");
            else if (key === "openProject") await actions.open(project);
          } catch (e) {
            message.error(errText(e));
          }
        }}
      >
        <MenuCtx.Provider value={getMenu}>
          <Table<DirEntry>
            rowKey="relPath"
            size="small"
            loading={loading}
            columns={columns}
            dataSource={listing?.entries ?? []}
            pagination={false}
            sticky
            components={{ body: { row: ContextRow } }}
            locale={{ emptyText: <Empty description="空文件夹" /> }}
            rowClassName={(e) => (e.relPath === active ? "row-active" : "")}
            onRow={(e) => ({ onClick: () => setActive(e.relPath), onDoubleClick: () => openEntry(e) })}
          />
        </MenuCtx.Provider>
      </BlankMenu>
    </div>
  );
}
