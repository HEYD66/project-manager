// 项目列表（表格 / 卡片）里显示备注。
import { cleanup, render } from "@testing-library/react";
import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";
import type { Project } from "../api/types";
import type { ProjectActions } from "./actions";

vi.mock("../store", () => ({ useStore: () => ({ git: {}, launchers: [] }) }));

const { ProjectTable } = await import("./ProjectTable");
const { ProjectCards } = await import("./ProjectCards");

beforeAll(() => {
  // jsdom 没有 matchMedia，Ant Design 的响应式逻辑需要它
  window.matchMedia ??= ((q: string) => ({
    matches: false,
    media: q,
    onchange: null,
    addListener: () => {},
    removeListener: () => {},
    addEventListener: () => {},
    removeEventListener: () => {},
    dispatchEvent: () => false,
  })) as unknown as typeof window.matchMedia;
  // jsdom 也没有 ResizeObserver（Table、Typography 省略号要用）
  globalThis.ResizeObserver ??= class {
    observe() {}
    unobserve() {}
    disconnect() {}
  } as unknown as typeof ResizeObserver;
});
afterEach(cleanup);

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

const list = [
  proj({ id: 1, name: "有备注", notes: "  客户A 的后台\n下周交付\n" }),
  proj({ id: 2, name: "没备注", notes: "" }),
  proj({ id: 3, name: "只有空白", notes: " \n\t " }),
];

const actions = {
  menuItems: () => [],
  onMenuClick: () => {},
  toggleFavorite: () => {},
  browse: () => {},
  history: () => {},
  open: () => {},
  relocate: () => {},
  defaultLauncherId: () => "explorer",
  launcherName: () => "资源管理器",
} as unknown as ProjectActions;

describe("项目备注", () => {
  it("表格：备注合成一行显示，悬停看完整内容；没有备注不占行", () => {
    const { container } = render(
      <ProjectTable
        list={list}
        actions={actions}
        selected={[]}
        onSelect={() => {}}
        activeId={null}
        onActive={() => {}}
        sort={{ key: "opened", order: "descend" }}
        onSort={() => {}}
      />,
    );
    const notes = container.querySelectorAll(".note-line");
    expect(notes).toHaveLength(1);
    expect(notes[0].textContent).toBe("客户A 的后台 · 下周交付");
    expect(notes[0].getAttribute("title")).toBe("客户A 的后台\n下周交付");
    expect(notes[0].closest("tr")?.getAttribute("data-row-key")).toBe("1");
  });

  it("卡片：保留换行，最多两行；没有备注不显示", () => {
    const { container } = render(
      <ProjectCards list={list} actions={actions} selected={[]} onSelect={() => {}} activeId={null} onActive={() => {}} />,
    );
    const notes = container.querySelectorAll(".card-note");
    expect(notes).toHaveLength(1);
    expect(notes[0].textContent).toBe("客户A 的后台\n下周交付");
    expect(notes[0].closest("[data-card-id]")?.getAttribute("data-card-id")).toBe("1");
  });
});
