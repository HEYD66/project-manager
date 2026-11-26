// 表格视图：每个项目两行（名称 + 灰色路径），右键菜单，双击进入文件浏览。
import { Dropdown, Space, Table, Tag, Tooltip, Typography } from "antd";
import type { MenuProps, TableProps } from "antd";
import { FileTextOutlined, StarFilled, StarOutlined, WarningOutlined } from "@ant-design/icons";
import { createContext, useContext, useEffect, useLayoutEffect, useRef, useState, type HTMLAttributes } from "react";
import { STATUS_LABEL, type Project } from "../api";
import { fullTime, notePreview, relativeTime } from "../lib/format";
import { COL_WIDTH, hiddenColumns, type HideableCol } from "../lib/tableColumns";
import { useStore } from "../store";
import type { ProjectActions } from "./actions";
import { Chip, STATUS_TONE } from "./Chips";
import { GitBadge } from "./GitBadge";
import { OpenButton } from "./OpenButton";
import { DragHandle, HandleCtx, SortableList, useSortableItem } from "./Sortable";

import { MANUAL_SORT, type SortKey, type SortState } from "../lib/listState";
export type { SortKey, SortState };

const MenuCtx = createContext<(id: number) => MenuProps | undefined>(() => undefined);
/** 手动顺序时行可以拖动 */
const DragOnCtx = createContext(false);
/** 拖动把手那一列的宽度（只在手动顺序时有这一列） */
const DRAG_COL = 24;

type RowProps = HTMLAttributes<HTMLTableRowElement> & { "data-row-key"?: string | number };

function ContextRow(props: RowProps) {
  const key = props["data-row-key"];
  if (key === undefined) return <tr {...props} />;
  return <ProjectRow rowId={Number(key)} {...props} />;
}

/** 项目行：右键菜单；手动顺序时按住第一列的把手可以拖 */
function ProjectRow({ rowId: id, ...props }: RowProps & { rowId: number }) {
  const getMenu = useContext(MenuCtx);
  const dragOn = useContext(DragOnCtx);
  const s = useSortableItem(id, !dragOn);
  const menu = getMenu(id);
  const row = (
    <tr {...props} ref={s.ref} style={{ ...props.style, ...s.style }} className={`${props.className ?? ""}${s.dragging ? " row-dragging" : ""}`}>
      <HandleCtx.Provider value={dragOn ? s.handle : null}>{props.children}</HandleCtx.Provider>
    </tr>
  );
  if (!menu) return row;
  return (
    <Dropdown trigger={["contextMenu"]} menu={menu}>
      {row}
    </Dropdown>
  );
}

interface Props {
  list: Project[];
  actions: ProjectActions;
  selected: number[];
  onSelect: (ids: number[]) => void;
  activeId: number | null;
  onActive: (id: number) => void;
  sort: SortState;
  onSort: (s: SortState) => void;
  /** 手动顺序时才有：把 from 拖到 to 的位置 */
  onMove?: (from: number, to: number) => void;
}

export function ProjectTable({ list, actions, selected, onSelect, activeId, onActive, sort, onSort, onMove }: Props) {
  const { git } = useStore();
  const wrap = useRef<HTMLDivElement>(null);

  // 键盘选中的行滚动到可见区域
  useEffect(() => {
    if (activeId === null) return;
    wrap.current?.querySelector(`tr[data-row-key="${activeId}"]`)?.scrollIntoView({ block: "nearest" });
  }, [activeId]);

  // 表格的宽度：窗口窄到名称列放不下时，按 lib/tableColumns 的顺序藏掉几列
  const [width, setWidth] = useState(0);
  useLayoutEffect(() => {
    const el = wrap.current;
    if (!el) return;
    setWidth(el.clientWidth);
    const ro = new ResizeObserver(() => setWidth(el.clientWidth));
    ro.observe(el);
    return () => ro.disconnect();
  }, []);
  const hidden = hiddenColumns(width - (onMove ? DRAG_COL : 0), sort.key);

  const so = (k: SortKey) => (sort.key === k ? sort.order : null);

  const allColumns: NonNullable<TableProps<Project>["columns"]> = [
    {
      key: "fav",
      width: COL_WIDTH.fav,
      render: (_, p) => (
        <span
          className={`fav-star ${p.favorite ? "on" : ""}`}
          onClick={(e) => {
            e.stopPropagation();
            actions.toggleFavorite(p);
          }}
        >
          {p.favorite ? <StarFilled /> : <StarOutlined />}
        </span>
      ),
    },
    {
      title: "名称 / 路径",
      key: "name",
      sorter: true,
      sortOrder: so("name"),
      ellipsis: true,
      render: (_, p) => (
        <div className="name-cell">
          <div className="name-line">
            <Typography.Text strong delete={!p.exists} className="name-text" title={p.name}>
              {p.name}
            </Typography.Text>
            {!p.exists && (
              <Tag color="error" icon={<WarningOutlined />} style={{ marginLeft: 8 }}>
                路径不存在
              </Tag>
            )}
            {p.status !== "active" && (
              <Chip dot={STATUS_TONE[p.status]} style={{ marginLeft: 8 }}>
                {STATUS_LABEL[p.status]}
              </Chip>
            )}
          </div>
          <Typography.Text type="secondary" className="path-line" title={p.path}>
            {p.path}
          </Typography.Text>
          {notePreview(p.notes) && (
            <div className="note-line" title={p.notes.trim()}>
              <FileTextOutlined className="note-icon" />
              {notePreview(p.notes)}
            </div>
          )}
        </div>
      ),
    },
    {
      title: "分类",
      key: "category",
      width: COL_WIDTH.category,
      sorter: true,
      sortOrder: so("category"),
      ellipsis: true,
      render: (_, p) => p.category || <Typography.Text type="secondary">—</Typography.Text>,
    },
    {
      title: "标签",
      key: "tags",
      width: COL_WIDTH.tags,
      render: (_, p) => (
        <Space size={[4, 4]} wrap>
          {p.tags.map((t) => (
            <Chip key={t} face="orange">
              {t}
            </Chip>
          ))}
        </Space>
      ),
    },
    {
      title: "技术栈",
      key: "stack",
      width: COL_WIDTH.stack,
      render: (_, p) => (
        <Space size={[4, 4]} wrap>
          {p.stacks.map((s) => (
            <Chip key={s} face="blue">
              {s}
            </Chip>
          ))}
        </Space>
      ),
    },
    {
      title: "Git",
      key: "git",
      width: COL_WIDTH.git,
      render: (_, p) =>
        p.exists ? (
          <span
            className={git[p.id]?.isRepo ? "git-link" : undefined}
            onClick={(e) => {
              if (!git[p.id]?.isRepo) return;
              e.stopPropagation();
              actions.history(p);
            }}
          >
            <GitBadge info={git[p.id]} />
          </span>
        ) : (
          "—"
        ),
    },
    {
      title: "最近修改",
      key: "modified",
      width: COL_WIDTH.modified,
      sorter: true,
      sortOrder: so("modified"),
      render: (_, p) => (
        <Tooltip title={fullTime(p.modifiedAt)}>
          <span className="time-cell">{relativeTime(p.modifiedAt)}</span>
        </Tooltip>
      ),
    },
    {
      title: "最近打开",
      key: "opened",
      width: COL_WIDTH.opened,
      sorter: true,
      sortOrder: so("opened"),
      render: (_, p) => (
        <Tooltip title={fullTime(p.lastOpenedAt)}>
          <span className="time-cell">{relativeTime(p.lastOpenedAt)}</span>
        </Tooltip>
      ),
    },
    {
      title: "打开",
      key: "open",
      width: COL_WIDTH.open,
      render: (_, p) => <OpenButton p={p} actions={actions} />,
    },
  ];
  const shown = allColumns.filter((c) => !hidden.has(c.key as HideableCol));
  // 把手放在最左边，勾选框在它右边
  const columns = onMove
    ? [{ key: "drag", width: DRAG_COL, className: "drag-cell", render: () => <DragHandle /> }, Table.SELECTION_COLUMN, ...shown]
    : shown;

  const getMenu = (id: number): MenuProps | undefined => {
    const p = list.find((x) => x.id === id);
    if (!p) return undefined;
    return { items: actions.menuItems(p), onClick: ({ key }) => actions.onMenuClick(p, key) };
  };

  return (
    <div ref={wrap} className="table-wrap">
      <MenuCtx.Provider value={getMenu}>
        <DragOnCtx.Provider value={!!onMove}>
          <SortableList ids={list.map((p) => p.id)} onMove={(from, to) => onMove?.(from, to)}>
            <Table<Project>
              rowKey="id"
              size="small"
              columns={columns}
              dataSource={list}
              pagination={false}
              sticky
              components={{ body: { row: ContextRow } }}
              rowSelection={{
                selectedRowKeys: selected,
                onChange: (keys) => onSelect(keys.map(Number)),
                columnWidth: COL_WIDTH.select,
              }}
              rowClassName={(p) => [p.id === activeId ? "row-active" : "", p.exists ? "" : "row-broken"].join(" ")}
              onRow={(p) => ({
                onClick: () => onActive(p.id),
                onDoubleClick: () => actions.browse(p),
              })}
              onChange={(_, __, sorter) => {
                const s = Array.isArray(sorter) ? sorter[0] : sorter;
                if (s?.columnKey && s.order) onSort({ key: s.columnKey as SortKey, order: s.order });
                // 取消列排序就回到手动顺序
                else onSort(MANUAL_SORT);
              }}
              showSorterTooltip={false}
            />
          </SortableList>
        </DragOnCtx.Provider>
      </MenuCtx.Provider>
    </div>
  );
}
