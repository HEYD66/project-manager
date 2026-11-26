// 卡片视图。
import { Card, Checkbox, Dropdown, Space, Tag, Typography } from "antd";
import { StarFilled, StarOutlined, WarningOutlined } from "@ant-design/icons";
import { useEffect, useRef, type ReactNode } from "react";
import { STATUS_LABEL, type Project } from "../api";
import { relativeTime } from "../lib/format";
import { useStore } from "../store";
import type { ProjectActions } from "./actions";
import { Chip, STATUS_TONE } from "./Chips";
import { GitBadge } from "./GitBadge";
import { OpenButton } from "./OpenButton";
import { DragHandle, HandleCtx, SortableList, useSortableItem } from "./Sortable";

interface Props {
  list: Project[];
  actions: ProjectActions;
  selected: number[];
  onSelect: (ids: number[]) => void;
  activeId: number | null;
  onActive: (id: number) => void;
  /** 手动顺序时才有：把 from 拖到 to 的位置 */
  onMove?: (from: number, to: number) => void;
}

/** 一张卡片占的格子；手动顺序时按住勾选框左边的把手可以拖 */
function CardCell({ id, dragOn, children }: { id: number; dragOn: boolean; children: ReactNode }) {
  const s = useSortableItem(id, !dragOn);
  return (
    <div ref={s.ref} style={s.style} className={`card-cell${s.dragging ? " card-dragging" : ""}`}>
      <HandleCtx.Provider value={dragOn ? s.handle : null}>{children}</HandleCtx.Provider>
    </div>
  );
}

export function ProjectCards({ list, actions, selected, onSelect, activeId, onActive, onMove }: Props) {
  const { git } = useStore();
  const wrap = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (activeId === null) return;
    wrap.current?.querySelector(`[data-card-id="${activeId}"]`)?.scrollIntoView({ block: "nearest" });
  }, [activeId]);

  const toggle = (id: number, on: boolean) => onSelect(on ? [...selected, id] : selected.filter((x) => x !== id));

  return (
    <SortableList grid ids={list.map((p) => p.id)} onMove={(from, to) => onMove?.(from, to)}>
      <div ref={wrap} className="cards-wrap">
        {list.map((p) => (
          <CardCell key={p.id} id={p.id} dragOn={!!onMove}>
            <Dropdown
              trigger={["contextMenu"]}
              menu={{ items: actions.menuItems(p), onClick: ({ key }) => actions.onMenuClick(p, key) }}
            >
              <Card
                size="small"
                hoverable
                data-card-id={p.id}
                className={`project-card card-st-${p.status} ${p.id === activeId ? "card-active" : ""} ${p.exists ? "" : "row-broken"}`}
                onClick={() => onActive(p.id)}
                onDoubleClick={() => actions.browse(p)}
              >
                <div className="card-head">
                  <DragHandle />
                  <Checkbox
                    checked={selected.includes(p.id)}
                    onClick={(e) => e.stopPropagation()}
                    onChange={(e) => toggle(p.id, e.target.checked)}
                  />
                  <Typography.Text strong ellipsis className="card-title" delete={!p.exists}>
                    {p.name}
                  </Typography.Text>
                  <span
                    className={`fav-star ${p.favorite ? "on" : ""}`}
                    onClick={(e) => {
                      e.stopPropagation();
                      actions.toggleFavorite(p);
                    }}
                  >
                    {p.favorite ? <StarFilled /> : <StarOutlined />}
                  </span>
                </div>
                <Typography.Text type="secondary" ellipsis className="card-path" title={p.path}>
                  {p.path}
                </Typography.Text>
                {p.notes.trim() && (
                  <div className="card-note" title={p.notes.trim()}>
                    {p.notes.trim()}
                  </div>
                )}
                <div className="card-meta">
                  <Space size={[4, 4]} wrap>
                    {!p.exists && (
                      <Tag color="error" icon={<WarningOutlined />}>
                        路径不存在
                      </Tag>
                    )}
                    {p.status !== "active" && <Chip dot={STATUS_TONE[p.status]}>{STATUS_LABEL[p.status]}</Chip>}
                    {p.category && <Chip face="yellow">{p.category}</Chip>}
                    {p.stacks.map((s) => (
                      <Chip key={s} face="blue">
                        {s}
                      </Chip>
                    ))}
                    {p.tags.map((t) => (
                      <Chip key={t} face="orange">
                        #{t}
                      </Chip>
                    ))}
                  </Space>
                </div>
                <div className="card-foot">
                  <span
                    className={git[p.id]?.isRepo ? "git-link" : undefined}
                    onClick={(e) => {
                      if (!git[p.id]?.isRepo) return;
                      e.stopPropagation();
                      actions.history(p);
                    }}
                  >
                    {p.exists ? <GitBadge info={git[p.id]} /> : null}
                  </span>
                  <span className="time-cell">{relativeTime(p.modifiedAt)}</span>
                  <span onClick={(e) => e.stopPropagation()}>
                    <OpenButton p={p} actions={actions} />
                  </span>
                </div>
              </Card>
            </Dropdown>
          </CardCell>
        ))}
      </div>
    </SortableList>
  );
}
