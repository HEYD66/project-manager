// 主界面中间区域：项目列表（表格 / 卡片）、批量操作栏、空列表引导、键盘快捷键。
import { Alert, Button, Dropdown, Empty, Segmented, Select, Space, Steps, Typography } from "antd";
import type { MenuProps } from "antd";
import {
  AppstoreOutlined,
  CheckSquareOutlined,
  ClearOutlined,
  CloseOutlined,
  FolderAddOutlined,
  PlusOutlined,
  ReloadOutlined,
  SearchOutlined,
  SwapOutlined,
  TableOutlined,
} from "@ant-design/icons";
import { BlankMenu } from "../components/BlankMenu";
import { Chip } from "../components/Chips";
import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { STATUS_LABEL, type Project, type Settings, type Status } from "../api";
import { useProjectActions } from "../components/actions";
import { ProjectCards } from "../components/ProjectCards";
import { ProjectDrawer } from "../components/ProjectDrawer";
import { ProjectTable, type SortKey, type SortState } from "../components/ProjectTable";
import { formatSort, listMemory, MANUAL_SORT, parseSort } from "../lib/listState";
import { moveInSubset, sortByOrder } from "../lib/manualOrder";

const EMPTY_ORDER: number[] = [];

/** 工具栏上的排序选择（卡片视图没有表头，也要能切到手动顺序） */
const SORT_OPTIONS: { value: SortKey; label: string; order: SortState["order"] }[] = [
  { value: "manual", label: "手动顺序", order: "ascend" },
  { value: "opened", label: "最近打开", order: "descend" },
  { value: "modified", label: "最近修改", order: "descend" },
  { value: "name", label: "名称", order: "ascend" },
  { value: "category", label: "分类", order: "ascend" },
];
import { applyFilter, EMPTY_FILTER } from "../lib/search";
import { useNav } from "../nav";
import { useStore } from "../store";

/** order 是手动顺序（项目 id）；没拖过的项目（新加的）按添加时间排在最前面 */
function sortList(list: Project[], s: SortState, order: number[]): Project[] {
  const byName = (a: Project, b: Project) => a.name.localeCompare(b.name, "zh-CN");
  if (s.key === "manual") return sortByOrder(list, (p) => p.id, order, (a, b) => b.addedAt.localeCompare(a.addedAt) || byName(a, b), true);
  const dir = s.order === "ascend" ? 1 : -1;
  const cmp: Record<Exclude<SortState["key"], "manual">, (a: Project, b: Project) => number> = {
    name: (a, b) => byName(a, b) * dir,
    category: (a, b) => (a.category.localeCompare(b.category, "zh-CN") || byName(a, b)) * dir,
    modified: (a, b) => ((a.modifiedAt ?? "").localeCompare(b.modifiedAt ?? "") || -byName(a, b)) * dir,
    opened: (a, b) => ((a.lastOpenedAt ?? "").localeCompare(b.lastOpenedAt ?? "") || -byName(a, b)) * dir,
  };
  return [...list].sort(cmp[s.key]);
}

function isTyping(e: KeyboardEvent): boolean {
  const t = e.target as HTMLElement | null;
  if (!t) return false;
  return t.tagName === "INPUT" || t.tagName === "TEXTAREA" || t.isContentEditable || !!t.closest(".ant-modal, .ant-drawer");
}

export function ProjectsPage({ onAdd }: { onAdd: () => void }) {
  const store = useStore();
  const nav = useNav();
  const actions = useProjectActions();
  // 从文件浏览等页面回来时，恢复离开前的选择、键盘选中项和滚动位置
  const [selected, setSelected] = useState<number[]>(listMemory.selected);
  const [activeId, setActiveId] = useState<number | null>(listMemory.activeId);
  // 排序存在设置里，重启后保留
  const [sort, setSortState] = useState<SortState>(() => parseSort(store.settings?.listSort));
  const order = store.settings?.projectOrder ?? EMPTY_ORDER;
  const setSort = (s: SortState) => {
    setSortState(s);
    const patch: Partial<Settings> = { listSort: formatSort(s) };
    // 第一次切到手动顺序时，从切换前看到的顺序开始
    if (s.key === "manual" && order.length === 0) patch.projectOrder = sortList(store.projects, sort, order).map((p) => p.id);
    store.saveSettings(patch).catch(() => {});
  };
  const viewMode = store.settings?.viewMode ?? "table";
  const body = useRef<HTMLDivElement>(null);
  useEffect(() => {
    listMemory.selected = selected;
  }, [selected]);
  useEffect(() => {
    listMemory.activeId = activeId;
  }, [activeId]);
  // 程序刚启动时设置可能还没读到，读到后用保存的排序
  const savedSort = store.settings?.listSort;
  useEffect(() => {
    if (savedSort !== undefined) setSortState(parseSort(savedSort));
  }, [savedSort]);
  useLayoutEffect(() => {
    if (body.current) body.current.scrollTop = listMemory.scrollTop;
  }, []);

  // “最近打开”视图固定按打开时间排（applyFilter 里已经排好）
  const fixedOrder = nav.filter.view === "recent";
  const list = useMemo(() => {
    const shown = applyFilter(store.projects, nav.filter);
    return fixedOrder ? shown : sortList(shown, sort, order);
  }, [store.projects, nav.filter, sort, order, fixedOrder]);

  const manual = sort.key === "manual" && !fixedOrder;
  const onMove = (from: number, to: number) => {
    const all = sortList(store.projects, MANUAL_SORT, order).map((p) => p.id);
    const visible = list.map((p) => p.id);
    store.saveSettings({ projectOrder: moveInSubset(all, visible, from, to) }).catch(() => {});
  };

  // 选择只保留仍然可见的项目
  useEffect(() => {
    setSelected((s) => s.filter((id) => list.some((p) => p.id === id)));
  }, [list]);

  const selectedProjects = list.filter((p) => selected.includes(p.id));

  // 键盘快捷键
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.ctrlKey && e.key.toLowerCase() === "k") {
        e.preventDefault();
        nav.focusSearch();
        return;
      }
      const inSearch = (e.target as HTMLElement | null)?.id === "global-search";
      if (isTyping(e) && !(inSearch && ["ArrowDown", "ArrowUp", "Enter"].includes(e.key))) return;
      const idx = list.findIndex((p) => p.id === activeId);
      const active = idx >= 0 ? list[idx] : undefined;
      if (e.key === "ArrowDown" || e.key === "ArrowUp") {
        e.preventDefault();
        if (!list.length) return;
        const next = e.key === "ArrowDown" ? Math.min(idx + 1, list.length - 1) : Math.max(idx - 1, 0);
        setActiveId(list[idx < 0 ? 0 : next].id);
        if (inSearch) (e.target as HTMLElement).blur();
      } else if (e.key === "Enter" && active) {
        e.preventDefault();
        actions.browse(active);
      } else if (e.ctrlKey && e.key.toLowerCase() === "e" && active) {
        e.preventDefault();
        actions.open(active, "explorer");
      } else if (e.ctrlKey && e.key.toLowerCase() === "t" && active) {
        e.preventDefault();
        actions.open(active, "wt");
      } else if (e.key === "Escape") {
        setSelected([]);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [list, activeId, actions, nav]);

  const onActive = (id: number) => {
    setActiveId(id);
    if (nav.editId !== null) nav.edit(id);
  };

  const f = nav.filter;
  const filterTags: { key: string; label: string; clear: () => void }[] = [];
  if (f.category !== null)
    filterTags.push({ key: "c", label: `分类：${f.category || "未分类"}`, clear: () => nav.setFilter({ ...f, category: null }) });
  if (f.status) filterTags.push({ key: "s", label: `状态：${STATUS_LABEL[f.status]}`, clear: () => nav.setFilter({ ...f, status: null }) });
  if (f.stack) filterTags.push({ key: "k", label: `技术栈：${f.stack}`, clear: () => nav.setFilter({ ...f, stack: null }) });
  f.tags.forEach((t) =>
    filterTags.push({ key: "t" + t, label: `标签：${t}`, clear: () => nav.setFilter({ ...f, tags: f.tags.filter((x) => x !== t) }) }),
  );
  const viewTitle = { all: "全部项目", favorite: "收藏", recent: "最近打开", broken: "路径失效" }[f.view];

  // 空白处右键菜单
  const hasFilter = filterTags.length > 0 || !!f.query;
  const blankItems: MenuProps["items"] = [
    { key: "new", icon: <PlusOutlined />, label: f.category ? `新建项目…（分类：${f.category}）` : "新建项目…" },
    { key: "add", icon: <FolderAddOutlined />, label: "添加已有文件夹…" },
    { key: "scan", icon: <SearchOutlined />, label: "扫描…" },
    { type: "divider" },
    { key: "refresh", icon: <ReloadOutlined />, label: "刷新列表和 Git 状态" },
    { key: "view", icon: viewMode === "card" ? <TableOutlined /> : <AppstoreOutlined />, label: viewMode === "card" ? "切换到表格视图" : "切换到卡片视图" },
    ...(list.length ? [{ key: "selectAll", icon: <CheckSquareOutlined />, label: `全选（${list.length} 个）` }] : []),
    ...(selected.length ? [{ key: "clearSel", label: "取消选择" }] : []),
    ...(hasFilter ? [{ key: "clearFilter", icon: <ClearOutlined />, label: "清除筛选" }] : []),
  ];
  const onBlank = async (key: string) => {
    switch (key) {
      case "new":
        return nav.newProject(f.category ?? undefined);
      case "add":
        return nav.addExisting();
      case "scan":
        return nav.setPage("scan");
      case "refresh":
        await store.reloadProjects();
        return store.refreshGit();
      case "view":
        return store.saveSettings({ viewMode: viewMode === "card" ? "table" : "card" });
      case "selectAll":
        return setSelected(list.map((p) => p.id));
      case "clearSel":
        return setSelected([]);
      case "clearFilter":
        return nav.setFilter({ ...EMPTY_FILTER, view: f.view });
    }
  };

  if (!store.loading && store.projects.length === 0) {
    return (
      <BlankMenu className="empty-guide" items={blankItems.slice(0, 3)} onClick={onBlank}>
        <Typography.Title level={3}>开始整理你的项目</Typography.Title>
        <Steps
          direction="vertical"
          current={-1}
          items={[
            { title: "添加要扫描的目录", description: "在“扫描”页添加存放项目的目录，例如 D:\\Projects" },
            { title: "开始扫描", description: "自动识别含 .git、package.json、pyproject.toml 等标志文件的文件夹" },
            { title: "勾选导入", description: "确认候选项目后导入列表，之后就可以分类、搜索、一键打开" },
          ]}
        />
        <Space>
          <Button type="primary" size="large" icon={<SearchOutlined />} onClick={() => nav.setPage("scan")}>
            去扫描
          </Button>
          <Button size="large" icon={<FolderAddOutlined />} onClick={onAdd}>
            手动添加文件夹
          </Button>
          <Button size="large" icon={<PlusOutlined />} onClick={() => nav.newProject()}>
            新建项目
          </Button>
        </Space>
      </BlankMenu>
    );
  }

  return (
    <div className="projects-page">
      <div className="list-toolbar">
        <Space wrap>
          <span className="list-title">{viewTitle}</span>
          <span className="list-count">{list.length}</span>
          {filterTags.map((t) => (
            <Chip key={t.key} closable onClose={t.clear} accent>
              {t.label}
            </Chip>
          ))}
          {(filterTags.length > 0 || f.query) && (
            <Button size="small" type="link" onClick={() => nav.setFilter({ ...EMPTY_FILTER, view: f.view })}>
              清除筛选
            </Button>
          )}
        </Space>
        <Space size={8}>
          {!fixedOrder && (
            <Select
              size="small"
              className="sort-select"
              variant="borderless"
              popupMatchSelectWidth={false}
              value={sort.key}
              onChange={(k: SortKey) => setSort({ key: k, order: SORT_OPTIONS.find((o) => o.value === k)!.order })}
              options={SORT_OPTIONS.map((o) => ({ value: o.value, label: o.label }))}
              prefix={<SwapOutlined rotate={90} />}
            />
          )}
          <Segmented
            size="small"
            value={viewMode}
            onChange={(v) => store.saveSettings({ viewMode: v as "table" | "card" })}
            options={[
              { value: "table", icon: <TableOutlined />, label: "表格" },
              { value: "card", icon: <AppstoreOutlined />, label: "卡片" },
            ]}
          />
        </Space>
      </div>

      {f.view === "broken" && list.length > 0 && (
        <Alert
          type="warning"
          showIcon
          style={{ margin: "0 12px 8px" }}
          title="这些项目的文件夹已经不在原位置。右键选择“重新定位”指向新位置，或从列表移除。"
        />
      )}

      <BlankMenu
        className="list-body"
        items={blankItems}
        onClick={onBlank}
        divRef={body}
        onScroll={(e) => (listMemory.scrollTop = e.currentTarget.scrollTop)}
      >
        {list.length === 0 ? (
          <Empty style={{ marginTop: 80 }} description="没有符合条件的项目" />
        ) : viewMode === "card" ? (
          <ProjectCards
            list={list}
            actions={actions}
            selected={selected}
            onSelect={setSelected}
            activeId={activeId}
            onActive={onActive}
            onMove={manual ? onMove : undefined}
          />
        ) : (
          <ProjectTable
            list={list}
            actions={actions}
            selected={selected}
            onSelect={setSelected}
            activeId={activeId}
            onActive={onActive}
            sort={sort}
            onSort={setSort}
            onMove={manual ? onMove : undefined}
          />
        )}
      </BlankMenu>

      {selected.length > 0 && (
        <div className="batch-bar">
          <Typography.Text strong>已选 {selected.length} 项</Typography.Text>
          <Space wrap>
            <Button onClick={() => actions.setCategory(selectedProjects)}>设置分类</Button>
            <Button onClick={() => actions.editTags(selectedProjects, "add")}>加标签</Button>
            <Button onClick={() => actions.editTags(selectedProjects, "remove")}>移除标签</Button>
            <Dropdown
              menu={{
                items: (Object.keys(STATUS_LABEL) as Status[]).map((s) => ({ key: s, label: STATUS_LABEL[s] })),
                onClick: ({ key }) => actions.setStatus(selectedProjects, key as Status),
              }}
            >
              <Button>改状态</Button>
            </Dropdown>
            <Button onClick={() => actions.setFavorite(selectedProjects, true)}>收藏</Button>
            <Button type="primary" onClick={() => actions.migrate(selectedProjects)}>
              迁移…
            </Button>
            <Button danger onClick={() => actions.remove(selectedProjects)}>
              从列表移除
            </Button>
            <Button type="text" icon={<CloseOutlined />} onClick={() => setSelected([])} />
          </Space>
        </div>
      )}

      <ProjectDrawer actions={actions} />
    </div>
  );
}
