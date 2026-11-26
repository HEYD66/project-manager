// 前端统一通过这里调用 Rust 命令。
import { Channel, invoke } from "@tauri-apps/api/core";
import type {
  AppInfo,
  BatchPatch,
  CommitDetail,
  Drive,
  FileChange,
  GitHubAccount,
  GitHubRepo,
  GitLog,
  PublishOptions,
  PublishPreview,
  BgTask,
  PublishReleaseReq,
  ReleaseInfoResp,
  SyncAction,
  GitInfo,
  ImportOptions,
  EnvBackup,
  EnvCleanResult,
  EnvFixPreview,
  EnvProjectClean,
  EnvProjectUse,
  EnvScan,
  EnvSize,
  ImportPreview,
  ImportResult,
  Launcher,
  Listing,
  MigEvent,
  MigrationRow,
  PlanItem,
  PlanRequest,
  Project,
  ProjectDetails,
  ProjectPatch,
  RemoteTextFile,
  ScanProgress,
  ScanResult,
  ServerConnectResult,
  ServerItem,
  ServerMetrics,
  ServerSaveReq,
  ServerSnippet,
  ServerSnippetSaveReq,
  ServerTestResult,
  ServerTunnel,
  ServerTunnelSaveReq,
  ServerVaultStatus,
  Settings,
  SftpListing,
  SftpTransferProgress,
} from "./types";

export * from "./types";

/** 把后端返回的错误统一转成字符串 */
export function errText(e: unknown): string {
  if (typeof e === "string") return e;
  if (e instanceof Error) return e.message;
  return JSON.stringify(e);
}

function channel<T>(cb: (msg: T) => void): Channel<T> {
  const ch = new Channel<T>();
  ch.onmessage = cb;
  return ch;
}

export const api = {
  appInfo: () => invoke<AppInfo>("app_info"),

  listProjects: () => invoke<Project[]>("list_projects"),
  /** 快速搜索小窗用：不读修改时间，modifiedAt 恒为 null */
  listProjectsQuick: () => invoke<Project[]>("list_projects_quick"),
  addProject: (path: string) => invoke<Project>("add_project", { path }),
  addProjects: (paths: string[]) => invoke<{ added: number[]; failed: string[] }>("add_projects", { paths }),
  updateProject: (id: number, patch: ProjectPatch) => invoke<Project>("update_project", { id, patch }),
  batchUpdate: (ids: number[], patch: BatchPatch) => invoke<void>("batch_update", { ids, patch }),
  removeProjects: (ids: number[]) => invoke<void>("remove_projects", { ids }),
  relocateProject: (id: number, path: string) => invoke<Project>("relocate_project", { id, path }),
  projectDetails: (id: number) => invoke<ProjectDetails>("project_details", { id }),

  getSettings: () => invoke<Settings>("get_settings"),
  saveSettings: (settings: Settings) => invoke<Settings>("save_settings", { settings }),
  getScanRoots: () => invoke<string[]>("get_scan_roots"),
  setScanRoots: (roots: string[]) => invoke<string[]>("set_scan_roots", { roots }),

  listDrives: () => invoke<Drive[]>("list_drives"),
  scan: (roots: string[], onProgress: (p: ScanProgress) => void) =>
    invoke<ScanResult>("scan", { roots, onProgress: channel(onProgress) }),
  cancelScan: () => invoke<void>("cancel_scan"),

  refreshGit: (ids?: number[]) => invoke<{ id: number; info: GitInfo }[]>("refresh_git", { ids: ids ?? null }),

  listLaunchers: () => invoke<Launcher[]>("list_launchers"),
  saveLauncher: (launcher: Launcher) => invoke<Launcher>("save_launcher", { launcher }),
  deleteLauncher: (id: string) => invoke<void>("delete_launcher", { id }),
  checkLauncher: (program: string) => invoke<string>("check_launcher", { program }),
  openWith: (projectId: number, launcherId?: string | null) =>
    invoke<void>("open_with", { projectId, launcherId: launcherId ?? null }),

  listDir: (projectId: number, rel: string, showHidden: boolean) =>
    invoke<Listing>("list_dir", { projectId, rel, showHidden }),
  openEntry: (projectId: number, rel: string) => invoke<void>("open_entry", { projectId, rel }),
  revealEntry: (projectId: number, rel: string) => invoke<void>("reveal_entry", { projectId, rel }),

  exportJson: (path: string) => invoke<number>("export_json", { path }),
  importPreview: (path: string) => invoke<ImportPreview>("import_preview", { path }),
  importApply: (path: string, options: ImportOptions) => invoke<ImportResult>("import_apply", { path, options }),

  planMigration: (items: PlanRequest[]) => invoke<PlanItem[]>("plan_migration", { items }),
  previewTemplate: (root: string, template: string) => invoke<string>("preview_template", { root, template }),
  executeMigration: (items: PlanRequest[], onEvent: (e: MigEvent) => void) =>
    invoke<string>("execute_migration", { items, onEvent: channel(onEvent) }),
  listMigrations: () => invoke<MigrationRow[]>("list_migrations"),
  pendingMigrations: () => invoke<MigrationRow[]>("pending_migrations"),
  undoBatch: (batchId: string, onEvent: (e: MigEvent) => void) =>
    invoke<string>("undo_batch", { batchId, onEvent: channel(onEvent) }),
  resumeMigration: (id: number, action: "continue" | "rollback", onEvent: (e: MigEvent) => void) =>
    invoke<void>("resume_migration", { id, action, onEvent: channel(onEvent) }),

  githubAccount: () => invoke<GitHubAccount>("github_account"),
  githubLogin: () => invoke<void>("github_login"),
  githubLogout: () => invoke<void>("github_logout"),
  gitSetIdentity: (name: string, email: string) => invoke<void>("git_set_identity", { name, email }),
  githubRepos: () => invoke<GitHubRepo[]>("github_repos"),
  githubClone: (fullName: string, parent: string, folder: string) => invoke<Project>("github_clone", { fullName, parent, folder }),
  githubPending: (projectId: number, withGitignore: boolean) => invoke<PublishPreview>("github_pending", { projectId, withGitignore }),
  githubPublish: (projectId: number, options: PublishOptions) => invoke<string>("github_publish", { projectId, options }),
  githubSync: (projectId: number, action: SyncAction, message?: string) => invoke<string>("github_sync", { projectId, action, message: message ?? null }),
  githubOpenWeb: (projectId: number) => invoke<void>("github_open_web", { projectId }),
  openUrl: (url: string) => invoke<void>("open_url", { url }),

  releaseInfo: (projectId: number) => invoke<ReleaseInfoResp>("release_info", { projectId }),
  releaseSetRepo: (projectId: number, repo: string | null) => invoke<void>("release_set_repo", { projectId, repo }),
  releaseCreateRepo: (projectId: number, name: string, isPrivate: boolean, description: string) =>
    invoke<string>("release_create_repo", { projectId, name, private: isPrivate, description }),
  /** 在后台开始发布，返回任务 id */
  releaseStart: (projectId: number, request: PublishReleaseReq) => invoke<number>("release_start", { projectId, request }),
  listTasks: () => invoke<BgTask[]>("list_tasks"),
  cancelTask: (id: number) => invoke<boolean>("cancel_task", { id }),
  dismissTask: (id: number) => invoke<void>("dismiss_task", { id }),
  quitApp: () => invoke<void>("quit_app"),
  fileSizes: (paths: string[]) => invoke<(number | null)[]>("file_sizes", { paths }),

  createProject: (request: {
    name: string;
    parent: string;
    category: string;
    tags: string[];
    notes: string;
    gitInit: boolean;
    readme: boolean;
  }) => invoke<Project>("create_project", { request }),
  /** path：新建 / 克隆用的母文件夹；migrationPath：迁移实际用的根目录（迁移根目录留空时同 path） */
  newProjectRoot: () => invoke<{ path: string; defaultPath: string; migrationPath: string }>("new_project_root"),

  gitLog: (projectId: number, skip: number, limit: number) => invoke<GitLog>("git_log", { projectId, skip, limit }),
  gitCommitDetail: (projectId: number, hash: string) => invoke<CommitDetail>("git_commit_detail", { projectId, hash }),
  gitWorkingChanges: (projectId: number) => invoke<FileChange[]>("git_working_changes", { projectId }),

  editorRead: (projectId: number, rel: string) =>
    invoke<{ relPath: string; content: string; encoding: string; eol: string; size: number; modified: string | null; readonly: boolean }>("editor_read", { projectId, rel }),
  editorSave: (projectId: number, request: { relPath: string; content: string; encoding: string; expectedModified: string | null; force: boolean }) =>
    invoke<{ modified: string | null; size: number; encoding: string }>("editor_save", { projectId, request }),
  editorCreate: (projectId: number, dir: string, name: string) => invoke<string>("editor_create", { projectId, dir, name }),
  editorImage: (projectId: number, rel: string) =>
    invoke<{ mime: string; data: string; size: number; modified: string | null }>("editor_image", { projectId, rel }),

  envScan: () => invoke<EnvScan>("env_scan"),
  /** 后台逐项计算 envScan 里大小为 null 的条目，算好一项推送一项 */
  envSizes: (onSize: (s: EnvSize) => void) => invoke<void>("env_sizes", { onSize: channel(onSize) }),
  envFixPreview: (fixId: string) => invoke<EnvFixPreview>("env_fix_preview", { fixId }),
  /** 执行前自动备份，返回备份 id */
  envFixApply: (fixId: string) => invoke<number>("env_fix_apply", { fixId }),
  envBackups: () => invoke<EnvBackup[]>("env_backups"),
  envRestore: (id: number) => invoke<void>("env_restore", { id }),
  /** 等卸载程序结束后返回；用户在卸载程序里取消时返回 false */
  envUninstall: (installId: string) => invoke<boolean>("env_uninstall", { installId }),
  /** 清理缓存、旧产物和依赖文件夹（id 来自 caches / stale / artifacts），逐项返回结果 */
  envClean: (ids: string[]) => invoke<EnvCleanResult[]>("env_clean", { ids }),
  envReveal: (id: string) => invoke<void>("env_reveal", { id }),
  envProject: (projectId: number) => invoke<EnvProjectUse[]>("env_project", { projectId }),
  /** 某个项目的旧产物和能整个删掉的文件夹，大小当场算好；返回的 id 可以直接交给 envClean */
  envProjectClean: (projectId: number) => invoke<EnvProjectClean>("env_project_clean", { projectId }),

  showMain: (browse?: number) => invoke<void>("show_main", { browse: browse ?? null }),
  hideQuick: () => invoke<void>("hide_quick"),

  // ---------------- 服务器连接与管理
  serverVaultStatus: () => invoke<ServerVaultStatus>("server_vault_status"),
  serverVaultInit: (masterPassword: string, idleLockMinutes: number) =>
    invoke<ServerVaultStatus>("server_vault_init", { masterPassword, idleLockMinutes }),
  serverVaultUnlock: (masterPassword: string) => invoke<ServerVaultStatus>("server_vault_unlock", { masterPassword }),
  serverVaultLock: () => invoke<ServerVaultStatus>("server_vault_lock"),
  serverVaultSetIdle: (idleLockMinutes: number) =>
    invoke<ServerVaultStatus>("server_vault_set_idle", { idleLockMinutes }),
  serverVaultChangePassword: (oldPassword: string, newPassword: string) =>
    invoke<void>("server_vault_change_password", { oldPassword, newPassword }),
  serverVaultReset: () => invoke<ServerVaultStatus>("server_vault_reset"),

  serverList: () => invoke<ServerItem[]>("server_list"),
  serverSave: (req: ServerSaveReq) => invoke<ServerItem>("server_save", { req }),
  serverDelete: (id: number) => invoke<void>("server_delete", { id }),
  serverTest: (id: number) => invoke<ServerTestResult>("server_test", { id }),
  serverExportJson: (path: string) => invoke<number>("server_export_json", { path }),
  serverPickKeyDir: () => invoke<string>("server_pick_key_dir"),
  serverReadKeyFile: (path: string) => invoke<string>("server_read_key_file", { path }),
  serverOpenExternalWt: (id: number) => invoke<void>("server_open_external_wt", { id }),

  serverConnect: (id: number, cols: number, rows: number, acceptFingerprint?: string | null) =>
    invoke<ServerConnectResult>("server_connect", { id, cols, rows, acceptFingerprint: acceptFingerprint ?? null }),
  serverDisconnect: (sessionId: string) => invoke<void>("server_disconnect", { sessionId }),
  serverTermWrite: (sessionId: string, data: string) => invoke<void>("server_term_write", { sessionId, data }),
  serverTermResize: (sessionId: string, cols: number, rows: number) =>
    invoke<void>("server_term_resize", { sessionId, cols, rows }),

  serverSftpList: (sessionId: string, path: string, showHidden: boolean) =>
    invoke<SftpListing>("server_sftp_list", { sessionId, path, showHidden }),
  serverSftpMkdir: (sessionId: string, dirPath: string) => invoke<void>("server_sftp_mkdir", { sessionId, dirPath }),
  serverSftpCreateFile: (sessionId: string, filePath: string) =>
    invoke<void>("server_sftp_create_file", { sessionId, filePath }),
  serverSftpRename: (sessionId: string, oldPath: string, newPath: string) =>
    invoke<void>("server_sftp_rename", { sessionId, oldPath, newPath }),
  serverSftpDelete: (sessionId: string, path: string, isDir: boolean) =>
    invoke<void>("server_sftp_delete", { sessionId, path, isDir }),
  serverSftpChmod: (sessionId: string, path: string, mode: number) =>
    invoke<void>("server_sftp_chmod", { sessionId, path, mode }),
  serverSftpUpload: (
    sessionId: string,
    localPaths: string[],
    remoteDir: string,
    onProgress: (p: SftpTransferProgress) => void,
  ) => invoke<string>("server_sftp_upload", { sessionId, localPaths, remoteDir, onProgress: channel(onProgress) }),
  serverSftpDownload: (
    sessionId: string,
    remotePath: string,
    localDir: string,
    onProgress: (p: SftpTransferProgress) => void,
  ) => invoke<string>("server_sftp_download", { sessionId, remotePath, localDir, onProgress: channel(onProgress) }),
  serverSftpCancelTransfer: (transferId: string) => invoke<void>("server_sftp_cancel_transfer", { transferId }),
  serverSftpReadText: (sessionId: string, path: string) =>
    invoke<RemoteTextFile>("server_sftp_read_text", { sessionId, path }),
  serverSftpWriteText: (sessionId: string, path: string, content: string) =>
    invoke<{ size: number }>("server_sftp_write_text", { sessionId, path, content }),

  serverMonitorPoll: (sessionId: string) => invoke<ServerMetrics>("server_monitor_poll", { sessionId }),
  serverSnippetList: () => invoke<ServerSnippet[]>("server_snippet_list"),
  serverSnippetSave: (req: ServerSnippetSaveReq) => invoke<ServerSnippet>("server_snippet_save", { req }),
  serverSnippetDelete: (id: number) => invoke<void>("server_snippet_delete", { id }),

  serverTunnelList: (serverId: number) => invoke<ServerTunnel[]>("server_tunnel_list", { serverId }),
  serverTunnelSave: (req: ServerTunnelSaveReq) => invoke<ServerTunnel>("server_tunnel_save", { req }),
  serverTunnelDelete: (id: number) => invoke<void>("server_tunnel_delete", { id }),
  serverTunnelStart: (sessionId: string, tunnelId: number) =>
    invoke<ServerTunnel>("server_tunnel_start", { sessionId, tunnelId }),
  serverTunnelStop: (tunnelId: number) => invoke<void>("server_tunnel_stop", { tunnelId }),
};
