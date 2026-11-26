// 主窗口：左侧栏 + 顶部栏 + 页面区域；启动时检查中断的迁移。
import { Alert, App as AntApp, Button, Input, Layout, List, Modal, Space, Tooltip, Typography } from "antd";
import type { InputRef } from "antd";
import { FolderAddOutlined, PlusOutlined, ReloadOutlined, SearchOutlined } from "@ant-design/icons";
import { NewProjectModal } from "./components/NewProjectModal";
import { ReleaseModal } from "./components/ReleaseModal";
import { TaskCenter } from "./components/TaskCenter";
import { SyncModal } from "./components/SyncModal";
import { GitHubPage } from "./pages/GitHubPage";
import { listen } from "@tauri-apps/api/event";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { api, errText, MIG_STATUS_LABEL, type MigrationRow } from "./api";
import { Sidebar } from "./components/Sidebar";
import { Kbd } from "./components/Chips";
import { WindowControls } from "./components/WindowControls";
import { EMPTY_FILTER, type Filter } from "./lib/search";
import { NavCtx, type BrowseTab, type Nav, type Page } from "./nav";
import { EnvPage } from "./pages/EnvPage";
import { FileBrowser } from "./pages/FileBrowser";
import { MigrationPage } from "./pages/MigrationPage";
import { ProjectsPage } from "./pages/ProjectsPage";
import { ScanPage } from "./pages/ScanPage";
import { ServersPage } from "./pages/ServersPage";
import { SettingsPage } from "./pages/SettingsPage";
import { useStore } from "./store";
// 侧栏左上角用程序自己的图标（64px 的版本，显示成 28px 在高分屏上也清晰）
import appIcon from "../src-tauri/icons/64x64.png";

function PendingMigrations() {
  const { message } = AntApp.useApp();
  const store = useStore();
  const [rows, setRows] = useState<MigrationRow[]>([]);
  const [busy, setBusy] = useState<number | null>(null);

  useEffect(() => {
    api.pendingMigrations().then(setRows).catch(() => {});
  }, []);

  const act = async (r: MigrationRow, action: "continue" | "rollback") => {
    setBusy(r.id);
    try {
      await api.resumeMigration(r.id, action, () => {});
      message.success(action === "continue" ? "已继续完成" : "已回滚");
    } catch (e) {
      message.error(errText(e));
    } finally {
      setBusy(null);
      setRows(await api.pendingMigrations());
      store.reloadProjects();
    }
  };

  return (
    <Modal open={rows.length > 0} title="发现未完成的迁移" footer={null} closable={false} mask={{ closable: false }} width={640}>
      <Typography.Paragraph>
        上次运行时程序中途退出，下面的迁移没有完成。原目录在确认副本完整之前不会被删除。请选择继续完成或回滚（删除未完成的副本）。
      </Typography.Paragraph>
      <List
        dataSource={rows}
        renderItem={(r) => (
          <List.Item
            actions={[
              <Button key="c" type="primary" size="small" loading={busy === r.id} onClick={() => act(r, "continue")}>
                继续
              </Button>,
              <Button key="r" size="small" disabled={busy !== null} onClick={() => act(r, "rollback")}>
                回滚
              </Button>,
            ]}
          >
            <List.Item.Meta
              title={`${r.projectName}（${MIG_STATUS_LABEL[r.status]}）`}
              description={
                <div style={{ fontSize: 12 }}>
                  <div>{r.src}</div>
                  <div>→ {r.dst}</div>
                </div>
              }
            />
          </List.Item>
        )}
      />
    </Modal>
  );
}

export default function MainApp() {
  const store = useStore();
  const { message, notification } = AntApp.useApp();
  const [page, setPage] = useState<Page>(() => {
    const p = new URLSearchParams(window.location.search).get("page");
    return p === "servers" ? "servers" : "projects";
  });
  const [serversMounted, setServersMounted] = useState(page === "servers");
  useEffect(() => {
    if (page === "servers") setServersMounted(true);
  }, [page]);
  const [filter, setFilter] = useState<Filter>(EMPTY_FILTER);
  const [browseId, setBrowseId] = useState<number | null>(null);
  const [browseTab, setBrowseTab] = useState<BrowseTab>("files");
  const [migrateIds, setMigrateIds] = useState<number[]>([]);
  const [editId, setEditId] = useState<number | null>(null);
  const search = useRef<InputRef>(null);
  const [syncId, setSyncId] = useState<number | null>(null);
  const [releaseId, setReleaseId] = useState<number | null>(null);
  const [newOpen, setNewOpen] = useState<{ category?: string } | null>(null);
  const addManualRef = useRef<() => void>(() => {});

  const browse = useCallback((id: number, tab: BrowseTab = "files") => {
    setBrowseId(id);
    setBrowseTab(tab);
    setPage("browser");
  }, []);

  const nav = useMemo<Nav>(
    () => ({
      page,
      setPage,
      filter,
      setFilter,
      browse,
      browseId,
      browseTab,
      setBrowseTab,
      migrate: (ids) => {
        setMigrateIds(ids);
        setPage("migration");
      },
      migrateIds,
      edit: setEditId,
      editId,
      focusSearch: () => {
        setPage("projects");
        setTimeout(() => search.current?.focus({ cursor: "all" }), 0);
      },
      newProject: (category?: string) => setNewOpen({ category }),
      addExisting: () => addManualRef.current(),
      sync: setSyncId,
      release: setReleaseId,
    }),
    [page, filter, browse, browseId, browseTab, migrateIds, editId],
  );

  // 有上传任务时退出前确认
  const { modal } = AntApp.useApp();
  useEffect(() => {
    const un = listen<{ tasks: number; unsaved: number; sshSessions?: number }>("confirm-quit", (e) => {
      const { tasks, unsaved, sshSessions = 0 } = e.payload;
      const lines = [
        tasks ? `还有 ${tasks} 个上传任务在进行，退出会中断上传，未完成的版本会留在 GitHub 上成为草稿。` : "",
        unsaved ? `编辑器里有 ${unsaved} 个文件没有保存，退出会丢失这些改动。` : "",
        sshSessions ? `还有 ${sshSessions} 个活跃的 SSH 服务器终端连接，退出将直接断开这些会话。` : "",
      ].filter(Boolean);
      modal.confirm({
        title: "确定退出吗？",
        content: (
          <div>
            {lines.map((l) => (
              <p key={l}>{l}</p>
            ))}
          </div>
        ),
        okText: "仍然退出",
        okButtonProps: { danger: true },
        cancelText: "取消",
        onOk: () => api.quitApp(),
      });
    });
    return () => {
      un.then((f) => f());
    };
  }, [modal]);

  // 快速搜索小窗里 Shift+Enter 会让主窗口浏览这个项目
  useEffect(() => {
    const un = listen<number>("browse-project", (e) => {
      store.reloadProjects().then(() => browse(e.payload));
    });
    return () => {
      un.then((f) => f());
    };
  }, [browse, store.reloadProjects]); // eslint-disable-line react-hooks/exhaustive-deps

  // 全局快捷键注册失败（通常是被其他程序占用）时提醒一次
  const warned = useRef(false);
  useEffect(() => {
    if (store.info?.shortcutError && !warned.current) {
      warned.current = true;
      notification.warning({
        message: "快速搜索快捷键不可用",
        description: `${store.info.shortcutError}。可以在 设置 → 托盘与快捷键 中换一个组合键。`,
        duration: 8,
      });
    }
  }, [store.info, notification]);

  const addManual = async () => {
    const dir = await openDialog({ directory: true, multiple: true, title: "选择项目文件夹" });
    if (!dir) return;
    const list = Array.isArray(dir) ? dir : [dir];
    try {
      const r = await api.addProjects(list);
      await store.reloadProjects();
      store.refreshGit(r.added);
      if (r.failed.length) message.warning(r.failed.join("；"));
      if (r.added.length) message.success(`已添加 ${r.added.length} 个项目`);
    } catch (e) {
      message.error(errText(e));
    }
  };
  addManualRef.current = addManual;

  return (
    <NavCtx.Provider value={nav}>
      <Layout className="app-layout">
        <Layout.Sider width={236} theme="light" className="app-sider">
          <div className="app-brand" data-tauri-drag-region="deep">
            <img className="app-brand-icon" src={appIcon} alt="" />
            项目管理器
          </div>
          <Sidebar />
        </Layout.Sider>
        <Layout className="app-right">
          {/* 顶栏兼当标题栏：空白处拖动窗口、双击最大化；搜索框和按钮上不拖 */}
          <Layout.Header className="app-header" data-tauri-drag-region="deep">
            <div className="app-search" data-tauri-drag-region="false">
              <Input
                id="global-search"
                ref={search}
                allowClear
                prefix={<SearchOutlined />}
                placeholder="搜索名称 / 路径 / 备注 / 标签，支持拼音首字母"
                suffix={<Kbd>Ctrl K</Kbd>}
                value={filter.query}
                onChange={(e) => {
                  setFilter((f) => ({ ...f, query: e.target.value }));
                  if (page !== "projects") setPage("projects");
                }}
              />
            </div>
            <Space className="app-actions" data-tauri-drag-region="false">
              <Button type="primary" icon={<PlusOutlined />} onClick={() => setNewOpen({ category: filter.category ?? undefined })}>
                新建
              </Button>
              <Button icon={<FolderAddOutlined />} onClick={addManual} title="登记一个已经存在的文件夹">
                添加
              </Button>
              <Button icon={<SearchOutlined />} onClick={() => setPage("scan")}>
                扫描
              </Button>
              <TaskCenter />
              <Tooltip title={store.info && !store.info.gitVersion ? "未检测到 Git" : "刷新所有项目的 Git 状态和修改时间"}>
                <Button
                  icon={<ReloadOutlined />}
                  loading={store.gitLoading}
                  onClick={async () => {
                    await store.reloadProjects();
                    await store.refreshGit();
                  }}
                >
                  刷新 Git
                </Button>
              </Tooltip>
            </Space>
            <WindowControls />
          </Layout.Header>
          <Layout.Content className="app-content">
            {store.error && <Alert type="error" showIcon title={store.error} style={{ margin: 12 }} />}
            {store.info && !store.info.gitVersion && page === "projects" && (
              <Alert type="info" showIcon banner title="未检测到 Git，Git 状态不可用；其他功能照常使用。" />
            )}
            {/* key 变化时重新挂载，触发进入动画；服务器页切走时隐藏保活，防止终端断线 */}
            {page !== "servers" && (
              <div className="page-anim" key={page === "browser" ? `browser-${browseId}` : page}>
                {page === "projects" && <ProjectsPage onAdd={addManual} />}
                {page === "browser" && <FileBrowser />}
                {page === "scan" && <ScanPage />}
                {page === "migration" && <MigrationPage />}
                {page === "github" && <GitHubPage />}
                {page === "env" && <EnvPage />}
                {page === "settings" && <SettingsPage />}
              </div>
            )}
            {serversMounted && (
              <div className="page-anim srv-keepalive" style={{ display: page === "servers" ? "flex" : "none" }}>
                <ServersPage visible={page === "servers"} />
              </div>
            )}
          </Layout.Content>
        </Layout>
      </Layout>
      <PendingMigrations />
      <ReleaseModal project={store.projects.find((p) => p.id === releaseId) ?? null} onClose={() => setReleaseId(null)} />
      <SyncModal project={store.projects.find((p) => p.id === syncId) ?? null} onClose={() => setSyncId(null)} />
      <NewProjectModal open={newOpen !== null} defaultCategory={newOpen?.category} onClose={() => setNewOpen(null)} />
    </NavCtx.Provider>
  );
}
