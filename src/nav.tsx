// 页面导航和共享的界面状态（筛选条件、正在编辑的项目）。
import { createContext, useContext } from "react";
import type { Filter } from "./lib/search";

export type Page = "projects" | "browser" | "scan" | "migration" | "github" | "env" | "servers" | "settings";
export type BrowseTab = "files" | "edit" | "git";

export interface Nav {
  page: Page;
  setPage: (p: Page) => void;
  filter: Filter;
  setFilter: (f: Filter | ((old: Filter) => Filter)) => void;
  browse: (projectId: number, tab?: BrowseTab) => void;
  browseId: number | null;
  browseTab: BrowseTab;
  setBrowseTab: (t: BrowseTab) => void;
  migrate: (projectIds: number[]) => void;
  migrateIds: number[];
  edit: (projectId: number | null) => void;
  editId: number | null;
  focusSearch: () => void;
  /** 打开“新建项目”弹窗，可带默认分类 */
  newProject: (category?: string) => void;
  addExisting: () => void;
  /** 打开项目的 GitHub 同步 / 上传弹窗 */
  sync: (projectId: number) => void;
  /** 打开“发布 Release”弹窗 */
  release: (projectId: number) => void;
}

export const NavCtx = createContext<Nav | null>(null);

export function useNav(): Nav {
  const n = useContext(NavCtx);
  if (!n) throw new Error("useNav 必须在 NavCtx 内使用");
  return n;
}
