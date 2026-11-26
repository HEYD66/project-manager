import { describe, expect, it } from "vitest";
import { DEFAULT_SORT, formatSort, parseSort } from "./listState";

describe("列表排序设置", () => {
  it("读写往返", () => {
    expect(parseSort(formatSort({ key: "name", order: "ascend" }))).toEqual({ key: "name", order: "ascend" });
    expect(parseSort("modified:descend")).toEqual({ key: "modified", order: "descend" });
  });

  it("格式不对时用默认排序", () => {
    expect(parseSort("")).toEqual(DEFAULT_SORT);
    expect(parseSort(undefined)).toEqual(DEFAULT_SORT);
    expect(parseSort("size:ascend")).toEqual(DEFAULT_SORT);
    expect(parseSort("name:up")).toEqual(DEFAULT_SORT);
  });
});
