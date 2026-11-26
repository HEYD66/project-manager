import { describe, expect, it } from "vitest";
import { COL_WIDTH, FIXED_TOTAL, hiddenColumns, HIDE_ORDER, NAME_MIN } from "./tableColumns";

/** 藏掉这些列之后，名称列还剩多宽 */
const nameWidth = (width: number, hidden: Set<string>) =>
  width - FIXED_TOTAL + [...hidden].reduce((n, k) => n + COL_WIDTH[k as keyof typeof COL_WIDTH], 0);

describe("项目表格：窄了先藏哪些列", () => {
  it("默认窗口大小（1360 宽，表格约 1061）所有列都在，名称列不小于最小宽度", () => {
    const hidden = hiddenColumns(1061, "opened");
    expect([...hidden]).toEqual([]);
    expect(nameWidth(1061, hidden)).toBeGreaterThanOrEqual(NAME_MIN);
  });

  it("越窄藏得越多，按固定的先后顺序；名称列始终不小于最小宽度", () => {
    let last = 0;
    for (let w = 1400; w >= 700; w -= 20) {
      const hidden = hiddenColumns(w, "opened");
      expect([...hidden]).toEqual(HIDE_ORDER.slice(0, hidden.size));
      expect(hidden.size).toBeGreaterThanOrEqual(last);
      last = hidden.size;
      expect(nameWidth(w, hidden)).toBeGreaterThanOrEqual(NAME_MIN);
    }
    // 最小窗口（960 宽，表格约 661）：确实藏了几列
    expect(hiddenColumns(661, "opened").size).toBeGreaterThan(0);
  });

  it("正在按它排序的列不藏，改藏后面的", () => {
    const w = FIXED_TOTAL + NAME_MIN - 1;
    expect([...hiddenColumns(w, "opened")]).toEqual(["stack"]);
    const narrow = FIXED_TOTAL - COL_WIDTH.stack - COL_WIDTH.tags + NAME_MIN - 1;
    expect([...hiddenColumns(narrow, "opened")]).toEqual(["stack", "tags", "modified"]);
    expect([...hiddenColumns(narrow, "modified")]).toEqual(["stack", "tags", "category"]);
  });

  it("还没量到宽度（0）时不藏；能藏的都藏了还不够也不再多藏", () => {
    expect(hiddenColumns(0, "opened").size).toBe(0);
    expect([...hiddenColumns(200, "opened")]).toEqual(HIDE_ORDER);
  });
});
