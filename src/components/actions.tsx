// 项目上的各种操作，以及右键菜单。列表、卡片、详情和批量栏共用。
import { App, AutoComplete, Input, Select } from "antd";
import type { MenuProps } from "antd";
import {
  CopyOutlined,
  DeleteOutlined,
  EditOutlined,
  FolderOpenOutlined,
  AimOutlined,
  StarFilled,
  StarOutlined,
  SwapOutlined,
  TagsOutlined,
  ApartmentOutlined,
  CodeOutlined,
  EyeOutlined,
  FileTextOutlined,
  BranchesOutlined,
  CloudDownloadOutlined,
  CloudUploadOutlined,
  GithubOutlined,
  RocketOutlined,
} from "@ant-design/icons";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { useMemo } from "react";
import { api, errText, STATUS_LABEL, type Project, type Status } from "../api";
import { useNav } from "../nav";
import { useStore } from "../store";

export function useProjectActions() {
  const { message, modal } = App.useApp();
  const store = useStore();
  const nav = useNav();

  const categories = useMemo(
    () => [...new Set(store.projects.map((p) => p.category).filter(Boolean))].sort().map((c) => ({ value: c })),
    [store.projects],
  );
  const allTags = useMemo(
    () => [...new Set(store.projects.flatMap((p) => p.tags))].sort().map((t) => ({ value: t, label: t })),
    [store.projects],
  );

  const run = async (fn: () => Promise<unknown>, ok?: string) => {
    try {
      await fn();
      if (ok) message.success(ok);
      return true;
    } catch (e) {
      message.error(errText(e));
      return false;
    }
  };

  const defaultLauncherId = (p: Project) => p.defaultLauncher || store.settings?.defaultLauncher || "vscode";
  const launcherName = (id: string) => store.launchers.find((l) => l.id === id)?.name ?? id;

  const actions = {
    defaultLauncherId,
    launcherName,

    open: async (p: Project, launcherId?: string) => {
      if (!p.exists) {
        message.warning("项目路径已失效，请先重新定位");
        return;
      }
      if (await run(() => api.openWith(p.id, launcherId ?? null))) store.reloadProjects();
    },

    browse: (p: Project) => {
      if (!p.exists) {
        message.warning("项目路径已失效，请先重新定位");
        return;
      }
      nav.browse(p.id);
    },

    history: (p: Project) => {
      if (!p.exists) {
        message.warning("项目路径已失效，请先重新定位");
        return;
      }
      nav.browse(p.id, "git");
    },

    edit: (p: Project) => nav.edit(p.id),

    toggleFavorite: async (p: Project) => {
      if (await run(() => api.updateProject(p.id, { favorite: !p.favorite }))) store.reloadProjects();
    },

    copyPath: async (p: Project) => {
      await run(() => navigator.clipboard.writeText(p.path), "已复制路径");
    },

    relocate: async (p: Project) => {
      const dir = await openDialog({ directory: true, title: `重新定位：${p.name}` });
      if (typeof dir !== "string") return;
      if (await run(() => api.relocateProject(p.id, dir), "已更新路径")) {
        await store.reloadProjects();
        store.refreshGit([p.id]);
      }
    },

    remove: (ps: Project[]) => {
      modal.confirm({
        title: `从列表移除 ${ps.length} 个项目？`,
        content: "只是从本程序的列表中移除，不会删除磁盘上的任何文件。",
        okText: "移除",
        okButtonProps: { danger: true },
        cancelText: "取消",
        onOk: async () => {
          if (await run(() => api.removeProjects(ps.map((p) => p.id)), "已移除")) {
            nav.edit(null);
            store.reloadProjects();
          }
        },
      });
    },

    setCategory: (ps: Project[]) => {
      const holder = { value: ps.length === 1 ? ps[0].category : "" };
      modal.confirm({
        title: ps.length === 1 ? `设置分类：${ps[0].name}` : `设置 ${ps.length} 个项目的分类`,
        icon: <ApartmentOutlined />,
        content: (
          <AutoComplete
            autoFocus
            style={{ width: "100%" }}
            defaultValue={holder.value}
            options={categories}
            placeholder="例如 工作/客户A；用 / 分隔多级，留空表示未分类"
            onChange={(v) => (holder.value = v)}
            filterOption={(input, opt) => (opt?.value ?? "").toLowerCase().includes(input.toLowerCase())}
          />
        ),
        okText: "确定",
        cancelText: "取消",
        onOk: async () => {
          if (await run(() => api.batchUpdate(ps.map((p) => p.id), { category: holder.value ?? "" }), "分类已更新"))
            store.reloadProjects();
        },
      });
    },

    editTags: (ps: Project[], mode: "add" | "remove") => {
      const holder: { value: string[] } = { value: [] };
      const options =
        mode === "remove"
          ? [...new Set(ps.flatMap((p) => p.tags))].sort().map((t) => ({ value: t, label: t }))
          : allTags;
      modal.confirm({
        title: `${mode === "add" ? "添加" : "移除"}标签（${ps.length} 个项目）`,
        icon: <TagsOutlined />,
        content: (
          <Select
            autoFocus
            mode={mode === "add" ? "tags" : "multiple"}
            style={{ width: "100%" }}
            options={options}
            placeholder={mode === "add" ? "输入后回车，可添加多个" : "选择要移除的标签"}
            onChange={(v: string[]) => (holder.value = v)}
          />
        ),
        okText: "确定",
        cancelText: "取消",
        onOk: async () => {
          if (!holder.value.length) return;
          const patch = mode === "add" ? { addTags: holder.value } : { removeTags: holder.value };
          if (await run(() => api.batchUpdate(ps.map((p) => p.id), patch), "标签已更新")) store.reloadProjects();
        },
      });
    },

    /** 弹出小窗口直接改备注，不用打开整个详情抽屉。Ctrl+Enter 保存 */
    editNotes: (p: Project) => {
      const holder = { value: p.notes };
      const save = async () => {
        if (holder.value === p.notes) return;
        if (await run(() => api.updateProject(p.id, { notes: holder.value }), "备注已保存")) store.reloadProjects();
      };
      const m = modal.confirm({
        title: `编辑备注：${p.name}`,
        icon: <FileTextOutlined />,
        width: 520,
        content: (
          <Input.TextArea
            autoFocus
            defaultValue={p.notes}
            autoSize={{ minRows: 4, maxRows: 12 }}
            placeholder="例如：用途、客户、启动方法、待办……"
            onChange={(e) => (holder.value = e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter" && e.ctrlKey) {
                e.preventDefault();
                m.destroy();
                save();
              }
            }}
          />
        ),
        okText: "保存（Ctrl+Enter）",
        cancelText: "取消",
        onOk: save,
      });
    },

    setStatus: async (ps: Project[], status: Status) => {
      if (await run(() => api.batchUpdate(ps.map((p) => p.id), { status }), `已设为“${STATUS_LABEL[status]}”`))
        store.reloadProjects();
    },

    setFavorite: async (ps: Project[], favorite: boolean) => {
      if (await run(() => api.batchUpdate(ps.map((p) => p.id), { favorite }))) store.reloadProjects();
    },

    migrate: (ps: Project[]) => {
      const ok = ps.filter((p) => p.exists);
      if (!ok.length) {
        message.warning("所选项目的路径都已失效");
        return;
      }
      nav.migrate(ok.map((p) => p.id));
    },
  };

  /** GitHub 相关菜单项：没有远程时“上传”，有 GitHub 远程时“同步 / 拉取 / 打开网页” */
  const githubItems = (p: Project): NonNullable<MenuProps["items"]> => {
    const g = store.git[p.id];
    const remote = g?.remote ?? p.gitRemote;
    const onGithub = !!remote && /github\.com/i.test(remote);
    if (!p.exists) return [];
    const releaseItem = { key: "gh:release", label: "发布 Release（上传构建产物）…", icon: <RocketOutlined /> };
    if (!remote) return [{ key: "gh:sync", label: "上传到 GitHub…", icon: <CloudUploadOutlined /> }, releaseItem];
    return [
      releaseItem,
      {
        key: "gh:sync",
        label: `提交 / 推送到远程…${g?.changes ? `（${g.changes} 处改动）` : ""}`,
        icon: <CloudUploadOutlined />,
      },
      { key: "gh:pull", label: `拉取更新${g?.behind ? `（落后 ${g.behind}）` : ""}`, icon: <CloudDownloadOutlined />, disabled: !g?.upstream },
      ...(onGithub ? [{ key: "gh:web", label: "在 GitHub 上打开", icon: <GithubOutlined /> }] : []),
    ];
  };

  const pull = async (p: Project) => {
    const hide = message.loading(`正在拉取 ${p.name}…`, 0);
    try {
      message.success(await api.githubSync(p.id, "pull"));
    } catch (e) {
      modal.error({ title: `拉取失败：${p.name}`, content: <div style={{ whiteSpace: "pre-wrap" }}>{errText(e)}</div> });
    } finally {
      hide();
      store.refreshGit([p.id]);
    }
  };

  /** 项目右键菜单 */
  const menuItems = (p: Project): MenuProps["items"] => {
    const def = defaultLauncherId(p);
    const defLauncher = store.launchers.find((l) => l.id === def);
    const explorer = store.launchers.find((l) => l.program === "explorer");
    // 默认打开方式和资源管理器放在第一层，其他打开方式收进子菜单，菜单不会太长
    const others = store.launchers.filter((l) => l.id !== def && l.program !== "explorer");
    const gh = githubItems(p);
    return [
      ...(defLauncher && defLauncher.program !== "explorer"
        ? [{ key: `open:${defLauncher.id}`, label: `用 ${defLauncher.name} 打开`, icon: <CodeOutlined />, disabled: !p.exists }]
        : []),
      ...(explorer ? [{ key: `open:${explorer.id}`, label: "在资源管理器中打开", icon: <FolderOpenOutlined />, disabled: !p.exists }] : []),
      ...(others.length
        ? [
            {
              key: "openWith",
              label: "打开方式",
              icon: <CodeOutlined />,
              disabled: !p.exists,
              children: others.map((l) => ({ key: `open:${l.id}`, label: `用 ${l.name} 打开` })),
            },
          ]
        : []),
      { type: "divider" },
      { key: "browse", label: "浏览文件", icon: <EyeOutlined />, disabled: !p.exists },
      { key: "editor", label: "在内置编辑器中打开", icon: <EditOutlined />, disabled: !p.exists },
      { key: "history", label: "查看 Git 历史", icon: <BranchesOutlined />, disabled: !p.exists || !store.git[p.id]?.isRepo },
      ...(gh.length ? [{ key: "github", label: "GitHub", icon: <GithubOutlined />, children: gh }] : []),
      { type: "divider" },
      { key: "edit", label: "编辑详情", icon: <EditOutlined /> },
      { key: "notes", label: p.notes.trim() ? "编辑备注…" : "添加备注…", icon: <FileTextOutlined /> },
      { key: "fav", label: p.favorite ? "取消收藏" : "收藏", icon: p.favorite ? <StarFilled /> : <StarOutlined /> },
      { key: "category", label: "设置分类…", icon: <ApartmentOutlined /> },
      {
        key: "status",
        label: "设置状态",
        children: (Object.keys(STATUS_LABEL) as Status[]).map((s) => ({
          key: `status:${s}`,
          label: STATUS_LABEL[s] + (p.status === s ? " ✓" : ""),
        })),
      },
      { key: "copy", label: "复制路径", icon: <CopyOutlined /> },
      ...(p.exists ? [] : [{ key: "relocate", label: "重新定位…", icon: <AimOutlined /> }]),
      { key: "migrate", label: "迁移…", icon: <SwapOutlined />, disabled: !p.exists },
      { type: "divider" },
      { key: "remove", label: "从列表移除", icon: <DeleteOutlined />, danger: true },
    ];
  };

  const onMenuClick = (p: Project, key: string) => {
    if (key.startsWith("open:")) return actions.open(p, key.slice(5));
    if (key.startsWith("status:")) return actions.setStatus([p], key.slice(7) as Status);
    if (key === "gh:sync") return nav.sync(p.id);
    if (key === "gh:release") return nav.release(p.id);
    if (key === "gh:pull") return pull(p);
    if (key === "gh:web") return api.githubOpenWeb(p.id).catch((e) => message.error(errText(e)));
    switch (key) {
      case "browse":
        return actions.browse(p);
      case "history":
        return actions.history(p);
      case "editor":
        return p.exists ? nav.browse(p.id, "edit") : message.warning("项目路径已失效，请先重新定位");
      case "edit":
        return actions.edit(p);
      case "notes":
        return actions.editNotes(p);
      case "fav":
        return actions.toggleFavorite(p);
      case "category":
        return actions.setCategory([p]);
      case "copy":
        return actions.copyPath(p);
      case "relocate":
        return actions.relocate(p);
      case "migrate":
        return actions.migrate([p]);
      case "remove":
        return actions.remove([p]);
    }
  };

  return { ...actions, menuItems, onMenuClick, categories, allTags };
}

export type ProjectActions = ReturnType<typeof useProjectActions>;
