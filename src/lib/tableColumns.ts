// 项目表格的列宽，和表格变窄时先藏哪些列。
// 名称列没有固定宽度，拿的是其他列剩下的。其他列原来加起来 962，默认窗口（1360 宽）下表格只有 1061 宽，名称列只剩 99：
// 名字被旁边的列挡住；窗口再窄一点名称列就整个没了。所以其他列收紧，剩下不够名称列的最小宽度时按顺序藏列。
// 这些宽度是按内容量出来的（「打开」按钮、Git 标记、时间列的表头），再改小之前先在演示模式里看一眼
import type { SortKey } from "./listState";

export const COL_WIDTH = {
  select: 36,
  fav: 36,
  category: 112,
  tags: 124,
  stack: 104,
  git: 140,
  modified: 100,
  opened: 100,
  open: 132,
} as const;

export type HideableCol = "stack" | "tags" | "modified" | "category" | "git";

/** 放不下时藏列的先后。名称、最近打开、「打开」按钮不藏 */
export const HIDE_ORDER: HideableCol[] = ["stack", "tags", "modified", "category", "git"];

/** 名称列至少留这么宽（默认窗口下所有列都在时它是 177） */
export const NAME_MIN = 170;

export const FIXED_TOTAL = Object.values(COL_WIDTH).reduce((a, b) => a + b, 0);

/**
 * 表格宽 width 时要藏掉的列。width 是 0（还没量到）时不藏。
 * 正在按它排序的列不藏：不然列表按一个看不见的列排着，表头上也没有箭头。
 */
export function hiddenColumns(width: number, sortKey?: SortKey): Set<HideableCol> {
  const hidden = new Set<HideableCol>();
  if (!(width > 0)) return hidden;
  let name = width - FIXED_TOTAL;
  for (const col of HIDE_ORDER) {
    if (name >= NAME_MIN) break;
    if (col === sortKey) continue;
    hidden.add(col);
    name += COL_WIDTH[col];
  }
  return hidden;
}
