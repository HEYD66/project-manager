// 项目列表的界面状态：排序（存进设置，重启后保留）和离开列表页时的选择、滚动位置（只在内存里）。

/** manual 是用户拖出来的顺序（设置里的 projectOrder），不按任何列排 */
export type SortKey = "manual" | "name" | "category" | "modified" | "opened";
export interface SortState {
  key: SortKey;
  order: "ascend" | "descend";
}

export const DEFAULT_SORT: SortState = { key: "opened", order: "descend" };
export const MANUAL_SORT: SortState = { key: "manual", order: "ascend" };
const KEYS: SortKey[] = ["name", "category", "modified", "opened"];

/** 设置里的 "opened:descend" / "manual" → SortState；格式不对时用默认排序 */
export function parseSort(s: string | null | undefined): SortState {
  if (s === "manual") return MANUAL_SORT;
  const [key, order] = (s ?? "").split(":");
  if (KEYS.includes(key as SortKey) && (order === "ascend" || order === "descend")) {
    return { key: key as SortKey, order };
  }
  return DEFAULT_SORT;
}

export function formatSort(s: SortState): string {
  return s.key === "manual" ? "manual" : `${s.key}:${s.order}`;
}

/**
 * 切到文件浏览等页面时，列表页会卸载；回来时用这里记下的状态恢复。
 * 主窗口只有一个列表页，用模块级变量就够了。
 */
export const listMemory: { selected: number[]; activeId: number | null; scrollTop: number } = {
  selected: [],
  activeId: null,
  scrollTop: 0,
};
