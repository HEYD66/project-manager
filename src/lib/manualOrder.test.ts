import { describe, expect, it } from "vitest";
import { moveInSubset, reorderGroup, sortByOrder } from "./manualOrder";

const byName = (a: string, b: string) => a.localeCompare(b);

describe("sortByOrder", () => {
  it("按保存的顺序排，没保存过的按原规则接在后面", () => {
    expect(sortByOrder(["d", "a", "c", "b"], (x) => x, ["c", "a"], byName)).toEqual(["c", "a", "b", "d"]);
  });
  it("unlistedFirst 时没保存过的放前面", () => {
    expect(sortByOrder(["d", "a", "c", "b"], (x) => x, ["c", "a"], byName, true)).toEqual(["b", "d", "c", "a"]);
  });
  it("顺序里有已经不存在的键也不影响", () => {
    expect(sortByOrder(["a", "b"], (x) => x, ["z", "b", "a"], byName)).toEqual(["b", "a"]);
  });
});

describe("moveInSubset", () => {
  it("全部可见时就是普通的拖动", () => {
    expect(moveInSubset([1, 2, 3, 4], [1, 2, 3, 4], 1, 3)).toEqual([2, 3, 1, 4]);
    expect(moveInSubset([1, 2, 3, 4], [1, 2, 3, 4], 4, 2)).toEqual([1, 4, 2, 3]);
  });
  it("筛选后拖动，看不见的项目位置不变", () => {
    // 可见的是 2、4、6，把 6 拖到 2 前面
    expect(moveInSubset([1, 2, 3, 4, 5, 6], [2, 4, 6], 6, 2)).toEqual([1, 6, 3, 2, 5, 4]);
  });
  it("拖到原位或者键不在列表里时不变", () => {
    expect(moveInSubset([1, 2, 3], [1, 2, 3], 2, 2)).toEqual([1, 2, 3]);
    expect(moveInSubset([1, 2, 3], [1, 2, 3], 9, 2)).toEqual([1, 2, 3]);
  });
});

describe("reorderGroup", () => {
  it("同层换顺序，别的层的先后不变，不存在的键被清掉", () => {
    const order = ["工作", "工作/客户B", "个人", "已删除", "工作/客户A"];
    const existing = ["工作", "个人", "工作/客户A", "工作/客户B"];
    expect(reorderGroup(order, ["个人", "工作"], existing)).toEqual(["工作/客户B", "工作/客户A", "个人", "工作"]);
  });
});
