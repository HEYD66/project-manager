// 拖动排序的公共部分（@dnd-kit）。不用网页自带的拖放：Tauri 在 Windows 上接管了文件拖放，网页里的 HTML5 拖放收不到事件。
import { HolderOutlined } from "@ant-design/icons";
import { closestCenter, DndContext, PointerSensor, useSensor, useSensors, type DragEndEvent, type Modifier, type UniqueIdentifier } from "@dnd-kit/core";
import { rectSortingStrategy, SortableContext, useSortable, verticalListSortingStrategy } from "@dnd-kit/sortable";
import { CSS } from "@dnd-kit/utilities";
import { createContext, useContext, type CSSProperties, type ReactNode } from "react";

const verticalOnly: Modifier = ({ transform }) => ({ ...transform, x: 0 });

/** 拖完松手时浏览器还会补一个 click，被拖的那一项会被当成点了一下（分类会被选中）。吞掉这一个 */
function swallowNextClick() {
  const stop = (e: MouseEvent) => {
    e.stopPropagation();
    e.preventDefault();
  };
  window.addEventListener("click", stop, { capture: true, once: true });
  setTimeout(() => window.removeEventListener("click", stop, { capture: true }), 0);
}

/** 一组可以互相换位置的项。onMove(from, to)：把 from 放到 to 现在的位置 */
export function SortableList<K extends UniqueIdentifier>({
  ids,
  onMove,
  grid,
  children,
}: {
  ids: K[];
  onMove: (from: K, to: K) => void;
  /** 卡片这种多列排布；默认是上下一列 */
  grid?: boolean;
  children: ReactNode;
}) {
  // 按下后移动 5 像素才算开始拖，不影响单击和双击
  const sensors = useSensors(useSensor(PointerSensor, { activationConstraint: { distance: 5 } }));
  const onDragEnd = ({ active, over }: DragEndEvent) => {
    swallowNextClick();
    if (over && active.id !== over.id) onMove(active.id as K, over.id as K);
  };
  return (
    <DndContext
      sensors={sensors}
      collisionDetection={closestCenter}
      modifiers={grid ? undefined : [verticalOnly]}
      onDragEnd={onDragEnd}
      onDragCancel={swallowNextClick}
    >
      <SortableContext items={ids} strategy={grid ? rectSortingStrategy : verticalListSortingStrategy}>
        {children}
      </SortableContext>
    </DndContext>
  );
}

/** 列表里的一项。ref / style 给整块，handle 给按住拖的地方（可以是整块本身） */
export function useSortableItem(id: UniqueIdentifier, disabled = false) {
  const s = useSortable({ id, disabled });
  const style: CSSProperties = {
    transform: CSS.Translate.toString(s.transform),
    transition: s.transition,
    ...(s.isDragging ? { position: "relative", zIndex: 10 } : null),
  };
  return {
    ref: s.setNodeRef,
    style,
    dragging: s.isDragging,
    handle: { ref: s.setActivatorNodeRef, ...s.listeners },
  };
}

type Handle = ReturnType<typeof useSortableItem>["handle"] | null;
export const HandleCtx = createContext<Handle>(null);

/** 拖动把手（⋮⋮），从外层的 HandleCtx 拿到要绑的事件；不能拖时不显示 */
export function DragHandle() {
  const h = useContext(HandleCtx);
  if (!h) return null;
  return (
    <span className="drag-handle" title="按住拖动调整顺序" {...h} onClick={(e) => e.stopPropagation()}>
      <HolderOutlined />
    </span>
  );
}
