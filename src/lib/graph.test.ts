import { describe, expect, it } from "vitest";
import { layoutGraph } from "./graph";

const c = (hash: string, ...parents: string[]) => ({ hash, parents });

describe("提交图车道布局", () => {
  it("一条直线", () => {
    const rows = layoutGraph([c("c", "b"), c("b", "a"), c("a")]);
    expect(rows.map((r) => r.col)).toEqual([0, 0, 0]);
    expect(rows[0].up).toEqual([]);
    expect(rows[1].up).toEqual([{ from: 0, to: 0, lane: 0 }]);
    expect(rows[2].down).toEqual([]);
    expect(rows.every((r) => r.width === 1)).toBe(true);
  });

  it("分叉后合并", () => {
    //   m        合并 x 和 y
    //   |\
    //   x y
    //   |/
    //   a
    const rows = layoutGraph([c("m", "x", "y"), c("x", "a"), c("y", "a"), c("a")]);
    expect(rows.map((r) => r.col)).toEqual([0, 0, 1, 0]);
    expect(rows[0].down).toEqual([
      { from: 0, to: 0, lane: 0 },
      { from: 0, to: 1, lane: 1 },
    ]);
    // y 的父提交 a 已经在车道 0 等待，所以 y 向左连回去
    expect(rows[2].down).toEqual([
      { from: 1, to: 0, lane: 0 },
      { from: 0, to: 0, lane: 0 },
    ]);
    expect(rows[3].up).toEqual([{ from: 0, to: 0, lane: 0 }]);
    expect(Math.max(...rows.map((r) => r.width))).toBe(2);
  });

  it("两个分支头指向同一个父提交", () => {
    const rows = layoutGraph([c("d1", "a"), c("m1", "a"), c("a")]);
    expect(rows.map((r) => r.col)).toEqual([0, 1, 0]);
    // m1 的父提交 a 已在车道 0：从列 1 连到列 0
    expect(rows[1].down).toContainEqual({ from: 1, to: 0, lane: 0 });
    // 车道 1 释放后不再占宽度
    expect(rows[2].width).toBe(1);
  });

  it("合并之后主线回到最左边的车道", () => {
    // 和 git log --graph 一样的结构：两个分支合并进 main，分支起点在 main 更早的提交上
    const rows = layoutGraph([
      c("H", "M2"),
      c("M2", "M1", "F"),
      c("F", "C2"),
      c("M1", "C3", "L3"),
      c("L3", "L2"),
      c("L2", "L1"),
      c("L1", "C1"),
      c("C3", "C2"),
      c("C2", "C1"),
      c("C1", "R"),
      c("R"),
    ]);
    const col = Object.fromEntries(["H", "M2", "F", "M1", "L3", "L2", "L1", "C3", "C2", "C1", "R"].map((h, i) => [h, rows[i].col]));
    // main 上的提交都在车道 0
    for (const h of ["H", "M2", "M1", "C3", "C2", "C1", "R"]) expect(col[h]).toBe(0);
    expect(col.F).toBe(1);
    expect(col.L3).toBe(2);
    // C3 把等待 C2 的车道 1 收回到车道 0
    expect(rows[7].down).toContainEqual({ from: 1, to: 0, lane: 1 });
    expect(rows[10].width).toBe(1);
  });

  it("多个独立的根", () => {
    const rows = layoutGraph([c("b"), c("a")]);
    expect(rows.map((r) => r.col)).toEqual([0, 0]);
    expect(rows[1].up).toEqual([]);
  });
});
