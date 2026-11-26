import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { App } from "antd";
import { afterEach, beforeAll, beforeEach, expect, it, vi } from "vitest";
import type { EnvProjectClean, EnvTestDir, Project } from "../../api/types";

const { getClean, clean } = vi.hoisted(() => ({ getClean: vi.fn(), clean: vi.fn() }));
vi.mock("../../api", async (original) => ({
  ...await original<typeof import("../../api")>(),
  api: { envProjectClean: getClean, envClean: clean, envReveal: vi.fn() },
}));
const { ProjectCleanButton } = await import("./ProjectClean");

const old: EnvTestDir = { id: "old", projectId: 1, name: "app-test-profile-v2", path: "D:\\app\\app-test-profile-v2", group: "app-test-profile", kind: "profile", modifiedAt: null, bytes: 510, status: "candidate", reason: "请确认数据不再需要" };
const data: EnvProjectClean = {
  artifacts: [],
  stale: [{ id: "cache", projectId: 1, kind: "tool", name: "浏览器缓存", path: old.path, files: ["Cache", "Code Cache"], bytes: 150, reason: "保留账号和业务数据" }],
  testDirs: [old, { ...old, id: "latest", name: "app-test-profile-v5", path: old.path + "-latest", status: "latest" }, { ...old, id: "busy", name: "active-test-profile", path: old.path + "-active", status: "inUse" }],
};

beforeAll(() => {
  window.matchMedia ??= ((media: string) => ({ matches: false, media, onchange: null, addListener() {}, removeListener() {}, addEventListener() {}, removeEventListener() {}, dispatchEvent: () => false })) as typeof window.matchMedia;
  globalThis.ResizeObserver ??= class { observe() {} unobserve() {} disconnect() {} } as typeof ResizeObserver;
});
beforeEach(() => {
  getClean.mockResolvedValue(structuredClone(data));
  clean.mockReset().mockResolvedValue([{ id: "old", ok: true, freed: 510, error: null }]);
});
afterEach(cleanup);

async function open() {
  render(<App><ProjectCleanButton project={{ id: 1, name: "项目" } as Project} onDone={() => {}} /></App>);
  fireEvent.click(screen.getByRole("button", { name: /清理/ }));
  await screen.findByText(old.name);
}

function checkbox(name: string): HTMLInputElement {
  const row = screen.getByText(name).closest("tr")!;
  return within(row).getByRole("checkbox") as HTMLInputElement;
}

it("defaults to cache only, protects active/latest copies, and avoids counting overlapping selections", async () => {
  await open();
  expect(checkbox("浏览器缓存").checked).toBe(true);
  expect(checkbox(old.name).checked).toBe(false);
  expect(checkbox("app-test-profile-v5").disabled).toBe(true);
  expect(checkbox("active-test-profile").disabled).toBe(true);
  fireEvent.click(checkbox(old.name));
  expect(checkbox("浏览器缓存").checked).toBe(false);
  expect(checkbox("浏览器缓存").disabled).toBe(true);
  expect(screen.getByRole("button", { name: "永久删除（510 B）" })).toBeTruthy();
  fireEvent.click(checkbox(old.name));
  expect(checkbox("浏览器缓存").checked).toBe(true);
  expect(checkbox("浏览器缓存").disabled).toBe(false);
});

it("requires a second confirmation that names the whole test directory and warns about account data", async () => {
  await open();
  fireEvent.click(checkbox(old.name));
  fireEvent.click(screen.getByRole("button", { name: "永久删除（510 B）" }));
  expect(clean).not.toHaveBeenCalled();
  expect(await screen.findByText(/账号登录、设置、邮箱或其他测试数据/)).toBeTruthy();
  const dialog = screen.getByText("永久删除这 1 项？").closest(".ant-modal")!;
  expect(within(dialog as HTMLElement).getByText(old.path)).toBeTruthy();
  fireEvent.click(within(dialog as HTMLElement).getByRole("button", { name: "确认永久删除" }));
  await waitFor(() => expect(clean).toHaveBeenCalledExactlyOnceWith(["old"]));
});
