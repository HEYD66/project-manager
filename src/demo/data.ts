// 演示模式（npm run demo）的模拟数据。不连后端，所有数据都在内存里，刷新页面恢复原样。
import type {
  BgTask,
  Candidate,
  CommitDetail,
  DirEntry,
  FileChange,
  GitHubAccount,
  GitHubRepo,
  GitInfo,
  Launcher,
  LogCommit,
  MigrationRow,
  Project,
  Settings,
} from "../api/types";

const MIN = 60_000;
const HOUR = 60 * MIN;
const DAY = 24 * HOUR;
export const ago = (ms: number) => new Date(Date.now() - ms).toISOString();

/** 固定的 40 位假哈希，同一个种子每次一样 */
export function fakeHash(seed: string): string {
  let h1 = 0x811c9dc5;
  let out = "";
  for (let round = 0; out.length < 40; round++) {
    for (const ch of seed + round) h1 = Math.imul(h1 ^ ch.charCodeAt(0), 0x01000193) >>> 0;
    out += h1.toString(16).padStart(8, "0");
  }
  return out.slice(0, 40);
}

// ---------------------------------------------------------------- 项目

type P = Partial<Project> & Pick<Project, "id" | "name" | "path">;
const base = (p: P): Project => ({
  category: "",
  status: "active",
  stacks: [],
  notes: "",
  favorite: false,
  gitRemote: null,
  defaultLauncher: null,
  releaseRepo: null,
  tags: [],
  addedAt: ago(120 * DAY),
  lastOpenedAt: null,
  exists: true,
  modifiedAt: ago(3 * DAY),
  ...p,
});

export const projects: Project[] = [
  base({ id: 1, name: "商城后台", path: "D:\\work\\客户A\\shop-admin", category: "工作/客户A", stacks: ["Node", "Vue"], tags: ["后台", "交付中"], favorite: true, notes: "客户 A 的运营后台\n下周二前交付订单导出和退款审核", gitRemote: "https://github.com/demo-user/shop-admin.git", lastOpenedAt: ago(25 * MIN), modifiedAt: ago(12 * MIN) }),
  base({ id: 2, name: "商城小程序", path: "D:\\work\\客户A\\shop-miniapp", category: "工作/客户A", stacks: ["Node"], tags: ["小程序", "交付中"], gitRemote: "https://github.com/demo-user/shop-miniapp.git", lastOpenedAt: ago(5 * HOUR), modifiedAt: ago(4 * HOUR) }),
  base({ id: 3, name: "物流看板", path: "D:\\work\\客户B\\logistics-dashboard", category: "工作/客户B", status: "paused", stacks: ["React", "Node"], tags: ["数据可视化"], notes: "等客户确认接口文档后继续", gitRemote: "https://github.com/demo-user/logistics-dashboard.git", lastOpenedAt: ago(9 * DAY), modifiedAt: ago(11 * DAY) }),
  base({ id: 4, name: "报价单生成器", path: "D:\\work\\客户B\\quote-tool", category: "工作/客户B", status: "archived", stacks: ["Python"], tags: ["脚本"], lastOpenedAt: ago(60 * DAY), modifiedAt: ago(75 * DAY) }),
  base({ id: 5, name: "本地项目管理器", path: "D:\\Projects\\project-manager", category: "工作/内部工具", stacks: ["Tauri", "Rust", "React"], tags: ["桌面应用"], favorite: true, notes: "Linear 风界面改版中", gitRemote: "https://github.com/demo-user/project-manager.git", releaseRepo: "demo-user/project-manager", lastOpenedAt: ago(3 * MIN), modifiedAt: ago(2 * MIN) }),
  base({ id: 6, name: "示例待办", path: "D:\\Projects\\project-manager\\projects\\示例待办", category: "工作/内部工具", stacks: ["Electron", "React"], tags: ["桌面应用"], lastOpenedAt: ago(2 * HOUR), modifiedAt: ago(40 * MIN) }),
  base({ id: 7, name: "发票识别脚本", path: "D:\\scripts\\invoice-ocr", category: "工作/内部工具", stacks: ["Python"], tags: ["脚本"], notes: "每月 1 号跑一次，结果发财务群", lastOpenedAt: ago(8 * DAY), modifiedAt: ago(8 * DAY) }),
  base({ id: 8, name: "rust-learning", path: "D:\\learn\\rust-learning", category: "个人/学习", stacks: ["Rust"], tags: ["笔记"], gitRemote: "https://github.com/demo-user/rust-learning.git", lastOpenedAt: ago(1 * DAY), modifiedAt: ago(1 * DAY) }),
  base({ id: 9, name: "leetcode", path: "D:\\learn\\leetcode", category: "个人/学习", status: "paused", stacks: ["Python", "Go"], tags: ["笔记"], lastOpenedAt: ago(21 * DAY), modifiedAt: ago(21 * DAY) }),
  base({ id: 10, name: "blog", path: "D:\\personal\\blog", category: "个人", stacks: ["Node"], tags: ["写作"], favorite: true, notes: "Astro 博客，每周日更新一篇", gitRemote: "https://github.com/demo-user/blog.git", lastOpenedAt: ago(2 * DAY), modifiedAt: ago(2 * DAY) }),
  base({ id: 11, name: "dotfiles", path: "C:\\Users\\demo\\dotfiles", category: "个人/开源", tags: ["配置"], gitRemote: "https://github.com/demo-user/dotfiles.git", lastOpenedAt: ago(14 * DAY), modifiedAt: ago(30 * DAY) }),
  base({ id: 12, name: "markdown-lint-cn", path: "D:\\oss\\markdown-lint-cn", category: "个人/开源", stacks: ["Node"], tags: ["开源"], favorite: true, notes: "中文 Markdown 排版检查（盘古之白、标点）", gitRemote: "https://github.com/demo-user/markdown-lint-cn.git", lastOpenedAt: ago(4 * DAY), modifiedAt: ago(3 * DAY) }),
  base({ id: 13, name: "图片压缩实验", path: "D:\\lab\\image-squash", category: "实验", status: "paused", stacks: ["Go"], lastOpenedAt: ago(33 * DAY), modifiedAt: ago(40 * DAY) }),
  base({ id: 14, name: "语音转写 demo", path: "D:\\lab\\whisper-demo", category: "实验", status: "archived", stacks: ["Python"], notes: "移动硬盘上的旧版本", exists: false, modifiedAt: null, lastOpenedAt: ago(90 * DAY) }),
  base({ id: 15, name: "旧版官网", path: "E:\\backup\\old-website", status: "archived", exists: false, modifiedAt: null }),
  base({ id: 16, name: "Flutter 记账", path: "D:\\mobile\\ledger-app", status: "paused", stacks: ["Flutter"], tags: ["移动端"], lastOpenedAt: ago(45 * DAY), modifiedAt: ago(50 * DAY) }),
];

// 地址参数 ?rows=300：把示例项目复制到这么多行，用来测长列表的滚动性能
const BASE_COUNT = projects.length;
const ROWS = Math.min(Number(new URLSearchParams(location.search).get("rows")) || 0, 2000);
for (let i = BASE_COUNT; i < ROWS; i++) {
  const src = projects[i % BASE_COUNT];
  projects.push({ ...src, id: i + 1, name: `${src.name} ${Math.floor(i / BASE_COUNT) + 1}`, path: `${src.path}-${i + 1}`, favorite: false });
}

export function newProject(path: string, extra: Partial<Project> = {}): Project {
  const id = Math.max(0, ...projects.map((p) => p.id)) + 1;
  const name = path.split(/[\\/]/).filter(Boolean).pop() ?? `项目 ${id}`;
  const p = base({ id, name, path, addedAt: new Date().toISOString(), modifiedAt: new Date().toISOString(), ...extra });
  projects.push(p);
  return p;
}

// ---------------------------------------------------------------- Git 状态

const NOT_REPO: GitInfo = { isRepo: false, branch: null, detached: false, upstream: null, ahead: 0, behind: 0, changes: 0, untracked: 0, lastCommit: null, remote: null, host: null, owner: null, error: null };

function repo(id: number, branch: string, o: Partial<GitInfo> = {}): GitInfo {
  const p = projects.find((x) => x.id === id)!;
  const remote = p.gitRemote;
  return {
    isRepo: true,
    branch,
    detached: false,
    upstream: remote ? `origin/${branch}` : null,
    ahead: 0,
    behind: 0,
    changes: 0,
    untracked: 0,
    lastCommit: { hash: fakeHash(`last-${id}`), subject: "更新", date: p.modifiedAt ?? ago(DAY) },
    remote,
    host: remote ? "github.com" : null,
    owner: remote ? "demo-user" : null,
    error: null,
    ...o,
  };
}

export function gitInfo(id: number): GitInfo {
  switch (id) {
    case 1: return repo(1, "main", { changes: 3, untracked: 1, ahead: 2, lastCommit: { hash: fakeHash("l1"), subject: "新增：订单导出", date: ago(40 * MIN) } });
    case 2: return repo(2, "feat/coupon", { ahead: 1, lastCommit: { hash: fakeHash("l2"), subject: "优化：优惠券列表分页", date: ago(4 * HOUR) } });
    case 3: return repo(3, "main", { behind: 4 });
    case 5: return repo(5, "feat/ui-linear", { changes: 17, untracked: 2, upstream: null, lastCommit: { hash: fakeHash("c-a"), subject: "优化：界面改为 Linear 风", date: ago(20 * MIN) } });
    case 6: return repo(6, "feat/todo-desk", { changes: 36, untracked: 12, upstream: null });
    case 8: return repo(8, "main");
    case 9: return repo(9, "master", { upstream: null });
    case 10: return repo(10, "main", { changes: 1 });
    case 11: return repo(11, "main", { ahead: 1 });
    case 12: return repo(12, "dev", { changes: 2, behind: 1 });
    case 16: return repo(16, "main", { upstream: null });
    default: return NOT_REPO;
  }
}

// ---------------------------------------------------------------- 提交历史（带分支和合并）

const ME = { author: "demo-user", email: "1234567+demo-user@users.noreply.github.com" };
const LIN = { author: "林薇", email: "linwei@example.com" };

const LOG: [id: string, parents: string[], subject: string, who: typeof ME, agoMs: number, refs?: LogCommit["refs"]][] = [
  ["c-a", ["c-b"], "优化：界面改为 Linear 风，颜色和尺寸统一走设计令牌", ME, 20 * MIN, [{ name: "feat/ui-linear", kind: "head" }]],
  ["c-x", ["c-d"], "修复：扫描时跳过符号链接循环", LIN, 2 * HOUR, [{ name: "fix/scan-symlink", kind: "branch" }, { name: "origin/fix/scan-symlink", kind: "remote" }]],
  ["c-b", ["c-c"], "新增：设计令牌 tokens.ts 和 Inter 字体", ME, 3 * HOUR],
  ["c-c", ["c-d", "c-e"], "合并分支 'feat/category-tree'", ME, 1 * DAY, [{ name: "main", kind: "branch" }, { name: "origin/main", kind: "remote" }]],
  ["c-d", ["c-f"], "修复：迁移根目录留空时使用新建项目的母文件夹", ME, 1 * DAY + 2 * HOUR],
  ["c-e", ["c-g"], "优化：分类树支持折叠，子分类缩进对齐", LIN, 1 * DAY + 5 * HOUR],
  ["c-f", ["c-h"], "优化：界面出错时显示错误信息，不再白屏", ME, 2 * DAY],
  ["c-g", ["c-h"], "新增：侧栏分类树", LIN, 2 * DAY + 3 * HOUR],
  ["c-h", ["c-i"], "发布：0.3.0", ME, 4 * DAY, [{ name: "v0.3.0", kind: "tag" }]],
  ["c-i", ["c-j", "c-k"], "合并分支 'feat/quick-search'", ME, 4 * DAY + 2 * HOUR],
  ["c-j", ["c-l"], "修复：列表排序在重启后丢失", ME, 5 * DAY],
  ["c-k", ["c-m"], "优化：快速搜索小窗按需创建", ME, 5 * DAY + 4 * HOUR],
  ["c-l", ["c-n"], "新增：项目备注在列表中显示", LIN, 6 * DAY],
  ["c-m", ["c-n"], "新增：全局快捷键呼出快速搜索", ME, 6 * DAY + 6 * HOUR],
  ["c-n", ["c-o"], "优化：详情抽屉自动保存", ME, 8 * DAY],
  ["c-o", ["c-p"], "新增：GitHub 上传、同步和 Release 发布", ME, 10 * DAY, [{ name: "v0.2.0", kind: "tag" }]],
  ["c-p", ["c-q"], "新增：项目迁移（复制、校验、可撤销）", ME, 13 * DAY],
  ["c-q", ["c-r"], "新增：Git 历史和提交图", LIN, 16 * DAY],
  ["c-r", ["c-s"], "新增：内置编辑器（Monaco）", ME, 19 * DAY],
  ["c-s", ["c-t"], "新增：文件浏览", ME, 22 * DAY, [{ name: "v0.1.0", kind: "tag" }]],
  ["c-t", ["c-u"], "新增：扫描磁盘识别项目", ME, 25 * DAY],
  ["c-u", [], "初始提交：本地项目管理器（Tauri 2 + React）", ME, 30 * DAY],
];

export const commits: LogCommit[] = LOG.map(([id, parents, subject, who, ms, refs]) => ({
  hash: fakeHash(id),
  parents: parents.map(fakeHash),
  ...who,
  date: ago(ms),
  subject,
  refs: refs ?? [],
}));
export const HEAD = fakeHash("c-a");

const FILE_SETS: FileChange[][] = [
  [
    { status: "M", path: "src/styles.css", oldPath: null, additions: 512, deletions: 468 },
    { status: "M", path: "src/theme.tsx", oldPath: null, additions: 168, deletions: 74 },
    { status: "A", path: "src/tokens.ts", oldPath: null, additions: 132, deletions: 0 },
    { status: "A", path: "src/components/Chips.tsx", oldPath: null, additions: 31, deletions: 0 },
    { status: "M", path: "src/components/GitHistory.tsx", oldPath: null, additions: 38, deletions: 29 },
    { status: "M", path: "src/components/editor/EditorPane.tsx", oldPath: null, additions: 47, deletions: 12 },
    { status: "M", path: "package.json", oldPath: null, additions: 1, deletions: 0 },
  ],
  [
    { status: "M", path: "src-tauri/src/scan.rs", oldPath: null, additions: 24, deletions: 6 },
    { status: "A", path: "src-tauri/tests/symlink_loop.rs", oldPath: null, additions: 58, deletions: 0 },
  ],
  [
    { status: "R", path: "src/components/CategoryTree.tsx", oldPath: "src/components/CategoryList.tsx", additions: 12, deletions: 8 },
    { status: "M", path: "src/components/Sidebar.tsx", oldPath: null, additions: 96, deletions: 41 },
    { status: "D", path: "src/components/OldFilter.tsx", oldPath: null, additions: 0, deletions: 73 },
    { status: "M", path: "src/App.smoke.test.tsx", oldPath: null, additions: 9, deletions: 0 },
  ],
  [
    { status: "M", path: "README.md", oldPath: null, additions: 6, deletions: 2 },
    { status: "M", path: "src-tauri/tauri.conf.json", oldPath: null, additions: 1, deletions: 1 },
    { status: "A", path: "docs/screenshot.png", oldPath: null, additions: null, deletions: null },
  ],
];

export function commitDetail(hash: string): CommitDetail {
  const i = commits.findIndex((c) => c.hash === hash);
  const c = commits[i];
  const body =
    i === 0
      ? "\n\n- 颜色、字体、圆角、间距、动效集中在 src/tokens.ts\n- 状态色只用小圆点，标签改为中性灰\n- Monaco 和 Git 提交图跟随主题"
      : c && c.parents.length > 1
        ? ""
        : "\n\n顺手整理了相关的测试。";
  return { hash, message: (c?.subject ?? "提交") + body, files: FILE_SETS[Math.max(0, i) % FILE_SETS.length], truncated: false };
}

export function workingChanges(projectId: number): FileChange[] {
  const info = gitInfo(projectId);
  if (!info.isRepo || info.changes + info.untracked === 0) return [];
  return [
    { status: "M", path: "src/styles.css", oldPath: null, additions: 214, deletions: 189 },
    { status: "M", path: "src/theme.tsx", oldPath: null, additions: 41, deletions: 17 },
    { status: "A", path: "src/demo/data.ts", oldPath: null, additions: 380, deletions: 0 },
    { status: "D", path: "src/legacy.css", oldPath: null, additions: 0, deletions: 52 },
    { status: "R", path: "src/components/Chips.tsx", oldPath: "src/components/Tags.tsx", additions: 4, deletions: 2 },
    { status: "?", path: "scripts/tmp/notes.md", oldPath: null, additions: null, deletions: null },
  ].slice(0, Math.max(2, Math.min(6, info.changes + info.untracked))) as FileChange[];
}

// ---------------------------------------------------------------- 文件

interface Node {
  name: string;
  dir?: Node[];
  size?: number;
  hidden?: boolean;
  days?: number;
}

const TREE: Node[] = [
  { name: ".git", dir: [{ name: "HEAD", size: 23 }], hidden: true },
  { name: ".github", dir: [{ name: "workflows", dir: [{ name: "ci.yml", size: 812 }] }], hidden: true },
  { name: "docs", dir: [{ name: "design.md", size: 6120, days: 2 }, { name: "screenshot.png", size: 184_320, days: 4 }] },
  { name: "public", dir: [{ name: "logo.svg", size: 1_204, days: 30 }, { name: "favicon.ico", size: 15_086, days: 30 }] },
  { name: "scripts", dir: [{ name: "build.py", size: 2_310, days: 9 }, { name: "release.ps1", size: 1_870, days: 12 }] },
  {
    name: "src",
    dir: [
      { name: "components", dir: [{ name: "Chips.tsx", size: 1_180 }, { name: "Sidebar.tsx", size: 8_940 }, { name: "ProjectTable.tsx", size: 7_410 }] },
      { name: "lib", dir: [{ name: "format.ts", size: 3_020, days: 6 }, { name: "search.ts", size: 5_870, days: 6 }] },
      { name: "App.tsx", size: 9_812 },
      { name: "main.tsx", size: 2_105, days: 5 },
      { name: "styles.css", size: 24_380 },
      { name: "theme.tsx", size: 10_240 },
      { name: "tokens.ts", size: 4_096 },
    ],
  },
  { name: "src-tauri", dir: [{ name: "src", dir: [{ name: "main.rs", size: 3_544, days: 3 }, { name: "scan.rs", size: 12_870, days: 3 }] }, { name: "Cargo.toml", size: 1_260, days: 10 }] },
  { name: ".env.local", size: 128, hidden: true, days: 40 },
  { name: ".gitignore", size: 214, days: 20 },
  { name: "LICENSE", size: 1_071, days: 30 },
  { name: "README.md", size: 4_812, days: 1 },
  { name: "package.json", size: 1_342, days: 1 },
  { name: "tsconfig.json", size: 612, days: 25 },
  { name: "vite.config.ts", size: 1_530, days: 2 },
  { name: "font.woff2", size: 48_256, days: 30 },
];

function find(rel: string): Node[] | null {
  let cur: Node[] = TREE;
  for (const part of rel.split("/").filter(Boolean)) {
    const n = cur.find((x) => x.name === part && x.dir);
    if (!n?.dir) return null;
    cur = n.dir;
  }
  return cur;
}

export function listDir(rel: string, showHidden: boolean) {
  const nodes = find(rel) ?? [];
  const all: DirEntry[] = nodes.map((n, i) => ({
    name: n.name,
    relPath: rel ? `${rel}/${n.name}` : n.name,
    isDir: !!n.dir,
    isLink: false,
    size: n.size ?? 0,
    modified: ago((n.days ?? 0) * DAY + (i + 1) * 37 * MIN),
    hidden: !!n.hidden,
  }));
  all.sort((a, b) => Number(b.isDir) - Number(a.isDir) || a.name.localeCompare(b.name));
  const entries = showHidden ? all : all.filter((e) => !e.hidden);
  return { relPath: rel, entries, total: entries.length, omitted: 0, hiddenCount: all.length - entries.length };
}

const FILES: Record<string, string> = {
  "README.md": `# 本地项目管理器

管理本机上散落在各处的项目：统一列表、按分类和标签筛选、一键用常用工具打开。

## 功能

- 扫描磁盘，自动识别项目（\`package.json\`、\`Cargo.toml\`、\`.git\` 等）
- 分类树、标签、技术栈、收藏、备注
- 内置文件浏览、编辑器和 Git 历史
- 迁移项目到新位置（复制 → 校验 → 删除原目录，可撤销）

## 开发

\`\`\`powershell
npm install
npm run tauri dev
\`\`\`
`,
  "package.json": `{
  "name": "project-manager",
  "private": true,
  "version": "0.3.0",
  "type": "module",
  "scripts": {
    "dev": "vite",
    "demo": "vite --mode demo",
    "build": "tsc --noEmit && vite build",
    "test": "vitest run"
  },
  "dependencies": {
    "antd": "^6.7.0",
    "react": "^19.3.1"
  }
}
`,
  "tsconfig.json": `{
  "compilerOptions": {
    "target": "ES2022",
    "module": "ESNext",
    "jsx": "react-jsx",
    "strict": true,
    "noEmit": true
  },
  "include": ["src"]
}
`,
  ".gitignore": "node_modules/\ndist/\nsrc-tauri/target/\n*.log\nscripts/tmp/\n",
  ".env.local": "VITE_API_BASE=http://localhost:8080\n",
  LICENSE: "MIT License\n\nCopyright (c) 2026 demo-user\n\nPermission is hereby granted, free of charge, to any person obtaining a copy\nof this software and associated documentation files (the \"Software\")...\n",
  "src/App.tsx": `// 主窗口：左侧栏 + 顶部搜索 + 页面内容。
import { Layout } from "antd";
import { useMemo, useState } from "react";
import { Sidebar } from "./components/Sidebar";
import { applyFilter, EMPTY_FILTER, type Filter } from "./lib/search";
import { useStore } from "./store";

export default function App() {
  const { projects } = useStore();
  const [filter, setFilter] = useState<Filter>(EMPTY_FILTER);
  const list = useMemo(() => applyFilter(projects, filter), [projects, filter]);

  return (
    <Layout className="app-layout">
      <Layout.Sider width={236} className="app-sider">
        <Sidebar />
      </Layout.Sider>
      <Layout.Content className="app-content">
        {list.length} 个项目
      </Layout.Content>
    </Layout>
  );
}
`,
  "src/tokens.ts": `// 设计令牌：Linear 风。颜色、字体、圆角、间距、动效都从这里取。
export const LINEAR_ACCENT = "#5e6ad2";

export const RADIUS = { xs: 4, sm: 6, md: 8 } as const;
export const MOTION = { fast: 0.1, mid: 0.15, slow: 0.2, ease: "cubic-bezier(0.2, 0, 0, 1)" } as const;

export function alpha(hex: string, a: number): string {
  const n = parseInt(hex.slice(1), 16);
  return \`rgba(\${(n >> 16) & 255}, \${(n >> 8) & 255}, \${n & 255}, \${a})\`;
}
`,
  "src/styles.css": `/* 内容区是一块描边面板 */
.app-content {
  margin: 0 8px 8px 0;
  background: var(--bg-1);
  border: 1px solid var(--line);
  border-radius: var(--r-md);
}

.side-item.active {
  background: var(--active);
  font-weight: 500;
}

@media (prefers-reduced-motion: reduce) {
  * { animation-duration: 0.001ms !important; }
}
`,
  "src/lib/format.ts": `/** 相对时间：刚刚、5 分钟前、3 天前 */
export function relativeTime(iso: string | null): string {
  if (!iso) return "—";
  const s = (Date.now() - new Date(iso).getTime()) / 1000;
  if (s < 60) return "刚刚";
  if (s < 3600) return \`\${Math.floor(s / 60)} 分钟前\`;
  if (s < 86400) return \`\${Math.floor(s / 3600)} 小时前\`;
  return \`\${Math.floor(s / 86400)} 天前\`;
}
`,
  "src-tauri/src/main.rs": `// 程序入口：建窗口、注册命令、托盘和全局快捷键。
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod scan;

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .invoke_handler(tauri::generate_handler![scan::scan, scan::cancel_scan])
        .run(tauri::generate_context!())
        .expect("启动失败");
}
`,
  "src-tauri/Cargo.toml": `[package]
name = "project-manager"
version = "0.3.0"
edition = "2021"

[dependencies]
tauri = { version = "2", features = ["tray-icon"] }
serde = { version = "1", features = ["derive"] }
rusqlite = { version = "0.32", features = ["bundled"] }
`,
  "scripts/build.py": `"""打包前检查：版本号一致、没有遗留的调试输出。"""
import json
import pathlib
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent


def version_of(path: pathlib.Path) -> str:
    return json.loads(path.read_text(encoding="utf-8"))["version"]


if __name__ == "__main__":
    v = version_of(ROOT / "package.json")
    print(f"版本 {v}")
    sys.exit(0)
`,
};

export function readFile(rel: string): { content: string; readonly: boolean } {
  if (rel.endsWith(".woff2")) throw "BINARY";
  const known = FILES[rel];
  if (known !== undefined) return { content: known, readonly: rel === "LICENSE" };
  const name = rel.split("/").pop() ?? rel;
  return { content: `// ${name}\n// 演示模式的示例内容\n\nexport {};\n`, readonly: false };
}

const LOGO = `<svg xmlns="http://www.w3.org/2000/svg" width="240" height="160" viewBox="0 0 240 160"><defs><linearGradient id="g" x1="0" x2="1" y1="0" y2="1"><stop offset="0" stop-color="#7b84e0"/><stop offset="1" stop-color="#4b55b8"/></linearGradient></defs><rect width="240" height="160" rx="16" fill="url(#g)"/><path d="M60 52h50l12 12h58v52H60z" fill="#fff" opacity=".92"/></svg>`;
export const imageData = () => ({ mime: "image/svg+xml", data: btoa(LOGO), size: LOGO.length, modified: ago(4 * DAY) });

// ---------------------------------------------------------------- 设置、打开方式、账号

// 地址参数可以指定初始外观，例如 ?theme=light、?accent=system、?view=card
const q = new URLSearchParams(location.search);
const qTheme = q.get("theme");
const qView = q.get("view");

export let settings: Settings = {
  markers: [".git", "package.json", "Cargo.toml", "pyproject.toml", "go.mod", "pom.xml", "pubspec.yaml", "*.sln"],
  excludes: ["node_modules", "target", "dist", ".venv", "build"],
  migrationRoot: "D:\\Projects",
  pathTemplate: "{category}\\{name}",
  hashVerify: true,
  theme: qTheme === "light" || qTheme === "system" ? qTheme : "dark",
  viewMode: qView === "card" ? "card" : "table",
  listSort: q.get("sort") === "manual" ? "manual" : "opened:descend",
  projectOrder: [],
  categoryOrder: [],
  tagOrder: [],
  stackOrder: [],
  defaultLauncher: "vscode",
  closeToTray: true,
  globalShortcut: "Ctrl+Alt+Space",
  showHidden: false,
  newProjectRoot: "D:\\work",
    accent: q.get("accent") === "system" ? "system" : "#e8611a",
  glass: true,
};
export const setSettings = (s: Settings) => (settings = s);

export const launchers: Launcher[] = [
  { id: "explorer", name: "资源管理器", program: "explorer.exe", args: "{path}", terminal: false, builtin: true, sort: 0 },
  { id: "terminal", name: "终端", program: "wt.exe", args: "-d {path}", terminal: true, builtin: true, sort: 1 },
  { id: "vscode", name: "VS Code", program: "code", args: "{path}", terminal: false, builtin: true, sort: 2 },
  { id: "cursor", name: "Cursor", program: "cursor", args: "{path}", terminal: false, builtin: false, sort: 3 },
  { id: "webstorm", name: "WebStorm", program: "webstorm64.exe", args: "{path}", terminal: false, builtin: false, sort: 4 },
];

const AVATAR = `data:image/svg+xml;base64,${btoa('<svg xmlns="http://www.w3.org/2000/svg" width="88" height="88"><rect width="88" height="88" fill="#5e6ad2"/><text x="44" y="56" font-size="36" text-anchor="middle" fill="#fff" font-family="Segoe UI, sans-serif">D</text></svg>')}`;

export let github: GitHubAccount = {
  ghInstalled: true,
  loggedIn: true,
  login: "demo-user",
  name: "Demo User",
  id: 1234567,
  avatarUrl: AVATAR,
  htmlUrl: "https://github.com/demo-user",
  noreplyEmail: "1234567+demo-user@users.noreply.github.com",
  gitName: "demo-user",
  gitEmail: "1234567+demo-user@users.noreply.github.com",
  error: null,
};
export const setGithub = (g: GitHubAccount) => (github = g);

const r = (name: string, description: string | null, isPrivate: boolean, agoMs: number, isFork = false): GitHubRepo => ({
  name,
  nameWithOwner: `demo-user/${name}`,
  description,
  isPrivate,
  isFork,
  url: `https://github.com/demo-user/${name}`,
  updatedAt: ago(agoMs),
});
export const repos: GitHubRepo[] = [
  r("project-manager", "本地项目管理器（Tauri 2 + React）", false, 20 * MIN),
  r("shop-admin", "客户 A 运营后台", true, 40 * MIN),
  r("shop-miniapp", "客户 A 小程序", true, 4 * HOUR),
  r("blog", "个人博客（Astro）", false, 2 * DAY),
  r("markdown-lint-cn", "中文 Markdown 排版检查", false, 3 * DAY),
  r("logistics-dashboard", "物流数据看板", true, 11 * DAY),
  r("rust-learning", "Rust 学习笔记和练习", false, 1 * DAY),
  r("dotfiles", null, false, 30 * DAY),
  r("crm-api", "CRM 服务端（Go）", true, 6 * DAY),
  r("awesome-tauri", "Tauri 资源合集", false, 18 * DAY, true),
];

// ---------------------------------------------------------------- 扫描、迁移、后台任务

export const scanCandidates: Candidate[] = [
  { path: "D:\\work\\客户A\\shop-admin", name: "shop-admin", markers: [".git", "package.json"], stacks: ["Node", "Vue"], registered: true },
  { path: "D:\\work\\crm-api", name: "crm-api", markers: [".git", "go.mod"], stacks: ["Go"], registered: false },
  { path: "D:\\work\\ad-landing", name: "ad-landing", markers: ["package.json"], stacks: ["Node", "React"], registered: false },
  { path: "D:\\Projects\\pdf-merger", name: "pdf-merger", markers: [".git", "pyproject.toml"], stacks: ["Python"], registered: false },
  { path: "D:\\Projects\\tiny-http", name: "tiny-http", markers: ["Cargo.toml"], stacks: ["Rust"], registered: false },
  { path: "D:\\Projects\\project-manager", name: "项目管理", markers: [".git", "package.json", "Cargo.toml"], stacks: ["Tauri", "Rust", "React"], registered: true },
];

export const migrations: MigrationRow[] = [
  { id: 4, batchId: "b-0003", kind: "undo", projectId: 13, projectName: "图片压缩实验", src: "D:\\Projects\\实验\\图片压缩实验", dst: "D:\\lab\\image-squash", status: "done", files: 214, bytes: 38_600_000, error: null, undoOf: 3, createdAt: ago(5 * DAY), startedAt: ago(5 * DAY), finishedAt: ago(5 * DAY - 40_000) },
  { id: 3, batchId: "b-0002", kind: "migrate", projectId: 13, projectName: "图片压缩实验", src: "D:\\lab\\image-squash", dst: "D:\\Projects\\实验\\图片压缩实验", status: "undone", files: 214, bytes: 38_600_000, error: null, undoOf: null, createdAt: ago(6 * DAY), startedAt: ago(6 * DAY), finishedAt: ago(6 * DAY - 35_000) },
  { id: 2, batchId: "b-0001", kind: "migrate", projectId: 9, projectName: "leetcode", src: "C:\\Users\\demo\\Desktop\\leetcode", dst: "D:\\learn\\leetcode", status: "done", files: 1_532, bytes: 12_400_000, error: null, undoOf: null, createdAt: ago(20 * DAY), startedAt: ago(20 * DAY), finishedAt: ago(20 * DAY - 90_000) },
  { id: 1, batchId: "b-0001", kind: "migrate", projectId: 16, projectName: "Flutter 记账", src: "C:\\Users\\demo\\Desktop\\ledger-app", dst: "D:\\mobile\\ledger-app", status: "failed", files: 8_204, bytes: 920_000_000, error: "复制时磁盘空间不足，已回滚，原目录未改动", undoOf: null, createdAt: ago(20 * DAY), startedAt: ago(20 * DAY), finishedAt: ago(20 * DAY - 300_000) },
];

export const tasks: BgTask[] = [
  {
    id: 2,
    kind: "release",
    title: "上传 v0.3.1 到 demo-user/project-manager",
    projectId: 5,
    status: "running",
    stage: "uploading",
    detail: "project-manager_0.3.1_x64-setup.exe",
    fileIndex: 1,
    fileCount: 2,
    bytesDone: 2_600_000,
    bytesTotal: 6_400_000,
    allDone: 2_600_000,
    allTotal: 11_200_000,
    speed: 1_350_000,
    url: null,
    error: null,
    startedAt: ago(2 * MIN),
    finishedAt: null,
    key: "release:5",
  },
  {
    id: 1,
    kind: "release",
    title: "上传 v0.3.0 到 demo-user/project-manager",
    projectId: 5,
    status: "done",
    stage: "cleaning",
    detail: "",
    fileIndex: 2,
    fileCount: 2,
    bytesDone: 0,
    bytesTotal: 0,
    allDone: 10_900_000,
    allTotal: 10_900_000,
    speed: 0,
    url: "https://github.com/demo-user/project-manager/releases/tag/v0.3.0",
    error: null,
    startedAt: ago(4 * DAY),
    finishedAt: ago(4 * DAY - 60_000),
    key: "release:5",
  },
];
