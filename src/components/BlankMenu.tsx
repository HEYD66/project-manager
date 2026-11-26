// 在空白区域右键时，在鼠标位置弹出菜单。点在 ignore 选择器匹配的元素（行、卡片）上时不处理，交给它们自己的菜单。
import { Dropdown } from "antd";
import type { MenuProps } from "antd";
import { useState, type CSSProperties, type ReactNode, type Ref, type UIEventHandler } from "react";
import { createPortal } from "react-dom";

/**
 * 在鼠标位置弹出的菜单。整个菜单和定位锚点都挂到 body 下：如果放在带动画、transform 或
 * backdrop-filter 的容器里，position: fixed 会以那个容器为参照，菜单就会偏离鼠标。
 */
export function CursorMenu({
  pos,
  items,
  onClick,
  onClose,
}: {
  pos: { x: number; y: number } | null;
  items: MenuProps["items"];
  onClick: (key: string) => void;
  onClose: () => void;
}) {
  if (!pos) return null;
  return createPortal(
    <Dropdown
      open
      onOpenChange={(o) => !o && onClose()}
      trigger={["contextMenu"]}
      menu={{
        items,
        onClick: ({ key }) => {
          onClose();
          onClick(key);
        },
      }}
    >
      <span style={{ position: "fixed", left: pos.x, top: pos.y, width: 1, height: 1, pointerEvents: "none" }} />
    </Dropdown>,
    document.body,
  );
}

interface Props {
  items: MenuProps["items"];
  onClick: (key: string) => void;
  ignore?: string;
  className?: string;
  style?: CSSProperties;
  children: ReactNode;
  /** 外层 div 的 ref（列表页用它恢复滚动位置） */
  divRef?: Ref<HTMLDivElement>;
  onScroll?: UIEventHandler<HTMLDivElement>;
}

const DEFAULT_IGNORE = ".ant-table-row, .project-card, .git-row, input, textarea, .ant-dropdown";

export function BlankMenu({ items, onClick, ignore = DEFAULT_IGNORE, className, style, children, divRef, onScroll }: Props) {
  const [pos, setPos] = useState<{ x: number; y: number } | null>(null);
  return (
    <div
      ref={divRef}
      className={className}
      style={style}
      onScroll={onScroll}
      onContextMenu={(e) => {
        const t = e.target as HTMLElement;
        if (t.closest(ignore)) return;
        e.preventDefault();
        setPos({ x: e.clientX, y: e.clientY });
      }}
    >
      {children}
      <CursorMenu pos={pos} items={items} onClick={onClick} onClose={() => setPos(null)} />
    </div>
  );
}
