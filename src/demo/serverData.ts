// 演示模式：服务器连接与管理的模拟数据、交互式伪 Shell、虚拟 SFTP 文件系统与实时状态波动。
// URL 参数便于 Demo 审查切换状态：
//   ?srv=init    首次使用（未设置主密码）
//   ?srv=locked  已初始化但处于锁定状态（任意密码或 123456 可解锁，写错会报密码错误）
//   ?srv=empty   已解锁但服务器列表为空
//   ?srv=error   模拟加载失败状态
import type {
  HostKeyPrompt,
  RemoteTextFile,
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
  SftpEntry,
  SftpListing,
  SftpTransferProgress,
} from "../api/types";
import { emit } from "./tauri-event";

const params = () => new URLSearchParams(typeof window !== "undefined" ? window.location.search : "");
const mode = () => params().get("srv") ?? "";
const ago = (ms: number) => new Date(Date.now() - ms).toISOString();
const wait = (ms: number) => new Promise((r) => setTimeout(r, ms));

let masterPwd = "123456";
let vault: ServerVaultStatus = {
  initialized: mode() !== "init",
  unlocked: mode() !== "init" && mode() !== "locked",
  idleLockMinutes: 30,
  serverCount: 0,
};

let nextServerId = 10;
const servers: ServerItem[] =
  mode() === "empty"
    ? []
    : [
        {
          id: 1,
          name: "华东生产 API 主节点",
          groupName: "生产集群",
          host: "121.40.88.19",
          port: 22,
          username: "root",
          authKind: "key_embedded",
          keyPath: "",
          hasSecret: true,
          tags: ["核心", "Ubuntu 24.04", "Nginx"],
          notes: "承载主站 API、反向代理与定时备份任务，修改 /etc/nginx/nginx.conf 前请先执行 nginx -t 校验语法",
          createdAt: ago(45 * 86_400_000),
          lastConnectedAt: ago(18 * 60_000),
        },
        {
          id: 2,
          name: "深圳 GPU 推理机（RTX 4090）",
          groupName: "科研计算",
          host: "192.168.31.108",
          port: 2222,
          username: "ubuntu",
          authKind: "key_path",
          keyPath: "C:\\Users\\demo\\.ssh\\workstation_ed25519",
          hasSecret: true,
          tags: ["GPU", "Docker", "内网"],
          notes: "本地局域网推理与微调实验机，容器数据盘挂载在 /data/models",
          createdAt: ago(28 * 86_400_000),
          lastConnectedAt: ago(3 * 3600_000),
        },
        {
          id: 3,
          name: "轻量测试节点（首次指纹演示）",
          groupName: "测试环境",
          host: "47.115.203.64",
          port: 22,
          username: "deploy",
          authKind: "password",
          keyPath: "",
          hasSecret: true,
          tags: ["测试", "Debian 12"],
          notes: "用于发版前冒烟验证；点击连接会触发首次连接主机指纹确认（TOFU）弹窗",
          createdAt: ago(6 * 86_400_000),
          lastConnectedAt: null,
        },
        {
          id: 4,
          name: "香港边缘中转（指纹变更警告演示）",
          groupName: "边缘节点",
          host: "103.85.16.42",
          port: 22022,
          username: "admin",
          authKind: "password",
          keyPath: "",
          hasSecret: true,
          tags: ["警告演示", "Alpine"],
          notes: "演示服务器重装系统后 Host Key 变化时的强警告阻断弹窗",
          createdAt: ago(15 * 86_400_000),
          lastConnectedAt: ago(5 * 86_400_000),
        },
        {
          id: 5,
          name: "办公室 Windows 构建机",
          groupName: "测试环境",
          host: "192.168.31.210",
          port: 22,
          username: "builder",
          authKind: "key_path",
          keyPath: "C:\\Users\\demo\\.ssh\\bastion_tunnel_ed25519",
          hasSecret: false,
          tags: ["Windows", "OpenSSH"],
          notes: "演示 Windows OpenSSH 节点：终端与 SFTP 正常可用，顶部状态条自动降级提示",
          createdAt: ago(12 * 86_400_000),
          lastConnectedAt: ago(2 * 86_400_000),
        },
      ];

// 已信任的主机指纹：id=3 故意缺失以触发首次 TOFU，id=4 故意与当前不符以触发变更强警告
const trustedKeys = new Map<string, { keyType: string; fingerprint: string }>([
  ["121.40.88.19:22", { keyType: "ssh-ed25519", fingerprint: "SHA256:9xKmPqR2vT8wN1zL4cF7hJ0bY5dG3sA6uE8iO2pW1qM" }],
  ["192.168.31.108:2222", { keyType: "ssh-ed25519", fingerprint: "SHA256:4vBnMzX8cK2jH7gF5dS1aP9oI3uY6tR0eW4qL8nM2vB" }],
  ["103.85.16.42:22022", { keyType: "ssh-ed25519", fingerprint: "SHA256:OLD7aB9cD1eF3gH5iJ7kL9mN1oP3qR5sT7uV9wX1yZ3" }],
  ["192.168.31.210:22", { keyType: "ecdsa-sha2-nistp256", fingerprint: "SHA256:2pL8kJ5hG3fD1sA9zX7cV5bN3mQ1wE9rT7yU5iO3pA1" }],
]);

const actualKeys = new Map<string, { keyType: string; fingerprint: string }>([
  ["121.40.88.19:22", { keyType: "ssh-ed25519", fingerprint: "SHA256:9xKmPqR2vT8wN1zL4cF7hJ0bY5dG3sA6uE8iO2pW1qM" }],
  ["192.168.31.108:2222", { keyType: "ssh-ed25519", fingerprint: "SHA256:4vBnMzX8cK2jH7gF5dS1aP9oI3uY6tR0eW4qL8nM2vB" }],
  ["47.115.203.64:22", { keyType: "ssh-ed25519", fingerprint: "SHA256:NEW3kM8pQ2vX9cL5nB7zW1fJ4hT6rY0sD8gA2eU4iO6" }],
  ["103.85.16.42:22022", { keyType: "ssh-ed25519", fingerprint: "SHA256:CHG9zX8cV7bN6mK5jH4gF3dS2aP1oI0uY9tR8eW7qL6" }],
  ["192.168.31.210:22", { keyType: "ecdsa-sha2-nistp256", fingerprint: "SHA256:2pL8kJ5hG3fD1sA9zX7cV5bN3mQ1wE9rT7yU5iO3pA1" }],
]);

let nextSnippetId = 20;
const snippets: ServerSnippet[] = [
  { id: 1, groupName: "系统诊断", name: "查看系统与内核信息", command: "uname -a && cat /etc/os-release | head -n 4", description: "快速确认系统发行版与内核版本", autoEnter: true, sort: 1 },
  { id: 2, groupName: "系统诊断", name: "查看磁盘空间占用", command: "df -hT", description: "列出各分区挂载点与使用率", autoEnter: true, sort: 2 },
  { id: 3, groupName: "系统诊断", name: "查看内存与交换分区", command: "free -h", description: "检查可用内存与缓存占用", autoEnter: true, sort: 3 },
  { id: 4, groupName: "网络与服务", name: "查看监听端口", command: "ss -tulpn", description: "排查端口冲突与服务监听状态", autoEnter: true, sort: 4 },
  { id: 5, groupName: "网络与服务", name: "查看 Nginx 错误日志", command: "tail -n 50 /var/log/nginx/error.log", description: "快速定位网关 502/504 报错", autoEnter: true, sort: 5 },
  { id: 6, groupName: "容器与部署", name: "查看运行中容器（仅填入）", command: "docker ps --format 'table {{.Names}}\\t{{.Status}}\\t{{.Ports}}'", description: "填入命令行后可按需追加过滤条件再执行", autoEnter: false, sort: 6 },
];

// ---------------------------------------------------------------- 虚拟远程文件系统

interface VNode {
  name: string;
  isDir: boolean;
  isSymlink?: boolean;
  mode: number;
  owner: string;
  modifiedAt: string;
  content?: string;
  binarySize?: number;
  children?: Map<string, VNode>;
}

function modeToPerm(isDir: boolean, mode: number, isSymlink = false): string {
  const lead = isSymlink ? "l" : isDir ? "d" : "-";
  const bits = [8, 7, 6, 5, 4, 3, 2, 1, 0];
  const chars = "rwxrwxrwx";
  return lead + bits.map((b, i) => ((mode >> b) & 1 ? chars[i] : "-")).join("");
}

function buildInitialFs(): VNode {
  const dir = (name: string, mode: number, list: VNode[]): VNode => ({
    name,
    isDir: true,
    mode,
    owner: "root",
    modifiedAt: ago(3600_000),
    children: new Map(list.map((n) => [n.name, n])),
  });
  const file = (name: string, mode: number, content: string, ageMs = 7200_000): VNode => ({
    name,
    isDir: false,
    mode,
    owner: "root",
    modifiedAt: ago(ageMs),
    content,
  });
  const bin = (name: string, mode: number, size: number): VNode => ({
    name,
    isDir: false,
    mode,
    owner: "root",
    modifiedAt: ago(2 * 86_400_000),
    binarySize: size,
  });

  return dir("/", 0o755, [
    dir("root", 0o700, [
      file(".bashrc", 0o644, "# ~/.bashrc\nexport LANG=zh_CN.UTF-8\nalias ll='ls -alF'\n"),
      file(".env.prod", 0o600, "APP_ENV=production\nPORT=8080\nLOG_LEVEL=info\n"),
      file("deploy.sh", 0o755, "#!/usr/bin/env bash\nset -euo pipefail\necho '开始拉取最新构建并重启服务...'\nsystemctl reload nginx\n"),
      file("README.md", 0o644, "# 生产节点运维说明\n\n- 服务目录：`/opt/app`\n- 网关配置：`/etc/nginx/nginx.conf`\n- 每日 03:00 执行增量备份。\n"),
      bin("release-v2.4.1.tar.gz", 0o644, 18_420_000),
    ]),
    dir("etc", 0o755, [
      dir("nginx", 0o755, [
        file(
          "nginx.conf",
          0o644,
          "worker_processes auto;\nevents {\n  worker_connections 2048;\n}\nhttp {\n  include       mime.types;\n  default_type  application/octet-stream;\n  sendfile      on;\n  keepalive_timeout 65;\n\n  server {\n    listen 80;\n    server_name api.example.com;\n    location / {\n      proxy_pass http://127.0.0.1:8080;\n    }\n  }\n}\n",
        ),
        dir("conf.d", 0o755, [
          file("api-gateway.conf", 0o644, "upstream backend {\n  server 127.0.0.1:8080 max_fails=3;\n}\n"),
        ]),
      ]),
    ]),
    dir("opt", 0o755, [
      dir("app", 0o755, [
        file("config.yaml", 0o644, "server:\n  host: 0.0.0.0\n  port: 8080\ncache:\n  ttl_seconds: 300\n"),
        file("docker-compose.yml", 0o644, "services:\n  api:\n    image: registry.local/api:2.4.1\n    restart: always\n    ports:\n      - '8080:8080'\n"),
        bin("app-server.bin", 0o755, 24_600_000),
      ]),
    ]),
    dir("var", 0o755, [
      dir("log", 0o755, [
        dir("nginx", 0o755, [
          file("access.log", 0o644, "121.40.88.19 - [26/Nov/2026:16:30:11 +0800] \"GET /health HTTP/1.1\" 200 15\n"),
          file("error.log", 0o644, "2026/11/26 16:12:04 [warn] 1042#0: *91 upstream response is buffered to a temporary file\n"),
        ]),
      ]),
    ]),
  ]);
}

interface MockSession {
  sessionId: string;
  serverId: number;
  osHint: "linux" | "windows";
  cwd: string;
  inputBuf: string;
  fs: VNode;
  cpuBase: number;
  memUsedGb: number;
  connectedAt: number;
}

const sessions = new Map<string, MockSession>();
let nextSessionSeq = 1;

function normPath(p: string): string {
  const parts = p.replace(/\\/g, "/").split("/").filter(Boolean);
  const stack: string[] = [];
  for (const part of parts) {
    if (part === ".") continue;
    if (part === "..") stack.pop();
    else stack.push(part);
  }
  return "/" + stack.join("/");
}

function resolveNode(root: VNode, p: string): { node: VNode; parent: VNode | null; name: string } | null {
  const np = normPath(p);
  if (np === "/") return { node: root, parent: null, name: "/" };
  const parts = np.slice(1).split("/");
  let cur = root;
  let parent: VNode | null = null;
  for (const part of parts) {
    if (!cur.isDir || !cur.children) return null;
    const next = cur.children.get(part);
    if (!next) return null;
    parent = cur;
    cur = next;
  }
  return { node: cur, parent, name: parts[parts.length - 1] };
}

function parentAndName(p: string): { parentPath: string; name: string } {
  const np = normPath(p);
  const i = np.lastIndexOf("/");
  return { parentPath: i <= 0 ? "/" : np.slice(0, i), name: np.slice(i + 1) };
}

function promptText(s: MockSession, srv: ServerItem): string {
  if (s.osHint === "windows") return `\r\nPS C:\\Users\\${srv.username}> `;
  const hostShort = srv.host.replace(/\./g, "-");
  const dirLabel = s.cwd === "/root" ? "~" : s.cwd;
  return `\r\n\x1b[38;5;209m${srv.username}@${hostShort}\x1b[0m:\x1b[38;5;110m${dirLabel}\x1b[0m# `;
}

function emitTerm(sessionId: string, data: string) {
  emit("server-term-data", { sessionId, data });
}

function runMockCommand(s: MockSession, srv: ServerItem, raw: string) {
  const cmd = raw.trim();
  if (!cmd) {
    emitTerm(s.sessionId, promptText(s, srv));
    return;
  }
  const [bin, ...args] = cmd.split(/\s+/);
  let out = "";
  if (bin === "clear") {
    emitTerm(s.sessionId, "\x1b[2J\x1b[H" + promptText(s, srv));
    return;
  } else if (bin === "help") {
    out =
      "演示终端支持交互命令：ls、cd <目录>、pwd、cat <文件>、uname -a、df -hT、free -h、ss -tulpn、docker ps、tail、htop、clear\r\n" +
      "提示：也可以点击右侧快捷命令一键发送，或在左侧 SFTP 面板双击文件用内置编辑器修改。";
  } else if (bin === "pwd") {
    out = s.osHint === "windows" ? `C:\\Users\\${srv.username}` : s.cwd;
  } else if (bin === "ls" || bin === "ll") {
    const target = args.find((x) => !x.startsWith("-")) ?? s.cwd;
    const abs = target.startsWith("/") ? normPath(target) : normPath(`${s.cwd}/${target}`);
    const found = resolveNode(s.fs, abs);
    if (!found || !found.node.isDir || !found.node.children) {
      out = `ls: 无法访问 '${target}': 没有那个文件或目录`;
    } else {
      const showAll = cmd.includes("-a") || bin === "ll";
      const rows = [...found.node.children.values()]
        .filter((n) => showAll || !n.name.startsWith("."))
        .map((n) => {
          const perm = modeToPerm(n.isDir, n.mode, n.isSymlink);
          const sz = n.isDir ? 4096 : (n.binarySize ?? (n.content?.length ?? 0));
          const label = n.isDir ? `\x1b[38;5;110m${n.name}/\x1b[0m` : n.mode & 0o111 ? `\x1b[38;5;114m${n.name}\x1b[0m` : n.name;
          return `${perm}  1 ${n.owner} ${n.owner} ${String(sz).padStart(9)} 11月 26 16:40 ${label}`;
        });
      out = rows.join("\r\n");
    }
  } else if (bin === "cd") {
    const target = args[0] ?? "/root";
    const abs = target === "~" ? "/root" : target.startsWith("/") ? normPath(target) : normPath(`${s.cwd}/${target}`);
    const found = resolveNode(s.fs, abs);
    if (found && found.node.isDir) s.cwd = abs;
    else out = `bash: cd: ${target}: 没有那个文件或目录`;
  } else if (bin === "cat" || bin === "tail") {
    const target = args.filter((x) => !x.startsWith("-") && !/^\d+$/.test(x)).pop();
    if (!target) out = `${bin}: 缺少文件路径`;
    else {
      const abs = target.startsWith("/") ? normPath(target) : normPath(`${s.cwd}/${target}`);
      const found = resolveNode(s.fs, abs);
      if (!found || found.node.isDir) out = `${bin}: ${target}: 没有那个文件或是一个目录`;
      else if (found.node.binarySize !== undefined) out = `${bin}: ${target}: 二进制文件（已略过输出）`;
      else out = (found.node.content ?? "").replace(/\r?\n/g, "\r\n");
    }
  } else if (bin === "uname") {
    out =
      "Linux prod-east-01 6.8.0-49-generic #49-Ubuntu SMP PREEMPT_DYNAMIC x86_64 GNU/Linux\r\nPRETTY_NAME=\"Ubuntu 24.04.1 LTS\"";
  } else if (bin === "df") {
    out =
      "文件系统        类型      容量  已用  可用 已用% 挂载点\r\n/dev/vda2       ext4       98G   43G   51G   46% /\r\n/dev/vdb1       xfs       400G  168G  232G   42% /data";
  } else if (bin === "free") {
    out =
      "               total        used        free      shared  buff/cache   available\r\nMem:            15Gi       6.4Gi       3.2Gi       248Mi       5.9Gi       8.7Gi\r\nSwap:          4.0Gi       128Mi       3.9Gi";
  } else if (bin === "ss") {
    out =
      "Netid State  Recv-Q Send-Q Local Address:Port  Process\r\ntcp   LISTEN 0      511    0.0.0.0:80          users:((\"nginx\",pid=1042))\r\ntcp   LISTEN 0      128    0.0.0.0:22          users:((\"sshd\",pid=811))\r\ntcp   LISTEN 0      4096   127.0.0.1:8080      users:((\"api-server\",pid=2190))";
  } else if (bin === "docker") {
    out =
      "NAMES               STATUS              PORTS\r\napi-gateway         Up 14 days          0.0.0.0:8080->8080/tcp\r\nredis-cache         Up 14 days          127.0.0.1:6379->6379/tcp";
  } else if (bin === "htop" || bin === "top") {
    out =
      "\x1b[38;5;114mCPU [||||||||||||||                31.4%]\x1b[0m   Load average: 0.42 0.38 0.35\r\n" +
      "\x1b[38;5;215mMem [|||||||||||||||||             6.4G/16.0G]\x1b[0m   Tasks: 128, 2 running\r\n" +
      "  PID USER      CPU%  MEM%  COMMAND\r\n 2190 root      12.4   8.1  /opt/app/app-server.bin\r\n 1042 www-data   3.1   1.4  nginx: worker process\r\n（演示模式单帧快照；接入真实 SSH 后端后支持完整交互式全屏刷新）";
  } else if (bin === "nginx" && args.includes("-t")) {
    out = "nginx: the configuration file /etc/nginx/nginx.conf syntax is ok\r\nnginx: configuration file /etc/nginx/nginx.conf test is successful";
  } else {
    out = `[演示终端] 已收到命令：${cmd}\r\n输出正常完成（退出码 0）。输入 help 查看内置交互命令。`;
  }
  emitTerm(s.sessionId, (out ? `\r\n${out}` : "") + promptText(s, srv));
}

// ---------------------------------------------------------------- 导出模拟命令

export function vaultStatus(): ServerVaultStatus {
  vault.serverCount = servers.length;
  return { ...vault };
}

export async function vaultInit(password: string, idleLockMinutes: number): Promise<ServerVaultStatus> {
  await wait(160);
  if (password.length < 4) throw "主密码至少需要 4 位字符";
  masterPwd = password;
  vault = { initialized: true, unlocked: true, idleLockMinutes, serverCount: servers.length };
  return { ...vault };
}

export async function vaultUnlock(password: string): Promise<ServerVaultStatus> {
  await wait(180);
  if (!password) throw "请输入主密码";
  if (password !== masterPwd) throw "主密码不正确（演示默认主密码为 123456）";
  vault.unlocked = true;
  vault.serverCount = servers.length;
  return { ...vault };
}

export async function vaultLock(): Promise<ServerVaultStatus> {
  vault.unlocked = false;
  for (const sid of [...sessions.keys()]) {
    sessions.delete(sid);
    emit("server-session-status", { sessionId: sid, state: "disconnected", reason: "保险库已锁定" });
  }
  return vaultStatus();
}

export async function vaultSetIdle(idleLockMinutes: number): Promise<ServerVaultStatus> {
  vault.idleLockMinutes = idleLockMinutes;
  return vaultStatus();
}

export async function vaultChangePassword(oldPwd: string, newPwd: string): Promise<void> {
  await wait(180);
  if (oldPwd !== masterPwd) throw "当前主密码不正确（演示默认 123456）";
  if (newPwd.length < 4) throw "新主密码至少需要 4 位字符";
  masterPwd = newPwd;
}

export async function vaultReset(): Promise<ServerVaultStatus> {
  await wait(200);
  for (const s of servers) s.hasSecret = false;
  for (const sid of [...sessions.keys()]) sessions.delete(sid);
  vault = { initialized: false, unlocked: false, idleLockMinutes: 30, serverCount: servers.length };
  return vaultStatus();
}

export async function listServers(): Promise<ServerItem[]> {
  if (mode() === "error") throw "无法读取本地服务器配置表（演示错误状态）";
  return structuredClone(servers);
}

export async function saveServer(req: ServerSaveReq): Promise<ServerItem> {
  await wait(100);
  if (!req.name.trim() || !req.host.trim() || !req.username.trim()) throw "请填写服务器名称、主机地址和用户名";
  const hasNewSecret = Boolean(req.password || req.keyContent || req.passphrase);
  if (req.id) {
    const idx = servers.findIndex((s) => s.id === req.id);
    if (idx < 0) throw "服务器不存在";
    const old = servers[idx];
    const updated: ServerItem = {
      ...old,
      name: req.name.trim(),
      groupName: req.groupName.trim(),
      host: req.host.trim(),
      port: req.port || 22,
      username: req.username.trim(),
      authKind: req.authKind,
      keyPath: req.authKind === "key_path" ? (req.keyPath?.trim() ?? "") : "",
      hasSecret: hasNewSecret ? true : req.keepSecret ? old.hasSecret : false,
      tags: req.tags,
      notes: req.notes,
    };
    servers[idx] = updated;
    return structuredClone(updated);
  }
  const item: ServerItem = {
    id: nextServerId++,
    name: req.name.trim(),
    groupName: req.groupName.trim(),
    host: req.host.trim(),
    port: req.port || 22,
    username: req.username.trim(),
    authKind: req.authKind,
    keyPath: req.authKind === "key_path" ? (req.keyPath?.trim() ?? "") : "",
    hasSecret: hasNewSecret,
    tags: req.tags,
    notes: req.notes,
    createdAt: new Date().toISOString(),
    lastConnectedAt: null,
  };
  servers.unshift(item);
  const hp = `${item.host}:${item.port}`;
  if (!actualKeys.has(hp)) {
    actualKeys.set(hp, { keyType: "ssh-ed25519", fingerprint: "SHA256:DEMO1a2b3c4d5e6f7g8h9i0jKlMnOpQrStUvWxYz12" });
  }
  return structuredClone(item);
}

export async function deleteServer(id: number): Promise<void> {
  const idx = servers.findIndex((s) => s.id === id);
  if (idx >= 0) servers.splice(idx, 1);
}

export async function testServer(id: number): Promise<ServerTestResult> {
  await wait(420);
  const srv = servers.find((s) => s.id === id);
  if (!srv) throw "服务器不存在";
  if (srv.host.startsWith("103.85.")) {
    return { ok: false, latencyMs: 148, banner: "SSH-2.0-OpenSSH_9.6", error: "主机指纹已变更，请在连接时核实服务器指纹" };
  }
  return {
    ok: true,
    latencyMs: srv.host.startsWith("192.168.") ? 4 : 26,
    banner: srv.id === 5 ? "SSH-2.0-OpenSSH_for_Windows_9.5" : "SSH-2.0-OpenSSH_9.6p1 Ubuntu-3ubuntu13",
    error: null,
  };
}

export async function connectServer(id: number, _cols: number, _rows: number, acceptFingerprint?: string | null): Promise<ServerConnectResult> {
  await wait(320);
  const srv = servers.find((s) => s.id === id);
  if (!srv) throw "服务器不存在";
  const hostPort = `${srv.host}:${srv.port}`;
  const actual = actualKeys.get(hostPort) ?? {
    keyType: "ssh-ed25519",
    fingerprint: "SHA256:DEMO1a2b3c4d5e6f7g8h9i0jKlMnOpQrStUvWxYz12",
  };
  const trusted = trustedKeys.get(hostPort);

  if (acceptFingerprint && acceptFingerprint === actual.fingerprint) {
    trustedKeys.set(hostPort, actual);
  } else if (!trusted) {
    const prompt: HostKeyPrompt = {
      hostPort,
      keyType: actual.keyType,
      fingerprint: actual.fingerprint,
      kind: "new",
      previousFingerprint: null,
    };
    return { status: "host_key", prompt };
  } else if (trusted.fingerprint !== actual.fingerprint) {
    const prompt: HostKeyPrompt = {
      hostPort,
      keyType: actual.keyType,
      fingerprint: actual.fingerprint,
      kind: "changed",
      previousFingerprint: trusted.fingerprint,
    };
    return { status: "host_key", prompt };
  }

  const sessionId = `srv-sess-${nextSessionSeq++}`;
  const osHint: "linux" | "windows" = srv.id === 5 ? "windows" : "linux";
  const session: MockSession = {
    sessionId,
    serverId: srv.id,
    osHint,
    cwd: osHint === "windows" ? "/" : "/root",
    inputBuf: "",
    fs: buildInitialFs(),
    cpuBase: srv.id === 2 ? 48 : 22,
    memUsedGb: srv.id === 2 ? 19.4 : 6.4,
    connectedAt: Date.now(),
  };
  sessions.set(sessionId, session);
  srv.lastConnectedAt = new Date().toISOString();

  setTimeout(() => {
    const banner =
      osHint === "windows"
        ? `Microsoft Windows [Version 10.0.22631] (演示交互终端)\r\n已连接到 ${srv.name} (${srv.host}:${srv.port})\r\n输入 help 查看可用演示命令。`
        : `\x1b[1mWelcome to Ubuntu 24.04.1 LTS (GNU/Linux 6.8.0-49-generic x86_64)\x1b[0m\r\n` +
          ` * 已安全连接到 \x1b[38;5;209m${srv.name}\x1b[0m (${srv.username}@${srv.host}:${srv.port})\r\n` +
          ` * 上次登录：2026-11-26 16:20:08，输入 \x1b[38;5;114mhelp\x1b[0m 查看演示交互命令。`;
    emitTerm(sessionId, banner + promptText(session, srv));
  }, 80);

  return { status: "connected", sessionId, initialCwd: session.cwd, osHint };
}

export async function disconnectServer(sessionId: string): Promise<void> {
  sessions.delete(sessionId);
}

export async function termWrite(sessionId: string, data: string): Promise<void> {
  const s = sessions.get(sessionId);
  if (!s) return;
  const srv = servers.find((x) => x.id === s.serverId);
  if (!srv) return;
  for (const ch of data) {
    if (ch === "\r" || ch === "\n") {
      const line = s.inputBuf;
      s.inputBuf = "";
      runMockCommand(s, srv, line);
    } else if (ch === "\x7f" || ch === "\b") {
      if (s.inputBuf.length > 0) {
        s.inputBuf = s.inputBuf.slice(0, -1);
        emitTerm(sessionId, "\b \b");
      }
    } else if (ch === "\x03") {
      s.inputBuf = "";
      emitTerm(sessionId, "^C" + promptText(s, srv));
    } else if (ch >= " " || ch === "\t") {
      s.inputBuf += ch;
      emitTerm(sessionId, ch);
    }
  }
}

export async function sftpList(sessionId: string, path: string, showHidden: boolean): Promise<SftpListing> {
  await wait(80);
  const s = sessions.get(sessionId);
  if (!s) throw "会话已断开";
  const np = normPath(path || "/");
  const found = resolveNode(s.fs, np);
  if (!found || !found.node.isDir || !found.node.children) throw `目录不存在：${np}`;
  const entries: SftpEntry[] = [...found.node.children.values()]
    .filter((n) => showHidden || !n.name.startsWith("."))
    .map((n) => ({
      name: n.name,
      path: np === "/" ? `/${n.name}` : `${np}/${n.name}`,
      isDir: n.isDir,
      isSymlink: Boolean(n.isSymlink),
      size: n.isDir ? 0 : (n.binarySize ?? new TextEncoder().encode(n.content ?? "").length),
      mode: n.mode,
      permText: modeToPerm(n.isDir, n.mode, n.isSymlink),
      owner: n.owner,
      modifiedAt: n.modifiedAt,
    }))
    .sort((a, b) => Number(b.isDir) - Number(a.isDir) || a.name.localeCompare(b.name));
  return { cwd: np, entries };
}

export async function sftpMkdir(sessionId: string, dirPath: string): Promise<void> {
  const s = sessions.get(sessionId);
  if (!s) throw "会话已断开";
  const { parentPath, name } = parentAndName(dirPath);
  if (!name) throw "文件夹名称不能为空";
  const parent = resolveNode(s.fs, parentPath);
  if (!parent?.node.children) throw "上级目录不存在";
  if (parent.node.children.has(name)) throw `已存在同名项：${name}`;
  parent.node.children.set(name, { name, isDir: true, mode: 0o755, owner: "root", modifiedAt: new Date().toISOString(), children: new Map() });
}

export async function sftpCreateFile(sessionId: string, filePath: string): Promise<void> {
  const s = sessions.get(sessionId);
  if (!s) throw "会话已断开";
  const { parentPath, name } = parentAndName(filePath);
  if (!name) throw "文件名不能为空";
  const parent = resolveNode(s.fs, parentPath);
  if (!parent?.node.children) throw "上级目录不存在";
  if (parent.node.children.has(name)) throw `已存在同名项：${name}`;
  parent.node.children.set(name, { name, isDir: false, mode: 0o644, owner: "root", modifiedAt: new Date().toISOString(), content: "" });
}

export async function sftpRename(sessionId: string, oldPath: string, newPath: string): Promise<void> {
  const s = sessions.get(sessionId);
  if (!s) throw "会话已断开";
  const oldResolved = resolveNode(s.fs, oldPath);
  if (!oldResolved || !oldResolved.parent?.children) throw "原文件不存在";
  const { parentPath, name } = parentAndName(newPath);
  const dstParent = resolveNode(s.fs, parentPath);
  if (!dstParent?.node.children) throw "目标目录不存在";
  if (dstParent.node.children.has(name)) throw `目标名称已存在：${name}`;
  oldResolved.parent.children.delete(oldResolved.name);
  oldResolved.node.name = name;
  oldResolved.node.modifiedAt = new Date().toISOString();
  dstParent.node.children.set(name, oldResolved.node);
}

export async function sftpDelete(sessionId: string, path: string): Promise<void> {
  const s = sessions.get(sessionId);
  if (!s) throw "会话已断开";
  const found = resolveNode(s.fs, path);
  if (!found || !found.parent?.children) throw "目标不存在";
  found.parent.children.delete(found.name);
}

export async function sftpChmod(sessionId: string, path: string, modeVal: number): Promise<void> {
  const s = sessions.get(sessionId);
  if (!s) throw "会话已断开";
  const found = resolveNode(s.fs, path);
  if (!found) throw "目标不存在";
  found.node.mode = modeVal & 0o777;
  found.node.modifiedAt = new Date().toISOString();
}

export async function sftpUpload(
  sessionId: string,
  localPaths: string[],
  remoteDir: string,
  onProgress: (p: SftpTransferProgress) => void,
): Promise<string> {
  const s = sessions.get(sessionId);
  if (!s) throw "会话已断开";
  const tid = `up-${Date.now()}`;
  const parent = resolveNode(s.fs, remoteDir);
  if (!parent?.node.children) throw "远程目录不存在";
  for (const lp of localPaths) {
    const fileName = lp.split(/[/\\]/).pop() || "upload.txt";
    const total = 1_240_000;
    for (const ratio of [0.25, 0.62, 1]) {
      onProgress({ transferId: tid, direction: "upload", fileName, bytesDone: Math.round(total * ratio), bytesTotal: total, done: ratio === 1, error: null });
      await wait(140);
    }
    parent.node.children.set(fileName, {
      name: fileName,
      isDir: false,
      mode: 0o644,
      owner: "root",
      modifiedAt: new Date().toISOString(),
      content: `# 演示上传文件：${fileName}\n上传时间：${new Date().toLocaleString("zh-CN")}\n`,
    });
  }
  return tid;
}

export async function sftpDownload(
  sessionId: string,
  remotePath: string,
  _localDir: string,
  onProgress: (p: SftpTransferProgress) => void,
): Promise<string> {
  const s = sessions.get(sessionId);
  if (!s) throw "会话已断开";
  const found = resolveNode(s.fs, remotePath);
  if (!found || found.node.isDir) throw "只能下载文件";
  const tid = `down-${Date.now()}`;
  const total = Math.max(4096, found.node.binarySize ?? (found.node.content?.length ?? 0));
  for (const ratio of [0.3, 0.72, 1]) {
    onProgress({ transferId: tid, direction: "download", fileName: found.name, bytesDone: Math.round(total * ratio), bytesTotal: total, done: ratio === 1, error: null });
    await wait(130);
  }
  return tid;
}

export async function sftpReadText(sessionId: string, path: string): Promise<RemoteTextFile> {
  await wait(80);
  const s = sessions.get(sessionId);
  if (!s) throw "会话已断开";
  const found = resolveNode(s.fs, path);
  if (!found || found.node.isDir) throw "文件不存在";
  if (found.node.binarySize !== undefined) {
    throw "BINARY_OR_TOO_LARGE:该文件为二进制文件或超过 5 MB 上限，无法在内置编辑器中打开，请先下载到本地查看。";
  }
  const content = found.node.content ?? "";
  return { path: normPath(path), content, size: new TextEncoder().encode(content).length, encoding: "utf-8", readonly: false };
}

export async function sftpWriteText(sessionId: string, path: string, content: string): Promise<{ size: number }> {
  await wait(90);
  const s = sessions.get(sessionId);
  if (!s) throw "会话已断开";
  const found = resolveNode(s.fs, path);
  if (!found || found.node.isDir) throw "文件不存在";
  found.node.content = content;
  found.node.modifiedAt = new Date().toISOString();
  return { size: new TextEncoder().encode(content).length };
}

export async function monitorPoll(sessionId: string): Promise<ServerMetrics> {
  const s = sessions.get(sessionId);
  if (!s) throw "会话已断开";
  if (s.osHint === "windows") {
    return {
      supported: false,
      reason: "Windows OpenSSH 节点暂不支持 Linux /proc 状态采集，终端与 SFTP 正常可用",
      osName: "Windows Server / OpenSSH",
      uptimeSec: null,
      cpuPercent: 0,
      loadAvg: null,
      memUsedBytes: 0,
      memTotalBytes: 0,
      diskUsedBytes: 0,
      diskTotalBytes: 0,
      diskMount: "C:",
      sampledAt: new Date().toISOString(),
    };
  }
  const wave = Math.sin(Date.now() / 4200) * 6 + (Math.random() - 0.5) * 4;
  const cpu = Math.max(4, Math.min(96, Math.round((s.cpuBase + wave) * 10) / 10));
  const memTotal = (s.serverId === 2 ? 64 : 16) * 1024 ** 3;
  const memUsed = Math.round((s.memUsedGb + (Math.random() - 0.5) * 0.25) * 1024 ** 3);
  const diskTotal = 98 * 1024 ** 3;
  const diskUsed = 43.2 * 1024 ** 3;
  return {
    supported: true,
    reason: null,
    osName: s.serverId === 2 ? "Ubuntu 22.04 · CUDA 12.6" : "Ubuntu 24.04.1 LTS",
    uptimeSec: 14 * 86400 + 7 * 3600 + Math.floor((Date.now() - s.connectedAt) / 1000),
    cpuPercent: cpu,
    loadAvg: [Number((cpu / 35).toFixed(2)), 0.58, 0.49],
    memUsedBytes: memUsed,
    memTotalBytes: memTotal,
    diskUsedBytes: diskUsed,
    diskTotalBytes: diskTotal,
    diskMount: "/",
    sampledAt: new Date().toISOString(),
  };
}

export async function listSnippets(): Promise<ServerSnippet[]> {
  return structuredClone(snippets);
}

export async function saveSnippet(req: ServerSnippetSaveReq): Promise<ServerSnippet> {
  if (!req.name.trim() || !req.command.trim()) throw "请填写命令名称和命令内容";
  if (req.id) {
    const idx = snippets.findIndex((x) => x.id === req.id);
    if (idx < 0) throw "快捷命令不存在";
    snippets[idx] = {
      ...snippets[idx],
      name: req.name.trim(),
      groupName: req.groupName.trim() || "常用",
      command: req.command,
      description: req.description.trim(),
      autoEnter: req.autoEnter,
    };
    return structuredClone(snippets[idx]);
  }
  const item: ServerSnippet = {
    id: nextSnippetId++,
    groupName: req.groupName.trim() || "常用",
    name: req.name.trim(),
    command: req.command,
    description: req.description.trim(),
    autoEnter: req.autoEnter,
    sort: snippets.length + 1,
  };
  snippets.push(item);
  return structuredClone(item);
}

export async function deleteSnippet(id: number): Promise<void> {
  const idx = snippets.findIndex((x) => x.id === id);
  if (idx >= 0) snippets.splice(idx, 1);
}

let nextTunnelId = 30;
const tunnels: ServerTunnel[] = [
  {
    id: 1,
    serverId: 1,
    name: "API 网关 / 后台服务",
    localPort: 8080,
    remoteHost: "127.0.0.1",
    remotePort: 8080,
    openInBrowser: true,
    createdAt: ago(86_400_000),
    active: false,
    boundPort: null,
    activeConns: 0,
    lastError: null,
  },
  {
    id: 2,
    serverId: 2,
    name: "Jupyter Lab 实验面板",
    localPort: 8888,
    remoteHost: "127.0.0.1",
    remotePort: 8888,
    openInBrowser: true,
    createdAt: ago(86_400_000),
    active: false,
    boundPort: null,
    activeConns: 0,
    lastError: null,
  },
];

export async function listTunnels(serverId: number): Promise<ServerTunnel[]> {
  return structuredClone(tunnels.filter((t) => t.serverId === serverId));
}

export async function saveTunnel(req: ServerTunnelSaveReq): Promise<ServerTunnel> {
  if (!req.name.trim() || !req.remotePort) throw "请填写隧道名称和远程端口";
  if (req.id) {
    const idx = tunnels.findIndex((t) => t.id === req.id);
    if (idx < 0) throw "隧道不存在";
    tunnels[idx] = {
      ...tunnels[idx],
      name: req.name.trim(),
      localPort: req.localPort,
      remoteHost: req.remoteHost.trim() || "127.0.0.1",
      remotePort: req.remotePort,
      openInBrowser: req.openInBrowser,
    };
    return structuredClone(tunnels[idx]);
  }
  const item: ServerTunnel = {
    id: nextTunnelId++,
    serverId: req.serverId,
    name: req.name.trim(),
    localPort: req.localPort,
    remoteHost: req.remoteHost.trim() || "127.0.0.1",
    remotePort: req.remotePort,
    openInBrowser: req.openInBrowser,
    createdAt: new Date().toISOString(),
    active: false,
    boundPort: null,
    activeConns: 0,
    lastError: null,
  };
  tunnels.push(item);
  return structuredClone(item);
}

export async function deleteTunnel(id: number): Promise<void> {
  const idx = tunnels.findIndex((t) => t.id === id);
  if (idx >= 0) tunnels.splice(idx, 1);
}

export async function startTunnel(_sessionId: string, tunnelId: number): Promise<ServerTunnel> {
  const item = tunnels.find((t) => t.id === tunnelId);
  if (!item) throw "隧道不存在";
  item.active = true;
  item.boundPort = item.localPort || 18080;
  item.lastError = null;
  return structuredClone(item);
}

export async function stopTunnel(tunnelId: number): Promise<void> {
  const item = tunnels.find((t) => t.id === tunnelId);
  if (item) {
    item.active = false;
    item.boundPort = null;
    item.activeConns = 0;
  }
}
