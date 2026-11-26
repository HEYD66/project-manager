// 冒烟测试：模拟后端，把整个主窗口渲染一遍。界面因为运行时错误整体白屏时，这里会失败并给出错误信息。
import { cleanup, render, waitFor } from "@testing-library/react";
import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";

const projects = [
  {
    id: 1,
    name: "商城后台",
    path: "D:\\work\\shop",
    category: "工作/客户A",
    status: "active",
    stacks: ["Node"],
    notes: "备注第一行\n第二行",
    favorite: true,
    gitRemote: null,
    defaultLauncher: null,
    releaseRepo: null,
    tags: ["后台"],
    addedAt: "2026-01-01T00:00:00+08:00",
    lastOpenedAt: "2026-11-01T00:00:00+08:00",
    exists: true,
    modifiedAt: "2026-11-02T00:00:00+08:00",
  },
  {
    id: 2,
    name: "skill",
    path: "D:\\skill",
    category: "",
    status: "paused",
    stacks: [],
    notes: "",
    favorite: false,
    gitRemote: null,
    defaultLauncher: null,
    releaseRepo: null,
    tags: [],
    addedAt: "2026-01-01T00:00:00+08:00",
    lastOpenedAt: null,
    exists: false,
    modifiedAt: null,
  },
];

const settings = {
  markers: [],
  excludes: [],
  migrationRoot: "",
  pathTemplate: "",
  hashVerify: false,
  theme: "light",
  viewMode: "table",
  listSort: "name:ascend",
  projectOrder: [],
  categoryOrder: [],
  tagOrder: [],
  stackOrder: [],
  defaultLauncher: "explorer",
  closeToTray: true,
  globalShortcut: "",
  showHidden: false,
  newProjectRoot: "",
  accent: "system",
  glass: true,
};

const responses: Record<string, unknown> = {
  app_info: { version: "0.1.0", dbPath: "", dataDir: "", schemaVersion: 2, gitVersion: "2.55", shortcutError: null },
  get_settings: settings,
  save_settings: settings,
  list_launchers: [{ id: "explorer", name: "资源管理器", program: "explorer", args: "", terminal: false, builtin: true, sort: 0 }],
  list_projects: projects,
  refresh_git: [],
  github_account: { loggedIn: false, login: null, ghVersion: null, error: null },
  list_tasks: [],
  pending_migrations: [],
  system_appearance: { mica: true, accent: "#0078d4", build: 26100, systemDark: false },
};

vi.mock("@tauri-apps/api/core", () => ({
  invoke: (cmd: string) => Promise.resolve(responses[cmd] ?? null),
  Channel: class {
    onmessage = () => {};
  },
}));
vi.mock("@tauri-apps/api/event", () => ({ listen: () => Promise.resolve(() => {}), emit: () => Promise.resolve() }));
vi.mock("@tauri-apps/api/window", () => ({
  getCurrentWindow: () => ({
    label: "main",
    onFocusChanged: () => Promise.resolve(() => {}),
    onResized: () => Promise.resolve(() => {}),
    isMaximized: () => Promise.resolve(false),
    show: () => Promise.resolve(),
    hide: () => Promise.resolve(),
    setFocus: () => Promise.resolve(),
  }),
}));
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: () => Promise.resolve(null), save: () => Promise.resolve(null) }));
// Monaco 在 jsdom 里加载不了，这个测试也用不到编辑器
vi.mock("./lib/monaco", () => ({ monaco: { editor: {} }, fileUri: () => "", guessLanguage: () => "plaintext" }));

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
afterEach(cleanup);

describe("主窗口冒烟测试", () => {
  it("整个界面能渲染出来，没有运行时错误", async () => {
    const errors: string[] = [];
    const spy = vi.spyOn(console, "error").mockImplementation((...a: unknown[]) => {
      errors.push(a.map((x) => (x instanceof Error ? `${x.message}\n${x.stack}` : String(x))).join(" "));
    });
    const { StoreProvider } = await import("./store");
    const { Themed } = await import("./theme");
    const { default: MainWithEditor } = await import("./MainWithEditor");
    const { container } = render(
      <StoreProvider>
        <Themed>
          <MainWithEditor />
        </Themed>
      </StoreProvider>,
    );
    try {
      await waitFor(() => expect(container.querySelector(".app-brand")).not.toBeNull(), { timeout: 20000 });
      await waitFor(() => expect(container.textContent).toContain("商城后台"), { timeout: 20000 });
      // 分类树：父分类、子分类、未分类都是同一种行，子分类缩进一级
      const rows = [...container.querySelectorAll<HTMLElement>(".side-item")];
      const row = (name: string) => rows.find((r) => r.querySelector(".side-label")?.textContent === name);
      expect(row("工作")).toBeDefined();
      expect(row("客户A")?.style.paddingLeft).toBe("30px");
      expect(row("未分类")?.style.paddingLeft).toBe("");
      expect(row("工作")?.querySelector(".side-caret")).not.toBeNull();
      expect(row("客户A")?.querySelector(".side-caret")).toBeNull();
      expect(container.querySelector(".list-title")?.textContent).toBe("全部项目");
    } finally {
      spy.mockRestore();
      // 把 React 报的错误打出来，方便定位白屏原因
      const real = errors.filter((e) => !/act\(|not wrapped in act|findDOMNode|Warning: \[antd/.test(e));
      if (real.length) console.log("渲染时的错误：\n" + real.join("\n---\n").slice(0, 4000));
    }
  }, 60000);
});
