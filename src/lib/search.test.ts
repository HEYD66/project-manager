import { describe, expect, it } from "vitest";
import type { Project } from "../api/types";
import { applyFilter, buildCategoryTree, countBy, EMPTY_FILTER, matchesQuery, pinyinKeys } from "./search";

function proj(over: Partial<Project>): Project {
  return {
    id: 1,
    name: "x",
    path: "D:\\x",
    category: "",
    status: "active",
    stacks: [],
    notes: "",
    favorite: false,
    gitRemote: null,
    defaultLauncher: null,
    releaseRepo: null,
    tags: [],
    addedAt: "2026-01-01T00:00:00+08:00",
    lastOpenedAt: null,
    exists: true,
    modifiedAt: null,
    ...over,
  };
}

const list: Project[] = [
  proj({ id: 1, name: "商城后台", path: "D:\\work\\shop-admin", category: "工作/客户A", tags: ["后台"], stacks: ["Node"], favorite: true, lastOpenedAt: "2026-10-01T00:00:00+08:00" }),
  proj({ id: 2, name: "data-tool", path: "E:\\tmp\\data-tool", category: "个人", stacks: ["Python"], status: "paused", notes: "数据清洗脚本", lastOpenedAt: "2026-11-01T00:00:00+08:00" }),
  proj({ id: 3, name: "old-site", path: "D:\\old", category: "工作/客户B", status: "archived", exists: false, tags: ["后台", "客户B"] }),
];

describe("拼音搜索", () => {
  it("生成首字母和全拼", () => {
    expect(pinyinKeys("商城后台")).toEqual({ full: "shangchenghoutai", initials: "scht" });
    const mixed = pinyinKeys("Shop 后台");
    expect(mixed.full).toBe("shophoutai");
    expect(mixed.initials.endsWith("ht")).toBe(true);
    expect(pinyinKeys("data-tool")).toEqual({ full: "data-tool", initials: "data-tool" });
  });

  it("sc 能找到商城后台", () => {
    expect(matchesQuery(list[0], "sc")).toBe(true);
    expect(matchesQuery(list[0], "shangcheng")).toBe(true);
    expect(matchesQuery(list[1], "sc")).toBe(false);
  });

  it("匹配名称、路径、备注、标签，多个关键词需同时命中", () => {
    expect(matchesQuery(list[1], "清洗")).toBe(true);
    expect(matchesQuery(list[0], "shop-admin")).toBe(true);
    expect(matchesQuery(list[2], "客户b")).toBe(true);
    expect(matchesQuery(list[0], "sc node")).toBe(true);
    expect(matchesQuery(list[0], "sc python")).toBe(false);
    expect(matchesQuery(list[0], "  ")).toBe(true);
  });
});

describe("组合筛选", () => {
  it("视图", () => {
    expect(applyFilter(list, { ...EMPTY_FILTER, view: "favorite" }).map((p) => p.id)).toEqual([1]);
    expect(applyFilter(list, { ...EMPTY_FILTER, view: "broken" }).map((p) => p.id)).toEqual([3]);
    // 最近打开按时间倒序
    expect(applyFilter(list, { ...EMPTY_FILTER, view: "recent" }).map((p) => p.id)).toEqual([2, 1]);
  });

  it("分类前缀、状态、标签、技术栈叠加", () => {
    expect(applyFilter(list, { ...EMPTY_FILTER, category: "工作" }).map((p) => p.id)).toEqual([1, 3]);
    expect(applyFilter(list, { ...EMPTY_FILTER, category: "工作/客户A" }).map((p) => p.id)).toEqual([1]);
    expect(applyFilter(list, { ...EMPTY_FILTER, category: "工" }).length).toBe(0);
    expect(applyFilter(list, { ...EMPTY_FILTER, tags: ["后台"] }).map((p) => p.id)).toEqual([1, 3]);
    expect(applyFilter(list, { ...EMPTY_FILTER, tags: ["后台", "客户B"] }).map((p) => p.id)).toEqual([3]);
    expect(applyFilter(list, { ...EMPTY_FILTER, category: "工作", status: "archived" }).map((p) => p.id)).toEqual([3]);
    expect(applyFilter(list, { ...EMPTY_FILTER, stack: "Python", query: "data" }).map((p) => p.id)).toEqual([2]);
  });
});

describe("分类树和计数", () => {
  it("数量包含子分类", () => {
    const tree = buildCategoryTree(list);
    const work = tree.find((n) => n.name === "工作")!;
    expect(work.count).toBe(2);
    expect(work.children.map((c) => [c.key, c.count])).toEqual([
      ["工作/客户A", 1],
      ["工作/客户B", 1],
    ]);
  });

  it("countBy 按数量降序", () => {
    expect(countBy(list, (p) => p.tags)).toEqual([
      ["后台", 2],
      ["客户B", 1],
    ]);
  });
});
