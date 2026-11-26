// 详情抽屉的自动保存：停顿后保存、只保存改过的字段、切换 / 关闭时立即保存到原来的项目。
import { act, cleanup, fireEvent, render } from "@testing-library/react";
import { App } from "antd";
import { useState } from "react";
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import type { Project } from "../api/types";
import type { ProjectActions } from "./actions";

const updateProject = vi.fn<(id: number, patch: Record<string, unknown>) => Promise<unknown>>(() => Promise.resolve({}));
const reloadProjects = vi.fn(() => Promise.resolve());
vi.mock("../api", async (orig) => {
  const real = await orig<typeof import("../api")>();
  return { ...real, api: { ...real.api, updateProject: (id: number, patch: Record<string, unknown>) => updateProject(id, patch) } };
});

let navState: { editId: number | null; edit: (id: number | null) => void };
let projects: Project[];
vi.mock("../nav", () => ({ useNav: () => navState }));
vi.mock("../store", () => ({
  useStore: () => ({ projects, git: {}, launchers: [], settings: { defaultLauncher: "explorer" }, reloadProjects }),
}));

const { ProjectDrawer } = await import("./ProjectDrawer");

beforeAll(() => {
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
  globalThis.ResizeObserver ??= class {
    observe() {}
    unobserve() {}
    disconnect() {}
  } as unknown as typeof ResizeObserver;
});
beforeEach(() => {
  vi.useFakeTimers({ shouldAdvanceTime: true });
  updateProject.mockClear();
  reloadProjects.mockClear();
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

function proj(id: number, over: Partial<Project> = {}): Project {
  return {
    id,
    name: `p${id}`,
    path: `D:\\p${id}`,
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

const actions = {
  categories: [],
  allTags: [],
  launcherName: (id: string) => id,
  defaultLauncherId: () => "explorer",
  remove: () => {},
  open: () => {},
  relocate: () => {},
} as unknown as ProjectActions;

/** 用真实的 React 状态驱动 editId，切换项目时抽屉会像真实界面一样重新渲染 */
function Harness({ start }: { start: number }) {
  const [editId, setEditId] = useState<number | null>(start);
  navState = { editId, edit: setEditId };
  return (
    <App>
      <ProjectDrawer actions={actions} />
    </App>
  );
}

const notesBox = () => document.querySelector<HTMLTextAreaElement>("textarea#notes")!;
const type = (el: HTMLTextAreaElement | HTMLInputElement, v: string) => fireEvent.change(el, { target: { value: v } });

describe("详情抽屉自动保存", () => {
  it("输入停顿后保存，只提交改过的字段", async () => {
    projects = [proj(1, { notes: "旧备注", favorite: true })];
    render(<Harness start={1} />);
    type(notesBox(), "新备注");
    expect(updateProject).not.toHaveBeenCalled();
    await act(async () => {
      await vi.advanceTimersByTimeAsync(700);
    });
    expect(updateProject).toHaveBeenCalledTimes(1);
    expect(updateProject).toHaveBeenCalledWith(1, { notes: "新备注" });
  });

  it("停顿前切换到别的项目：改动立即保存到原来的项目", async () => {
    projects = [proj(1), proj(2)];
    render(<Harness start={1} />);
    type(notesBox(), "给 1 的备注");
    await act(async () => navState.edit(2));
    await act(async () => {
      await vi.advanceTimersByTimeAsync(0);
    });
    expect(updateProject).toHaveBeenCalledTimes(1);
    expect(updateProject).toHaveBeenCalledWith(1, { notes: "给 1 的备注" });
    // 切换后表单显示的是项目 2，计时器到点也不会再保存一次
    expect(notesBox().value).toBe("");
    await act(async () => {
      await vi.advanceTimersByTimeAsync(1000);
    });
    expect(updateProject).toHaveBeenCalledTimes(1);
  });

  it("停顿前关闭抽屉：立即保存", async () => {
    projects = [proj(1)];
    render(<Harness start={1} />);
    type(notesBox(), "关闭前写的");
    await act(async () => navState.edit(null));
    await act(async () => {
      await vi.advanceTimersByTimeAsync(0);
    });
    expect(updateProject).toHaveBeenCalledWith(1, { notes: "关闭前写的" });
  });

  it("名称清空时不提交空名称", async () => {
    projects = [proj(1, { name: "原名" })];
    render(<Harness start={1} />);
    type(document.querySelector<HTMLInputElement>("input#name")!, "  ");
    await act(async () => {
      await vi.advanceTimersByTimeAsync(700);
    });
    expect(updateProject).toHaveBeenCalledWith(1, { name: "原名" });
  });
});
