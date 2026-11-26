// 左侧栏：视图、筛选条件、其他页面入口。
import {
  AppstoreOutlined,
  ClockCircleOutlined,
  CloudServerOutlined,
  CodeSandboxOutlined,
  DownOutlined,
  FolderOpenOutlined,
  FolderOutlined,
  HolderOutlined,
  RightOutlined,
  GithubOutlined,
  SearchOutlined,
  SettingOutlined,
  StarOutlined,
  SwapOutlined,
  WarningOutlined,
} from "@ant-design/icons";
import { useMemo, useState, type ReactNode } from "react";
import { STATUS_LABEL, type Settings, type Status } from "../api";
import { moveInSubset, reorderGroup, sortByOrder } from "../lib/manualOrder";
import { buildCategoryTree, countBy, EMPTY_FILTER, type CategoryNode, type View } from "../lib/search";
import { useNav, type Page } from "../nav";
import { useStore } from "../store";
import { Dot, STATUS_TONE } from "./Chips";
import { SortableList, useSortableItem } from "./Sortable";

type Handle = ReturnType<typeof useSortableItem>["handle"];

function Item(props: {
  icon?: ReactNode;
  label: ReactNode;
  count?: number;
  active?: boolean;
  onClick: () => void;
  danger?: boolean;
  /** 缩进层级（分类的子分类），每级缩进 20px */
  depth?: number;
  /** 数量后面的内容（分类的展开 / 收起按钮） */
  trail?: ReactNode;
  /** 能拖动排序时，鼠标停在行上图标变成把手，按住把手拖 */
  handle?: Handle;
}) {
  return (
    <div
      className={`side-item${props.active ? " active" : ""}${props.danger ? " side-danger" : ""}`}
      onClick={props.onClick}
      style={{ paddingLeft: props.depth ? 10 + props.depth * 20 : undefined }}
    >
      <span className="side-icon">
        {props.handle ? (
          <>
            <span className="side-icon-face">{props.icon}</span>
            {/* 单击把手和单击这一行一样（筛选），拖完松手那一下 click 由 SortableList 吞掉 */}
            <span className="side-grip" title="按住拖动调整顺序" {...props.handle}>
              <HolderOutlined />
            </span>
          </>
        ) : (
          props.icon
        )}
      </span>
      <span className="side-label">{props.label}</span>
      {props.count !== undefined && <span className="side-count">{props.count}</span>}
      {props.trail}
    </div>
  );
}

/** 可以拖动的一块：row 是按住拖的那一行，below 跟着一起移动（分类的子分类） */
function SortableBlock({ id, row, below }: { id: string; row: (h: Handle) => ReactNode; below?: ReactNode }) {
  const s = useSortableItem(id);
  return (
    <div ref={s.ref} style={s.style} className={`side-sortable${s.dragging ? " dragging" : ""}`}>
      {row(s.handle)}
      {below}
    </div>
  );
}

/**
 * 分类树。每一行和“全部 / 收藏”等项是同一种行，图标、名称、数量都对齐；
 * 子分类每级缩进 20px，有子分类的行在数量后面有展开 / 收起箭头。
 * 每一层单独拖动排序（只在同一层里换位置，不改项目的分类），子分类跟着上一层一起移动。
 */
function CategoryRows({
  nodes,
  depth,
  current,
  collapsed,
  onToggle,
  onPick,
  onReorder,
}: {
  nodes: CategoryNode[];
  depth: number;
  current: string | null;
  collapsed: Set<string>;
  onToggle: (key: string) => void;
  onPick: (key: string) => void;
  onReorder: (siblings: string[]) => void;
}) {
  const keys = nodes.map((n) => n.key);
  return (
    <SortableList ids={keys} onMove={(from, to) => onReorder(moveKey(keys, from, to))}>
      {nodes.map((n) => {
        const open = !collapsed.has(n.key);
        const hasChildren = n.children.length > 0;
        return (
          <SortableBlock
            key={n.key}
            id={n.key}
            row={(handle) => (
              <Item
                handle={handle}
                depth={depth}
                icon={open && hasChildren ? <FolderOpenOutlined /> : <FolderOutlined />}
                label={n.name}
                count={n.count}
                active={current === n.key}
                onClick={() => onPick(n.key)}
                trail={
                  hasChildren && (
                    <span
                      className="side-caret"
                      title={open ? "收起" : "展开"}
                      onClick={(e) => {
                        e.stopPropagation();
                        onToggle(n.key);
                      }}
                    >
                      {open ? <DownOutlined /> : <RightOutlined />}
                    </span>
                  )
                }
              />
            )}
            below={
              hasChildren &&
              open && (
                <CategoryRows
                  nodes={n.children}
                  depth={depth + 1}
                  current={current}
                  collapsed={collapsed}
                  onToggle={onToggle}
                  onPick={onPick}
                  onReorder={onReorder}
                />
              )
            }
          />
        );
      })}
    </SortableList>
  );
}

const moveKey = <K,>(keys: K[], from: K, to: K) => moveInSubset(keys, keys, from, to);

/** 标签、技术栈：一组可以拖动排序的行 */
function SortableRows({
  items,
  onReorder,
  render,
}: {
  items: [string, number][];
  onReorder: (keys: string[]) => void;
  render: (name: string, count: number, handle: Handle) => ReactNode;
}) {
  const keys = items.map(([k]) => k);
  return (
    <SortableList ids={keys} onMove={(from, to) => onReorder(moveKey(keys, from, to))}>
      {items.map(([k, n]) => (
        <SortableBlock key={k} id={k} row={(h) => render(k, n, h)} />
      ))}
    </SortableList>
  );
}

const STATUS_ORDER = Object.keys(STATUS_LABEL) as Status[];

function Section({ title, children }: { title: string; children: ReactNode }) {
  return (
    <div className="side-section">
      <div className="side-title">{title}</div>
      {children}
    </div>
  );
}

export function Sidebar() {
  const { projects, github, settings, saveSettings } = useStore();
  const nav = useNav();
  const f = nav.filter;
  const onProjects = nav.page === "projects";
  const categoryOrder = settings?.categoryOrder ?? [];
  const tagOrder = settings?.tagOrder ?? [];
  const stackOrder = settings?.stackOrder ?? [];
  const saveOrder = (patch: Partial<Settings>) => saveSettings(patch).catch(() => {});

  const counts = useMemo(
    () => ({
      all: projects.length,
      favorite: projects.filter((p) => p.favorite).length,
      recent: projects.filter((p) => p.lastOpenedAt).length,
      broken: projects.filter((p) => !p.exists).length,
    }),
    [projects],
  );
  const tree = useMemo(() => buildCategoryTree(projects, categoryOrder), [projects, categoryOrder]);
  /** 收起的分类（默认全部展开） */
  const [collapsed, setCollapsed] = useState<Set<string>>(() => new Set());
  const uncategorized = projects.filter((p) => !p.category).length;
  // 状态固定按 进行中 → 暂停 → 归档
  const statuses = useMemo(
    () => countBy(projects, (p) => [p.status]).sort((a, b) => STATUS_ORDER.indexOf(a[0] as Status) - STATUS_ORDER.indexOf(b[0] as Status)),
    [projects],
  );
  // 标签、技术栈按拖出来的顺序，没拖过的按项目数量排在后面
  const tags = useMemo(() => sortByOrder(countBy(projects, (p) => p.tags), (t) => t[0], tagOrder, () => 0), [projects, tagOrder]);
  const stacks = useMemo(() => sortByOrder(countBy(projects, (p) => p.stacks), (t) => t[0], stackOrder, () => 0), [projects, stackOrder]);
  const allCategories = useMemo(() => {
    const keys: string[] = [];
    const walk = (ns: CategoryNode[]) => ns.forEach((n) => (keys.push(n.key), walk(n.children)));
    walk(tree);
    return keys;
  }, [tree]);

  const setView = (view: View) => {
    nav.setFilter({ ...EMPTY_FILTER, view, query: f.query });
    nav.setPage("projects");
  };
  const patch = (p: Partial<typeof f>) => {
    nav.setFilter((old) => ({ ...old, ...p }));
    nav.setPage("projects");
  };
  const go = (p: Page) => nav.setPage(p);

  const views: [View, string, ReactNode][] = [
    ["all", "全部", <AppstoreOutlined />],
    ["favorite", "收藏", <StarOutlined />],
    ["recent", "最近打开", <ClockCircleOutlined />],
    ["broken", "路径失效", <WarningOutlined />],
  ];

  return (
    <div className="sidebar">
      <div className="side-scroll">
        <Section title="视图">
          {views.map(([v, label, icon]) => (
            <Item
              key={v}
              icon={icon}
              label={label}
              count={counts[v]}
              danger={v === "broken" && counts.broken > 0}
              active={onProjects && f.view === v}
              onClick={() => setView(v)}
            />
          ))}
        </Section>

        <Section title="分类">
          {tree.length === 0 && uncategorized === 0 ? (
            <div className="side-empty">暂无</div>
          ) : (
            <>
              <CategoryRows
                nodes={tree}
                depth={0}
                current={onProjects ? f.category : null}
                collapsed={collapsed}
                onToggle={(k) =>
                  setCollapsed((old) => {
                    const next = new Set(old);
                    if (!next.delete(k)) next.add(k);
                    return next;
                  })
                }
                // 再点一次已选中的分类就取消筛选
                onPick={(k) => patch({ category: f.category === k ? null : k })}
                onReorder={(siblings) => saveOrder({ categoryOrder: reorderGroup(categoryOrder, siblings, allCategories) })}
              />
              {uncategorized > 0 && (
                <Item
                  icon={<FolderOutlined />}
                  label="未分类"
                  count={uncategorized}
                  active={onProjects && f.category === ""}
                  onClick={() => patch({ category: f.category === "" ? null : "" })}
                />
              )}
            </>
          )}
        </Section>

        <Section title="状态">
          {statuses.map(([s, n]) => (
            <Item
              key={s}
              icon={<Dot tone={STATUS_TONE[s as Status] ?? "neutral"} />}
              label={STATUS_LABEL[s as Status] ?? s}
              count={n}
              active={onProjects && f.status === s}
              onClick={() => patch({ status: f.status === s ? null : (s as Status) })}
            />
          ))}
        </Section>

        {tags.length > 0 && (
          <Section title="标签">
            <SortableRows
              items={tags}
              onReorder={(keys) => saveOrder({ tagOrder: keys })}
              render={(t, n, handle) => (
                <Item
                  handle={handle}
                  icon={<span className="tag-dot">#</span>}
                  label={t}
                  count={n}
                  active={onProjects && f.tags.includes(t)}
                  onClick={() => patch({ tags: f.tags.includes(t) ? f.tags.filter((x) => x !== t) : [...f.tags, t] })}
                />
              )}
            />
          </Section>
        )}

        {stacks.length > 0 && (
          <Section title="技术栈">
            <SortableRows
              items={stacks}
              onReorder={(keys) => saveOrder({ stackOrder: keys })}
              render={(s, n, handle) => (
                <Item
                  handle={handle}
                  icon={<span className="tag-dot">◆</span>}
                  label={s}
                  count={n}
                  active={onProjects && f.stack === s}
                  onClick={() => patch({ stack: f.stack === s ? null : s })}
                />
              )}
            />
          </Section>
        )}
      </div>

      <div className="side-bottom">
        <Item icon={<CloudServerOutlined />} label="服务器" active={nav.page === "servers"} onClick={() => go("servers")} />
        <Item icon={<CodeSandboxOutlined />} label="运行环境" active={nav.page === "env"} onClick={() => go("env")} />
        <Item icon={<SearchOutlined />} label="扫描" active={nav.page === "scan"} onClick={() => go("scan")} />
        <Item icon={<SwapOutlined />} label="迁移" active={nav.page === "migration"} onClick={() => go("migration")} />
        <Item
          icon={<GithubOutlined />}
          label={github?.loggedIn ? `GitHub · ${github.login}` : "GitHub"}
          active={nav.page === "github"}
          onClick={() => go("github")}
        />
        <Item icon={<SettingOutlined />} label="设置" active={nav.page === "settings"} onClick={() => go("settings")} />
      </div>
    </div>
  );
}
