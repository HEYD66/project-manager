// 演示模式下替代 @tauri-apps/api/core：invoke 不连后端，从 data.ts 的内存数据里返回结果。
// 写操作（扫描、迁移、上传等）只返回一个看起来合理的假结果，不会真的执行。
import type { BatchPatch, EnvSize, MigEvent, PlanItem, PlanRequest, Project, ProjectPatch, PublishPreview, ScanProgress, ServerSaveReq, ServerSnippetSaveReq, ServerTunnelSaveReq, Settings, SftpTransferProgress } from "../api/types";
import * as D from "./data";
import * as E from "./envData";
import * as S from "./serverData";
import { emit } from "./tauri-event";

export class Channel<T = unknown> {
  onmessage: (msg: T) => void = () => {};
}

type Args = Record<string, unknown>;
const wait = (ms: number) => new Promise((r) => setTimeout(r, ms));
const clone = <T>(v: T): T => structuredClone(v);
const project = (id: unknown) => {
  const p = D.projects.find((x) => x.id === id);
  if (!p) throw `项目不存在：${String(id)}`;
  return p;
};

function applyPatch(p: Project, patch: ProjectPatch) {
  const { defaultLauncher, ...rest } = patch;
  Object.assign(p, rest);
  if (defaultLauncher !== undefined) p.defaultLauncher = defaultLauncher || null;
}

function plan(items: PlanRequest[]): PlanItem[] {
  return items.map((it) => {
    const p = project(it.projectId);
    const dst = it.dst ?? `${D.settings.migrationRoot || "D:\\Projects"}\\${p.category ? p.category.replace(/\//g, "\\") + "\\" : ""}${p.name}`;
    const risks: PlanItem["risks"] = [];
    if (!p.exists) risks.push({ level: "error", code: "src_missing", message: "原路径不存在，无法迁移" });
    if (p.id === 6) risks.push({ level: "warn", code: "nested", message: "项目位于另一个项目的文件夹里" });
    if (p.id === 1) risks.push({ level: "warn", code: "dirty", message: "Git 有 4 个未提交的改动" });
    return { projectId: p.id, name: p.name, src: p.path, dst, files: 600 + p.id * 137, bytes: (20 + p.id * 13) * 1_000_000, risks, ok: !risks.some((r) => r.level === "error") };
  });
}

let releaseTimer: ReturnType<typeof setInterval> | null = null;
/** 让“正在上传”的任务慢慢走，顶部的任务进度条有变化 */
export function startTaskTicker() {
  if (releaseTimer) return;
  releaseTimer = setInterval(() => {
    const t = D.tasks.find((x) => x.status === "running");
    if (!t) return;
    if (t.allDone < t.allTotal * 0.96) {
      t.allDone = Math.min(t.allTotal, t.allDone + t.speed * 1.5);
      t.bytesDone = Math.min(t.bytesTotal, t.bytesDone + t.speed * 1.5);
      emit("task-update", clone(t));
    }
  }, 1500);
}

async function handle(cmd: string, a: Args): Promise<unknown> {
  switch (cmd) {
    // ---------------- 基础
    case "app_info":
      return { version: "0.3.0（演示）", dbPath: "C:\\Users\\demo\\AppData\\Roaming\\com.local.projectmanager\\projects.db", dataDir: "C:\\Users\\demo\\AppData\\Roaming\\com.local.projectmanager", schemaVersion: 2, gitVersion: "2.47.1.windows.1", shortcutError: null };
    case "system_appearance":
      return { mica: true, accent: "#0078d4", build: 26100, systemDark: window.matchMedia("(prefers-color-scheme: dark)").matches };
    case "set_window_theme":
    case "editor_set_unsaved":
    case "quit_app":
    case "show_main":
    case "hide_quick":
      return null;

    // ---------------- 项目
    case "list_projects":
      return clone(D.projects);
    case "list_projects_quick":
      return clone(D.projects).map((p) => ({ ...p, modifiedAt: null }));
    case "add_project":
      return clone(D.newProject(String(a.path)));
    case "add_projects":
      return { added: (a.paths as string[]).map((p) => D.newProject(p).id), failed: [] };
    case "create_project": {
      const req = a.request as { name: string; parent: string; category: string; tags: string[]; notes: string };
      return clone(D.newProject(`${req.parent}\\${req.name}`, { name: req.name, category: req.category, tags: req.tags, notes: req.notes }));
    }
    case "update_project": {
      const p = project(a.id);
      applyPatch(p, a.patch as ProjectPatch);
      return clone(p);
    }
    case "batch_update": {
      const patch = a.patch as BatchPatch;
      for (const id of a.ids as number[]) {
        const p = project(id);
        if (patch.category !== undefined) p.category = patch.category;
        if (patch.status) p.status = patch.status;
        if (patch.favorite !== undefined) p.favorite = patch.favorite;
        if (patch.addTags) p.tags = [...new Set([...p.tags, ...patch.addTags])];
        if (patch.removeTags) p.tags = p.tags.filter((t) => !patch.removeTags!.includes(t));
      }
      return null;
    }
    case "remove_projects": {
      const ids = a.ids as number[];
      D.projects.splice(0, D.projects.length, ...D.projects.filter((p) => !ids.includes(p.id)));
      return null;
    }
    case "relocate_project": {
      const p = project(a.id);
      p.path = String(a.path);
      p.exists = true;
      p.modifiedAt = new Date().toISOString();
      return clone(p);
    }
    case "project_details": {
      const p = project(a.id);
      return { markers: [".git", "package.json"], files: 400 + p.id * 211, bytes: (18 + p.id * 9) * 1_000_000 };
    }
    case "open_with":
      project(a.projectId).lastOpenedAt = new Date().toISOString();
      return null;
    case "open_entry":
    case "reveal_entry":
    case "open_url":
    case "github_open_web":
      return null;

    // ---------------- 设置、打开方式
    case "get_settings":
      return clone(D.settings);
    case "save_settings":
      D.setSettings(clone(a.settings as Settings));
      return clone(D.settings);
    case "list_launchers":
      return clone(D.launchers);
    case "save_launcher": {
      const l = a.launcher as (typeof D.launchers)[number];
      const i = D.launchers.findIndex((x) => x.id === l.id);
      const saved = { ...l, id: l.id || `custom-${Date.now()}` };
      if (i >= 0) D.launchers[i] = saved;
      else D.launchers.push(saved);
      return clone(saved);
    }
    case "delete_launcher": {
      const i = D.launchers.findIndex((x) => x.id === a.id);
      if (i >= 0) D.launchers.splice(i, 1);
      return null;
    }
    case "check_launcher": {
      const prog = String(a.program).toLowerCase();
      const known: Record<string, string> = {
        "explorer.exe": "C:\\Windows\\explorer.exe",
        "wt.exe": "C:\\Users\\demo\\AppData\\Local\\Microsoft\\WindowsApps\\wt.exe",
        code: "C:\\Users\\demo\\AppData\\Local\\Programs\\Microsoft VS Code\\Code.exe",
        cursor: "C:\\Users\\demo\\AppData\\Local\\Programs\\cursor\\Cursor.exe",
      };
      await wait(150);
      if (known[prog]) return known[prog];
      throw `找不到程序：${a.program}`;
    }
    case "new_project_root":
      return { path: D.settings.newProjectRoot || "D:\\Projects", defaultPath: "D:\\Projects", migrationPath: D.settings.migrationRoot || "D:\\Projects" };
    case "export_json":
      return D.projects.length;
    case "import_preview":
      return {
        exportedAt: new Date(Date.now() - 3 * 86_400_000).toISOString(),
        newProjects: [
          { name: "crm-api", path: "D:\\work\\crm-api", category: "工作/客户B", status: "active", tags: ["后端"] },
          { name: "ad-landing", path: "D:\\work\\ad-landing", category: "工作/客户A", status: "active", tags: [] },
        ],
        conflicts: [{ path: "D:\\learn\\leetcode", name: "leetcode", changes: [{ field: "状态", old: "暂停", new: "进行中" }] }],
        unchanged: 13,
        customLaunchers: 1,
        hasSettings: true,
      };
    case "import_apply":
      return { added: 2, updated: 1, skipped: 13 };
    case "file_sizes":
      return (a.paths as string[]).map((_, i) => 1_200_000 + i * 830_000);

    // ---------------- 扫描
    case "get_scan_roots":
      return ["D:\\work", "D:\\Projects", "D:\\learn"];
    case "set_scan_roots":
      return a.roots;
    case "list_drives":
      return [
        { root: "C:\\", fixed: true, free: 86_000_000_000 },
        { root: "D:\\", fixed: true, free: 642_000_000_000 },
        { root: "E:\\", fixed: false, free: 31_500_000_000 },
      ];
    case "scan": {
      const ch = a.onProgress as Channel<ScanProgress>;
      const roots = (a.roots as string[]) ?? [];
      for (let i = 1; i <= 8; i++) {
        await wait(180);
        ch.onmessage({ dirsScanned: i * 1_437, found: Math.min(D.scanCandidates.length, Math.ceil(i * 0.8)), errors: i > 6 ? 1 : 0, current: `${roots[0] ?? "D:\\"}\\src\\components\\${i}` });
      }
      const registered = new Set(D.projects.map((p) => p.path));
      return { candidates: D.scanCandidates.map((c) => ({ ...c, registered: registered.has(c.path) })), dirsScanned: 11_496, errors: 1, cancelled: false };
    }
    case "cancel_scan":
      return null;

    // ---------------- Git
    case "refresh_git": {
      await wait(250);
      const ids = (a.ids as number[] | null) ?? D.projects.map((p) => p.id);
      return D.projects.filter((p) => p.exists && ids.includes(p.id)).map((p) => ({ id: p.id, info: D.gitInfo(p.id) }));
    }
    case "git_log": {
      if (!D.gitInfo(Number(a.projectId)).isRepo) throw "fatal: not a git repository (or any of the parent directories): .git";
      const skip = Number(a.skip) || 0;
      const limit = Number(a.limit) || 300;
      await wait(120);
      return { commits: clone(D.commits.slice(skip, skip + limit)), hasMore: false, head: D.HEAD };
    }
    case "git_commit_detail":
      await wait(80);
      return D.commitDetail(String(a.hash));
    case "git_working_changes":
      return D.workingChanges(Number(a.projectId));

    // ---------------- 文件和编辑器
    case "list_dir":
      await wait(60);
      return D.listDir(String(a.rel ?? ""), !!a.showHidden);
    case "editor_read": {
      const rel = String(a.rel);
      const f = D.readFile(rel);
      return { relPath: rel, content: f.content, encoding: "utf-8", eol: rel.endsWith(".ps1") ? "crlf" : "lf", size: new Blob([f.content]).size, modified: D.ago(3_600_000), readonly: f.readonly };
    }
    case "editor_save": {
      const req = a.request as { content: string; encoding: string };
      return { modified: new Date().toISOString(), size: new Blob([req.content]).size, encoding: req.encoding };
    }
    case "editor_create": {
      const dir = String(a.dir ?? "");
      return dir ? `${dir}/${a.name}` : String(a.name);
    }
    case "editor_image":
      return D.imageData();

    // ---------------- 迁移
    case "plan_migration":
      await wait(300);
      return plan(a.items as PlanRequest[]);
    case "preview_template":
      return `${a.root || "D:\\Projects"}\\${String(a.template || "{name}").replace("{category}", "工作\\客户A").replace("{name}", "商城后台")}`;
    case "list_migrations":
      return clone(D.migrations);
    case "pending_migrations":
      return [];
    case "execute_migration": {
      const ch = a.onEvent as Channel<MigEvent>;
      const items = plan(a.items as PlanRequest[]).filter((i) => i.ok);
      const batchId = `b-demo-${Date.now()}`;
      let mid = Math.max(0, ...D.migrations.map((m) => m.id));
      for (const it of items) {
        const id = ++mid;
        ch.onmessage({ type: "status", migrationId: id, projectId: it.projectId, status: "copying", error: null });
        for (let k = 1; k <= 5; k++) {
          await wait(220);
          ch.onmessage({ type: "progress", migrationId: id, filesDone: Math.round((it.files * k) / 5), bytesDone: (it.bytes * k) / 5, bytesTotal: it.bytes, current: `src\\file-${k}.ts` });
        }
        ch.onmessage({ type: "status", migrationId: id, projectId: it.projectId, status: "verifying", error: null });
        await wait(300);
        ch.onmessage({ type: "status", migrationId: id, projectId: it.projectId, status: "done", error: null });
        const p = project(it.projectId);
        D.migrations.unshift({ id, batchId, kind: "migrate", projectId: p.id, projectName: p.name, src: p.path, dst: it.dst, status: "done", files: it.files, bytes: it.bytes, error: null, undoOf: null, createdAt: new Date().toISOString(), startedAt: new Date().toISOString(), finishedAt: new Date().toISOString() });
        p.path = it.dst;
      }
      ch.onmessage({ type: "finished", batchId, done: items.length, failed: 0 });
      return batchId;
    }
    case "undo_batch":
    case "resume_migration": {
      const ch = a.onEvent as Channel<MigEvent>;
      await wait(400);
      ch.onmessage({ type: "finished", batchId: String(a.batchId ?? "b-demo"), done: 1, failed: 0 });
      return cmd === "undo_batch" ? `b-undo-${Date.now()}` : null;
    }

    // ---------------- GitHub
    case "github_account":
      return clone(D.github);
    case "github_login":
      setTimeout(() => emit("github-login", { stage: "code", code: "8F2C-41DA", url: "https://github.com/login/device" }), 300);
      setTimeout(() => {
        D.setGithub({ ...D.github, loggedIn: true });
        emit("github-login", { stage: "done", ok: true, message: "" });
      }, 2500);
      return null;
    case "github_login_cancel":
      return null;
    case "github_logout":
      D.setGithub({ ...D.github, loggedIn: false });
      return null;
    case "git_set_identity":
      D.setGithub({ ...D.github, gitName: String(a.name), gitEmail: String(a.email) });
      return null;
    case "github_repos":
      await wait(300);
      return clone(D.repos);
    case "github_clone": {
      const full = String(a.fullName);
      return clone(D.newProject(`${a.parent}\\${a.folder}`, { name: String(a.folder), gitRemote: `https://github.com/${full}.git` }));
    }
    case "github_pending": {
      const p = project(a.projectId);
      const info = D.gitInfo(p.id);
      const files = info.isRepo ? D.workingChanges(p.id) : [
        { status: "?", path: "README.md", oldPath: null, additions: null, deletions: null },
        { status: "?", path: "package.json", oldPath: null, additions: null, deletions: null },
        { status: "?", path: "src/main.ts", oldPath: null, additions: null, deletions: null },
      ];
      const pv: PublishPreview = {
        pending: { isRepo: info.isRepo, hasCommits: info.isRepo, hasGitignore: true, remote: info.remote, branch: info.branch, files: files as PublishPreview["pending"]["files"], total: files.length, totalBytes: files.length * 5_300, large: [] },
        suggestedName: p.path.split("\\").pop() ?? p.name,
        gitignore: "node_modules/\ndist/\n*.log\n",
      };
      await wait(200);
      return pv;
    }
    case "github_publish":
      await wait(1200);
      return `https://github.com/demo-user/${(a.options as { repoName: string }).repoName}`;
    case "github_sync":
      await wait(900);
      return a.action === "pull" ? "已拉取 2 个提交（演示）" : a.action === "fetch" ? "已获取远程更新（演示）" : "已提交并推送到 origin（演示）";

    // ---------------- Release 和后台任务
    case "release_info": {
      const p = project(a.projectId);
      return {
        repo: p.releaseRepo ?? (p.gitRemote ? `demo-user/${p.gitRemote.split("/").pop()!.replace(/\.git$/, "")}` : null),
        fromRemote: !p.releaseRepo,
        releases: [
          { tagName: "v0.3.1-beta", name: "0.3.1 测试版", publishedAt: null, isDraft: true, isPrerelease: true, isLatest: false },
          { tagName: "v0.3.0", name: "0.3.0", publishedAt: D.ago(4 * 86_400_000), isDraft: false, isPrerelease: false, isLatest: true },
          { tagName: "v0.2.0", name: "0.2.0", publishedAt: D.ago(10 * 86_400_000), isDraft: false, isPrerelease: false, isLatest: false },
        ],
        releasesError: null,
        artifacts: [
          { path: `${p.path}\\src-tauri\\target\\release\\bundle\\nsis\\project-manager_0.3.1_x64-setup.exe`, rel: "src-tauri/target/release/bundle/nsis/project-manager_0.3.1_x64-setup.exe", size: 6_400_000, modified: D.ago(30 * 60_000) },
          { path: `${p.path}\\src-tauri\\target\\release\\bundle\\msi\\project-manager_0.3.1_x64_zh-CN.msi`, rel: "src-tauri/target/release/bundle/msi/project-manager_0.3.1_x64_zh-CN.msi", size: 4_800_000, modified: D.ago(30 * 60_000) },
        ],
        suggestedTag: "v0.3.1",
        hasBrowserData: false,
        projectPath: p.path,
        projectName: p.name,
      };
    }
    case "release_set_repo":
      project(a.projectId).releaseRepo = (a.repo as string | null) ?? null;
      return null;
    case "release_create_repo":
      return `demo-user/${a.name}`;
    case "release_start": {
      const id = Math.max(0, ...D.tasks.map((t) => t.id)) + 1;
      const req = a.request as { repo: string; tag: string };
      const t = { ...D.tasks[0], id, title: `上传 ${req.tag} 到 ${req.repo}`, status: "running" as const, allDone: 0, bytesDone: 0, startedAt: new Date().toISOString(), finishedAt: null, url: null };
      D.tasks.unshift(t);
      emit("task-update", clone(t));
      startTaskTicker();
      return id;
    }
    case "list_tasks":
      startTaskTicker();
      return clone(D.tasks);
    case "cancel_task": {
      const t = D.tasks.find((x) => x.id === a.id);
      if (t && t.status === "running") {
        t.status = "cancelled";
        t.finishedAt = new Date().toISOString();
        emit("task-update", clone(t));
      }
      return true;
    }
    case "dismiss_task": {
      const i = D.tasks.findIndex((x) => x.id === a.id && x.status !== "running");
      if (i >= 0) D.tasks.splice(i, 1);
      return null;
    }

    // ---------------- 运行环境
    case "env_scan":
      return E.scan();
    case "env_sizes":
      return E.computeSizes((s) => (a.onSize as Channel<EnvSize>).onmessage(s));
    case "env_fix_preview":
      await wait(150);
      return E.fixPreview(String(a.fixId));
    case "env_fix_apply":
      return E.fixApply(String(a.fixId));
    case "env_backups":
      return E.listBackups();
    case "env_restore":
      return E.restore(Number(a.id));
    case "env_uninstall":
      return E.uninstall(String(a.installId));
    case "env_clean":
      return E.clean(a.ids as string[]);
    case "env_reveal":
      return null;
    case "env_project":
      await wait(120);
      return E.projectUses(Number(a.projectId));
    case "env_project_clean":
      return E.projectClean(Number(a.projectId));

    // ---------------- 服务器连接与管理
    case "server_vault_status":
      return S.vaultStatus();
    case "server_vault_init":
      return S.vaultInit(String(a.masterPassword ?? ""), Number(a.idleLockMinutes ?? 30));
    case "server_vault_unlock":
      return S.vaultUnlock(String(a.masterPassword ?? ""));
    case "server_vault_lock":
      return S.vaultLock();
    case "server_vault_set_idle":
      return S.vaultSetIdle(Number(a.idleLockMinutes ?? 30));
    case "server_vault_change_password":
      return S.vaultChangePassword(String(a.oldPassword ?? ""), String(a.newPassword ?? ""));
    case "server_vault_reset":
      return S.vaultReset();
    case "server_list":
      return S.listServers();
    case "server_save":
      return S.saveServer(a.req as ServerSaveReq);
    case "server_delete":
      return S.deleteServer(Number(a.id));
    case "server_test":
      return S.testServer(Number(a.id));
    case "server_export_json":
      await wait(150);
      return (await S.listServers()).length;
    case "server_pick_key_dir":
      return "C:\\Users\\demo\\.ssh";
    case "server_read_key_file":
      return `-----BEGIN OPENSSH PRIVATE KEY-----\n# 演示载入自 ${String(a.path ?? "")}\n-----END OPENSSH PRIVATE KEY-----`;
    case "server_open_external_wt":
      await wait(120);
      return null;
    case "server_connect":
      return S.connectServer(Number(a.id), Number(a.cols ?? 120), Number(a.rows ?? 32), (a.acceptFingerprint as string | null) ?? null);
    case "server_disconnect":
      return S.disconnectServer(String(a.sessionId));
    case "server_term_write":
      return S.termWrite(String(a.sessionId), String(a.data ?? ""));
    case "server_term_resize":
      return null;
    case "server_sftp_list":
      return S.sftpList(String(a.sessionId), String(a.path ?? "/"), Boolean(a.showHidden));
    case "server_sftp_mkdir":
      return S.sftpMkdir(String(a.sessionId), String(a.dirPath));
    case "server_sftp_create_file":
      return S.sftpCreateFile(String(a.sessionId), String(a.filePath));
    case "server_sftp_rename":
      return S.sftpRename(String(a.sessionId), String(a.oldPath), String(a.newPath));
    case "server_sftp_delete":
      return S.sftpDelete(String(a.sessionId), String(a.path));
    case "server_sftp_chmod":
      return S.sftpChmod(String(a.sessionId), String(a.path), Number(a.mode));
    case "server_sftp_upload":
      return S.sftpUpload(
        String(a.sessionId),
        a.localPaths as string[],
        String(a.remoteDir),
        (p) => (a.onProgress as Channel<SftpTransferProgress>).onmessage(p),
      );
    case "server_sftp_download":
      return S.sftpDownload(
        String(a.sessionId),
        String(a.remotePath),
        String(a.localDir),
        (p) => (a.onProgress as Channel<SftpTransferProgress>).onmessage(p),
      );
    case "server_sftp_cancel_transfer":
      return null;
    case "server_sftp_read_text":
      return S.sftpReadText(String(a.sessionId), String(a.path));
    case "server_sftp_write_text":
      return S.sftpWriteText(String(a.sessionId), String(a.path), String(a.content ?? ""));
    case "server_monitor_poll":
      return S.monitorPoll(String(a.sessionId));
    case "server_snippet_list":
      return S.listSnippets();
    case "server_snippet_save":
      return S.saveSnippet(a.req as ServerSnippetSaveReq);
    case "server_snippet_delete":
      return S.deleteSnippet(Number(a.id));
    case "server_tunnel_list":
      return S.listTunnels(Number(a.serverId));
    case "server_tunnel_save":
      return S.saveTunnel(a.req as ServerTunnelSaveReq);
    case "server_tunnel_delete":
      return S.deleteTunnel(Number(a.id));
    case "server_tunnel_start":
      return S.startTunnel(String(a.sessionId), Number(a.tunnelId));
    case "server_tunnel_stop":
      return S.stopTunnel(Number(a.tunnelId));
  }
  throw `演示模式没有模拟这个命令：${cmd}`;
}

export async function invoke<T>(cmd: string, args: Args = {}): Promise<T> {
  await wait(30);
  return (await handle(cmd, args)) as T;
}
