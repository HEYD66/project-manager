import { describe, expect, it } from "vitest";
import type { GitInfo } from "../api/types";
import { gitSummary, humanSize, joinPath, notePreview, relativeTime } from "./format";

const base: GitInfo = {
  isRepo: true,
  branch: "main",
  detached: false,
  upstream: null,
  ahead: 0,
  behind: 0,
  changes: 0,
  untracked: 0,
  lastCommit: null,
  remote: null,
  host: null,
  owner: null,
  error: null,
};

describe("格式化", () => {
  it("Git 状态", () => {
    expect(gitSummary({ ...base, changes: 3, ahead: 1 })).toEqual({ branch: "main", marks: "●3 ↑1", clean: false });
    expect(gitSummary(base)).toEqual({ branch: "main", marks: "✓", clean: true });
    expect(gitSummary({ ...base, isRepo: false })).toBeNull();
    expect(gitSummary(undefined)).toBeNull();
  });

  it("相对时间", () => {
    const now = new Date("2026-11-04T12:00:00+08:00");
    expect(relativeTime("2026-11-04T11:59:30+08:00", now)).toBe("刚刚");
    expect(relativeTime("2026-11-04T10:00:00+08:00", now)).toBe("2 小时前");
    expect(relativeTime("2026-11-01T12:00:00+08:00", now)).toBe("3 天前");
    expect(relativeTime(null, now)).toBe("—");
  });

  it("备注预览", () => {
    expect(notePreview("  客户A 的后台\r\n\n  下周交付  ")).toBe("客户A 的后台 · 下周交付");
    expect(notePreview("a\t\t b")).toBe("a b");
    expect(notePreview("   \n ")).toBe("");
    expect(notePreview(undefined)).toBe("");
  });

  it("大小和路径", () => {
    expect(humanSize(512)).toBe("512 B");
    expect(humanSize(1536)).toBe("1.5 KB");
    expect(joinPath("D:\\a\\", "src/x.md")).toBe("D:\\a\\src\\x.md");
    expect(joinPath("D:\\a", "")).toBe("D:\\a");
  });
});
