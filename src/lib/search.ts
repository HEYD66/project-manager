// 项目搜索与筛选（纯函数，便于测试）。
import { pinyin } from "pinyin-pro";
import type { Project, Status } from "../api/types";
import { sortByOrder } from "./manualOrder";

export type View = "all" | "favorite" | "recent" | "broken";

export interface Filter {
  view: View;
  /** 分类前缀，例如 "工作" 会同时匹配 "工作/客户A" */
  category: string | null;
  status: Status | null;
  tags: string[];
  stack: string | null;
  query: string;
}

export const EMPTY_FILTER: Filter = { view: "all", category: null, status: null, tags: [], stack: null, query: "" };

const HAN = /[\u3400-\u9fff]/;
const pyCache = new Map<string, { full: string; initials: string }>();

/** 文本的全拼和首字母（小写、去空格）。没有汉字时两者都等于原文。 */
export function pinyinKeys(text: string): { full: string; initials: string } {
  const hit = pyCache.get(text);
  if (hit) return hit;
  let res: { full: string; initials: string };
  if (!HAN.test(text)) {
    const t = text.toLowerCase().replace(/\s+/g, "");
    res = { full: t, initials: t };
  } else {
    const parts = pinyin(text, { toneType: "none", type: "array" }).map((s) => s.toLowerCase().replace(/\s+/g, ""));
    res = {
      full: parts.join(""),
      initials: parts.map((s) => s.charAt(0)).join(""),
    };
  }
  pyCache.set(text, res);
  return res;
}

function termMatches(p: Project, term: string): boolean {
  const plain = [p.name, p.path, p.notes, p.category, ...p.tags, ...p.stacks];
  if (plain.some((f) => f.toLowerCase().includes(term))) return true;
  // 拼音只对名称、分类、标签生效
  if (!/^[a-z0-9]+$/.test(term)) return false;
  return [p.name, p.category, ...p.tags].some((f) => {
    if (!HAN.test(f)) return false;
    const k = pinyinKeys(f);
    return k.initials.includes(term) || k.full.includes(term);
  });
}

/** 空格分隔的多个关键词需要全部命中 */
export function matchesQuery(p: Project, query: string): boolean {
  const terms = query.trim().toLowerCase().split(/\s+/).filter(Boolean);
  return terms.every((t) => termMatches(p, t));
}

export function inCategory(p: Project, cat: string): boolean {
  return p.category === cat || p.category.startsWith(cat + "/");
}

export function applyFilter(list: Project[], f: Filter): Project[] {
  let out = list.filter((p) => {
    if (f.view === "favorite" && !p.favorite) return false;
    if (f.view === "recent" && !p.lastOpenedAt) return false;
    if (f.view === "broken" && p.exists) return false;
    if (f.category !== null && !inCategory(p, f.category)) return false;
    if (f.status && p.status !== f.status) return false;
    if (f.stack && !p.stacks.includes(f.stack)) return false;
    if (f.tags.length && !f.tags.every((t) => p.tags.includes(t))) return false;
    return matchesQuery(p, f.query);
  });
  if (f.view === "recent") {
    out = [...out].sort((a, b) => (b.lastOpenedAt ?? "").localeCompare(a.lastOpenedAt ?? "")).slice(0, 30);
  }
  return out;
}

export interface CategoryNode {
  key: string;
  name: string;
  count: number;
  children: CategoryNode[];
}

/**
 * 由项目分类（用 / 分隔）构造分类树，数量包含子分类。
 * 每一层按 order（分类全名，用户拖出来的顺序）排，没拖过的按名称排在后面。
 */
export function buildCategoryTree(list: Project[], order: string[] = []): CategoryNode[] {
  const root: CategoryNode = { key: "", name: "", count: 0, children: [] };
  for (const p of list) {
    if (!p.category) continue;
    let node = root;
    const parts = p.category.split("/");
    parts.forEach((part, i) => {
      const key = parts.slice(0, i + 1).join("/");
      let child = node.children.find((c) => c.key === key);
      if (!child) {
        child = { key, name: part, count: 0, children: [] };
        node.children.push(child);
      }
      child.count++;
      node = child;
    });
  }
  const byName = (a: CategoryNode, b: CategoryNode) => a.name.localeCompare(b.name, "zh-CN");
  const sort = (nodes: CategoryNode[]): CategoryNode[] =>
    sortByOrder(nodes, (n) => n.key, order, byName).map((n) => ({ ...n, children: sort(n.children) }));
  return sort(root.children);
}

/** 统计某个字段各取值的数量，按数量降序 */
export function countBy(list: Project[], pick: (p: Project) => string[]): [string, number][] {
  const m = new Map<string, number>();
  for (const p of list) for (const v of pick(p)) m.set(v, (m.get(v) ?? 0) + 1);
  return [...m.entries()].sort((a, b) => b[1] - a[1] || a[0].localeCompare(b[0], "zh-CN"));
}
