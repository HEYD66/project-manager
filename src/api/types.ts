// 与 Rust 后端结构体一一对应（serde camelCase）。

export type Status = "active" | "paused" | "archived";

export const STATUS_LABEL: Record<Status, string> = {
  active: "进行中",
  paused: "暂停",
  archived: "归档",
};

export const STATUS_COLOR: Record<Status, string> = {
  active: "green",
  paused: "orange",
  archived: "default",
};

export interface Project {
  id: number;
  name: string;
  path: string;
  category: string;
  status: Status;
  stacks: string[];
  notes: string;
  favorite: boolean;
  gitRemote: string | null;
  defaultLauncher: string | null;
  releaseRepo: string | null;
  tags: string[];
  addedAt: string;
  lastOpenedAt: string | null;
  exists: boolean;
  modifiedAt: string | null;
}

export interface ProjectPatch {
  name?: string;
  category?: string;
  status?: Status;
  notes?: string;
  favorite?: boolean;
  tags?: string[];
  /** 空字符串表示清除 */
  defaultLauncher?: string;
}

export interface BatchPatch {
  category?: string;
  status?: Status;
  favorite?: boolean;
  addTags?: string[];
  removeTags?: string[];
}

export interface CommitInfo {
  hash: string;
  subject: string;
  date: string;
}

export interface GitInfo {
  isRepo: boolean;
  branch: string | null;
  detached: boolean;
  upstream: string | null;
  ahead: number;
  behind: number;
  changes: number;
  untracked: number;
  lastCommit: CommitInfo | null;
  remote: string | null;
  host: string | null;
  owner: string | null;
  error: string | null;
}

export interface Settings {
  markers: string[];
  excludes: string[];
  migrationRoot: string;
  pathTemplate: string;
  hashVerify: boolean;
  theme: "light" | "dark" | "system";
  viewMode: "table" | "card";
  /** 项目列表排序，“列:方向”，例如 opened:descend；manual 表示按 projectOrder */
  listSort: string;
  /** 手动排序（拖动）的结果：项目 id、分类全名、标签、技术栈的先后 */
  projectOrder: number[];
  categoryOrder: string[];
  tagOrder: string[];
  stackOrder: string[];
  defaultLauncher: string;
  closeToTray: boolean;
  globalShortcut: string;
  showHidden: boolean;
  newProjectRoot: string;
  /** "system" 跟随 Windows 强调色，或 #rrggbb */
  accent: string;
  /** 半透明外观；系统没有 Mica 时不生效 */
  glass: boolean;
}

export interface Launcher {
  id: string;
  name: string;
  program: string;
  args: string;
  terminal: boolean;
  builtin: boolean;
  sort: number;
}

export interface AppInfo {
  version: string;
  dbPath: string;
  dataDir: string;
  schemaVersion: number;
  gitVersion: string | null;
  shortcutError: string | null;
}

export interface Candidate {
  path: string;
  name: string;
  markers: string[];
  stacks: string[];
  registered: boolean;
}

export interface ScanProgress {
  dirsScanned: number;
  found: number;
  errors: number;
  current: string;
}

export interface ScanResult {
  candidates: Candidate[];
  dirsScanned: number;
  errors: number;
  cancelled: boolean;
}

export interface Drive {
  root: string;
  fixed: boolean;
  free: number | null;
}

export interface DirEntry {
  name: string;
  relPath: string;
  isDir: boolean;
  isLink: boolean;
  size: number;
  modified: string | null;
  hidden: boolean;
}

export interface Listing {
  relPath: string;
  entries: DirEntry[];
  total: number;
  omitted: number;
  hiddenCount: number;
}

export interface ProjectDetails {
  markers: string[];
  files: number;
  bytes: number;
}

export interface Risk {
  level: "error" | "warn";
  code: string;
  message: string;
}

export interface PlanItem {
  projectId: number;
  name: string;
  src: string;
  dst: string;
  files: number;
  bytes: number;
  risks: Risk[];
  ok: boolean;
}

export interface PlanRequest {
  projectId: number;
  dst?: string | null;
}

export type MigStatus =
  | "planned"
  | "copying"
  | "verifying"
  | "deleting_source"
  | "done"
  | "failed"
  | "rolled_back"
  | "cancelled"
  | "undone";

export const MIG_STATUS_LABEL: Record<MigStatus, string> = {
  planned: "待执行",
  copying: "复制中",
  verifying: "校验中",
  deleting_source: "删除原目录",
  done: "完成",
  failed: "失败",
  rolled_back: "已回滚",
  cancelled: "已取消",
  undone: "已撤销",
};

export type MigEvent =
  | { type: "status"; migrationId: number; projectId: number; status: MigStatus; error: string | null }
  | { type: "progress"; migrationId: number; filesDone: number; bytesDone: number; bytesTotal: number; current: string }
  | { type: "finished"; batchId: string; done: number; failed: number };

export interface MigrationRow {
  id: number;
  batchId: string;
  kind: "migrate" | "undo";
  projectId: number | null;
  projectName: string;
  src: string;
  dst: string;
  status: MigStatus;
  files: number;
  bytes: number;
  error: string | null;
  undoOf: number | null;
  createdAt: string;
  startedAt: string | null;
  finishedAt: string | null;
}

export interface ExportProject {
  name: string;
  path: string;
  category: string;
  status: string;
  tags: string[];
}

export interface FieldChange {
  field: string;
  old: string;
  new: string;
}

export interface ImportPreview {
  exportedAt: string;
  newProjects: ExportProject[];
  conflicts: { path: string; name: string; changes: FieldChange[] }[];
  unchanged: number;
  customLaunchers: number;
  hasSettings: boolean;
}

export interface ImportOptions {
  overwriteExisting: boolean;
  importSettings: boolean;
  importLaunchers: boolean;
}

export interface ImportResult {
  added: number;
  updated: number;
  skipped: number;
}

export interface GitRef {
  name: string;
  kind: "head" | "branch" | "remote" | "tag" | "other";
}

export interface LogCommit {
  hash: string;
  parents: string[];
  author: string;
  email: string;
  date: string;
  subject: string;
  refs: GitRef[];
}

export interface GitLog {
  commits: LogCommit[];
  hasMore: boolean;
  head: string | null;
}

export interface FileChange {
  status: "A" | "M" | "D" | "R" | "C" | "T" | "?" | "U";
  path: string;
  oldPath: string | null;
  additions: number | null;
  deletions: number | null;
}

export interface CommitDetail {
  hash: string;
  message: string;
  files: FileChange[];
  truncated: boolean;
}

export interface GitHubAccount {
  ghInstalled: boolean;
  loggedIn: boolean;
  login: string;
  name: string;
  id: number;
  avatarUrl: string;
  htmlUrl: string;
  noreplyEmail: string;
  gitName: string;
  gitEmail: string;
  error: string | null;
}

export interface GitHubRepo {
  name: string;
  nameWithOwner: string;
  description: string | null;
  isPrivate: boolean;
  isFork: boolean;
  url: string;
  updatedAt: string;
}

export interface PendingFiles {
  isRepo: boolean;
  hasCommits: boolean;
  hasGitignore: boolean;
  remote: string | null;
  branch: string | null;
  files: FileChange[];
  total: number;
  totalBytes: number;
  large: { path: string; size: number }[];
}

export interface PublishPreview {
  pending: PendingFiles;
  suggestedName: string;
  gitignore: string;
}

export interface PublishOptions {
  repoName: string;
  description: string;
  private: boolean;
  message: string;
  writeGitignore: boolean;
}

export type SyncAction = "commit" | "commitPush" | "push" | "pull" | "fetch";

export interface ReleaseItem {
  tagName: string;
  name: string;
  publishedAt: string | null;
  isDraft: boolean;
  isPrerelease: boolean;
  isLatest: boolean;
}

export interface Artifact {
  path: string;
  rel: string;
  size: number;
  modified: string | null;
}

export interface ReleaseInfoResp {
  repo: string | null;
  fromRemote: boolean;
  releases: ReleaseItem[];
  releasesError: string | null;
  artifacts: Artifact[];
  suggestedTag: string;
  hasBrowserData: boolean;
  projectPath: string;
  projectName: string;
}

export interface PublishReleaseReq {
  repo: string;
  tag: string;
  title: string;
  notes: string;
  draft: boolean;
  prerelease: boolean;
  files: string[];
  zipFolder: { path: string; name: string; excludeBrowser: boolean } | null;
  appendIfExists: boolean;
}


export interface BgTask {
  id: number;
  kind: string;
  title: string;
  projectId: number | null;
  status: "running" | "done" | "failed" | "cancelled";
  stage: "preparing" | "zipping" | "creating" | "uploading" | "publishing" | "cleaning";
  detail: string;
  fileIndex: number;
  fileCount: number;
  bytesDone: number;
  bytesTotal: number;
  allDone: number;
  allTotal: number;
  speed: number;
  url: string | null;
  error: string | null;
  startedAt: string;
  finishedAt: string | null;
  key: string;
}

// ---------------------------------------------------------------- 运行环境

export type EnvKind = "python" | "node" | "java" | "go" | "rust" | "dotnet" | "android" | "system";
/** 建议：safe 可以删，check 看情况，keep 别删 */
export type EnvAdvice = "safe" | "check" | "keep";

export interface EnvUninstall {
  /** uninstaller 系统卸载程序；pymanager 用 py uninstall；vsInstaller 打开 Visual Studio Installer；rustup 用 rustup self uninstall */
  kind: "uninstaller" | "pymanager" | "vsInstaller" | "rustup";
  /** 白话的卸载途径，例如“用系统卸载程序” */
  label: string;
  /** 卸载程序会弹管理员确认 */
  needsAdmin: boolean;
}

export interface EnvUsage {
  projectId: number;
  /** 判断依据，例如“.venv（基于 3.11）”“package.json 的 engines” */
  via: string;
}

export interface EnvInstall {
  id: string;
  kind: EnvKind;
  name: string;
  version: string | null;
  path: string;
  /** 安装方式，例如“官方安装包”“Python 安装管理器”“随 hermes 附带” */
  source: string;
  /** null 表示还在计算 */
  bytes: number | null;
  /** 同类条目合并显示时的条数，例如 VC++ 运行库 24 项 */
  count: number | null;
  /** 敲这些命令时运行的就是它 */
  defaultFor: string[];
  description: string;
  advice: EnvAdvice;
  adviceText: string;
  usedBy: EnvUsage[];
  uninstall: EnvUninstall | null;
  /** “设为默认”对应的修复动作 id，跟有没有问题无关，随时可以做；已经是默认、或者这一类只有一个版本时为 null */
  setDefaultFix: string | null;
}

export interface EnvCommand {
  command: string;
  /** 实际运行的文件；null 表示 PATH 里找不到 */
  resolved: string | null;
  version: string | null;
  installId: string | null;
  /** 在哪一级 PATH 里找到的 */
  scope: "machine" | "user" | null;
  /** PATH 里排在后面、不会被用到的同名文件 */
  shadowed: string[];
}

export interface EnvFixOption {
  id: string;
  label: string;
  /** 这个方案的结果，白话 */
  hint: string;
  recommended: boolean;
}

export interface EnvIssue {
  id: string;
  level: "error" | "warn" | "info";
  title: string;
  detail: string;
  fixes: EnvFixOption[];
  /** 需要卸载某个组件才能解决时，指向那个组件 */
  installId: string | null;
}

export interface EnvFixPreview {
  fixId: string;
  title: string;
  /** 用户级 PATH 改前改后；没有改动时两者相同 */
  pathBefore: string[];
  pathAfter: string[];
  /** 用户级环境变量的改动；null 表示没有这个变量 */
  vars: { name: string; before: string | null; after: string | null }[];
  /** 改完后各命令的变化 */
  effects: { command: string; before: string; after: string }[];
  notes: string[];
}

export interface EnvPathEntry {
  scope: "machine" | "user";
  path: string;
  exists: boolean;
  /** 前面已经出现过同一个目录 */
  duplicate: boolean;
  /** 这个目录里有哪些常用命令 */
  provides: string[];
}

export interface EnvBackup {
  id: number;
  at: string;
  reason: string;
}

export interface EnvCache {
  id: string;
  name: string;
  path: string;
  bytes: number | null;
  /** 清理方式，例如“pip cache purge”或“删除文件夹” */
  method: string;
  description: string;
}

export interface EnvArtifact {
  id: string;
  projectId: number;
  /** 文件夹在项目里的相对路径，例如 node_modules、src-tauri\target */
  name: string;
  path: string;
  bytes: number | null;
  /** 删了以后怎么重新生成 */
  restore: string;
}

/**
 * 版本更新后留下的旧东西，只删旧的、留下在用的：
 * package 旧版本安装包（每个程序留最新 2 个版本）；build 过期的编译缓存；
 * tool 工具临时缓存（删了自动重建）；global 全局缓存里的旧版本（项目在用的和最新 2 个保留）
 */
export type EnvStaleKind = "package" | "build" | "tool" | "global";

export interface EnvStale {
  id: string;
  kind: EnvStaleKind;
  /** 项目里的为项目 id，全局缓存为 null */
  projectId: number | null;
  /** 例如“安装包 1.0.0”“Rust 增量编译缓存”“Electron 下载缓存” */
  name: string;
  /** 一个文件夹；多个文件时是它们所在的文件夹 */
  path: string;
  /** 具体删哪些（文件名、版本号），悬停时显示 */
  files: string[];
  bytes: number | null;
  /** 为什么算旧的、留下了什么，例如“保留了 1.0.2、1.0.1” */
  reason: string;
}

/** 整份测试数据需手动确认，不能当作可重建缓存。 */
export interface EnvTestDir {
  id: string;
  projectId: number;
  name: string;
  path: string;
  group: string;
  kind: "profile" | "tool";
  modifiedAt: string | null;
  bytes: number | null;
  status: "inUse" | "referenced" | "latest" | "candidate" | "unknown";
  reason: string;
}

export interface EnvScan {
  scannedAt: string;
  installs: EnvInstall[];
  commands: EnvCommand[];
  issues: EnvIssue[];
  path: EnvPathEntry[];
  caches: EnvCache[];
  artifacts: EnvArtifact[];
  stale: EnvStale[];
  testDirs: EnvTestDir[];
}

/** 文件浏览里“清理”用：这个项目的旧产物和能整个删掉的文件夹，大小都已算好 */
export interface EnvProjectClean {
  stale: EnvStale[];
  testDirs: EnvTestDir[];
  artifacts: EnvArtifact[];
}

/** 后台算好一项的大小 */
export interface EnvSize {
  id: string;
  bytes: number;
}

export interface EnvCleanResult {
  id: string;
  ok: boolean;
  freed: number;
  error: string | null;
}

export interface EnvProjectUse {
  installId: string;
  name: string;
  via: string;
}

// ---------------------------------------------------------------- 服务器连接与管理

export type ServerAuthKind = "password" | "key_path" | "key_embedded";

export const SERVER_AUTH_LABEL: Record<ServerAuthKind, string> = {
  password: "密码",
  key_path: "本机私钥",
  key_embedded: "便携加密私钥",
};

export interface ServerVaultStatus {
  initialized: boolean;
  unlocked: boolean;
  /** 空闲自动锁定分钟数，0 表示仅手动锁定 */
  idleLockMinutes: number;
  serverCount: number;
}

export interface ServerItem {
  id: number;
  name: string;
  groupName: string;
  host: string;
  port: number;
  username: string;
  authKind: ServerAuthKind;
  keyPath: string;
  hasSecret: boolean;
  tags: string[];
  notes: string;
  createdAt: string;
  lastConnectedAt: string | null;
}

export interface ServerSaveReq {
  id?: number | null;
  name: string;
  groupName: string;
  host: string;
  port: number;
  username: string;
  authKind: ServerAuthKind;
  password?: string | null;
  keyPath?: string | null;
  keyContent?: string | null;
  passphrase?: string | null;
  /** 编辑时为 true 且未填新密码/私钥，则保留原加密凭证 */
  keepSecret?: boolean;
  tags: string[];
  notes: string;
}

export interface ServerTestResult {
  ok: boolean;
  latencyMs: number | null;
  banner: string | null;
  error: string | null;
}

export interface HostKeyPrompt {
  hostPort: string;
  keyType: string;
  fingerprint: string;
  kind: "new" | "changed";
  previousFingerprint: string | null;
}

export type ServerConnectResult =
  | {
      status: "connected";
      sessionId: string;
      initialCwd: string;
      osHint: "linux" | "windows" | "unknown";
    }
  | {
      status: "host_key";
      prompt: HostKeyPrompt;
    };

export interface ServerTermDataEvent {
  sessionId: string;
  data: string;
}

export interface ServerSessionStatusEvent {
  sessionId: string;
  state: "connected" | "disconnected" | "error";
  reason: string | null;
}

export interface SftpEntry {
  name: string;
  path: string;
  isDir: boolean;
  isSymlink: boolean;
  size: number;
  /** Unix 权限位，如 0o755 (493) */
  mode: number;
  permText: string;
  owner: string;
  modifiedAt: string | null;
}

export interface SftpListing {
  cwd: string;
  entries: SftpEntry[];
}

export interface SftpTransferProgress {
  transferId: string;
  direction: "upload" | "download";
  fileName: string;
  bytesDone: number;
  bytesTotal: number;
  done: boolean;
  error: string | null;
}

export interface RemoteTextFile {
  path: string;
  content: string;
  size: number;
  encoding: string;
  readonly: boolean;
}

export interface ServerMetrics {
  supported: boolean;
  reason: string | null;
  osName: string | null;
  uptimeSec: number | null;
  cpuPercent: number;
  loadAvg: [number, number, number] | null;
  memUsedBytes: number;
  memTotalBytes: number;
  diskUsedBytes: number;
  diskTotalBytes: number;
  diskMount: string;
  sampledAt: string;
}

export interface ServerSnippet {
  id: number;
  groupName: string;
  name: string;
  command: string;
  description: string;
  autoEnter: boolean;
  sort: number;
}

export interface ServerSnippetSaveReq {
  id?: number | null;
  groupName: string;
  name: string;
  command: string;
  description: string;
  autoEnter: boolean;
}

export interface ServerTunnel {
  id: number;
  serverId: number;
  name: string;
  /** 配置的本机监听端口，0 表示自动分配空闲端口 */
  localPort: number;
  remoteHost: string;
  remotePort: number;
  openInBrowser: boolean;
  createdAt: string;
  active: boolean;
  boundPort: number | null;
  activeConns: number;
  lastError: string | null;
}

export interface ServerTunnelSaveReq {
  id?: number | null;
  serverId: number;
  name: string;
  localPort: number;
  remoteHost: string;
  remotePort: number;
  openInBrowser: boolean;
}
