// 演示模式的“运行环境”数据：照着一台真实开发机的情况编的（两个 Python 互相打架、Rust 不在 PATH 里、
// Visual Studio 带进来一大批安卓组件），路径换成了 demo 用户。修复、卸载、清理都只改内存里的数据。
// 地址参数 ?env=empty（新电脑，什么都没装）、?env=error（扫描失败）、?env=slow（扫描要等几秒）。
import type {
  EnvBackup,
  EnvCleanResult,
  EnvCommand,
  EnvFixPreview,
  EnvInstall,
  EnvIssue,
  EnvPathEntry,
  EnvProjectClean,
  EnvProjectUse,
  EnvScan,
  EnvSize,
  EnvStale,
  EnvTestDir,
} from "../api/types";

const MB = 1_000_000;
const GB = 1_000_000_000;
const U = "C:\\Users\\demo";
const LOCAL = `${U}\\AppData\\Local`;
const PY311 = `${LOCAL}\\Programs\\Python\\Python311`;
const PYBIN = `${LOCAL}\\Python\\bin`;
const APPS = `${LOCAL}\\Microsoft\\WindowsApps`;
const DEAD = "C:\\Program Files\\Java\\jdk-17\\bin";
const CARGO = `${U}\\.cargo\\bin`;

const mode = new URLSearchParams(location.search).get("env");
const wait = (ms: number) => new Promise((r) => setTimeout(r, ms));
const clone = <T>(v: T): T => structuredClone(v);

// ---------------------------------------------------------------- 已安装

const INSTALLS: EnvInstall[] = [
  {
    id: "py311", kind: "python", name: "Python 3.11.9", version: "3.11.9", path: PY311, source: "官方安装包", bytes: 148 * MB, count: null,
    defaultFor: ["python", "pip"],
    description: "Python 解释器，用来运行 .py 脚本和 pip 装的包。",
    advice: "check", adviceText: "有 2 个项目的 .venv 是用它建的。要删的话，先在这些项目里用新版本重建 .venv。",
    usedBy: [{ projectId: 7, via: ".venv（基于 3.11）" }, { projectId: 4, via: ".venv（基于 3.11）" }],
    uninstall: { kind: "uninstaller", label: "用系统卸载程序", needsAdmin: false }, setDefaultFix: "py-311",
  },
  {
    id: "py314", kind: "python", name: "Python 3.14.6", version: "3.14.6", path: `${LOCAL}\\Python\\pythoncore-3.14-64`, source: "Python 安装管理器", bytes: 112 * MB, count: null,
    defaultFor: ["py", "pymanager"],
    description: "Python 解释器，由官方的 Python 安装管理器安装和管理。",
    advice: "check", adviceText: "leetcode 指定要用 3.14。",
    usedBy: [{ projectId: 9, via: ".python-version：3.14" }],
    uninstall: { kind: "pymanager", label: "用 Python 安装管理器卸载", needsAdmin: false }, setDefaultFix: "py-314",
  },
  {
    id: "pylauncher", kind: "python", name: "Python 启动器（旧版）", version: "3.11.9", path: "C:\\WINDOWS\\py.exe", source: "随 Python 3.11 安装包", bytes: 1.1 * MB, count: null,
    defaultFor: ["py"],
    description: "旧版的 py 命令：按版本号挑一个 Python 来运行。它不认识 py list、py install 这些新命令。",
    advice: "safe", adviceText: "Python 安装管理器自带新版 py 命令。删掉旧的以后，py 由安装管理器接管，现有的 Python 都还能用。",
    usedBy: [], uninstall: { kind: "uninstaller", label: "用系统卸载程序", needsAdmin: true }, setDefaultFix: null,
  },
  {
    id: "pymanager", kind: "python", name: "Python 安装管理器 26.4", version: "26.4", path: `${APPS}\\pymanager.exe`, source: "应用商店", bytes: 6.4 * MB, count: null,
    defaultFor: ["pymanager"],
    description: "官方的 Python 版本管理工具，可以安装、卸载、切换 Python 版本。",
    advice: "keep", adviceText: "Python 3.14 归它管。卸载它不会删掉 Python，但 py、python 这些命令会失效。",
    usedBy: [], uninstall: { kind: "uninstaller", label: "用系统卸载程序", needsAdmin: false }, setDefaultFix: null,
  },
  {
    id: "node24", kind: "node", name: "Node.js 24.18.0", version: "24.18.0", path: "C:\\Program Files\\nodejs", source: "官方安装包", bytes: 96 * MB, count: null,
    defaultFor: ["node", "npm", "npx"],
    description: "JavaScript 运行环境，前端项目、Electron、Vite 这些都靠它。",
    advice: "keep", adviceText: "7 个项目在用。",
    usedBy: [
      { projectId: 5, via: "package.json" },
      { projectId: 1, via: "package.json 的 engines：>=20" },
      { projectId: 2, via: "package.json" },
      { projectId: 3, via: ".nvmrc：22（没装 22，会用 24）" },
      { projectId: 6, via: "package.json" },
      { projectId: 10, via: "package.json" },
      { projectId: 12, via: "package.json" },
    ],
    uninstall: { kind: "uninstaller", label: "用系统卸载程序", needsAdmin: true }, setDefaultFix: null,
  },
  {
    id: "node-hermes", kind: "node", name: "Node.js 22.12.0（hermes 自带）", version: "22.12.0", path: `${LOCAL}\\hermes\\node`, source: "随 hermes 附带", bytes: 88 * MB, count: null,
    defaultFor: [],
    description: "hermes 这个程序自己带的一份 Node.js，给它内部用。",
    advice: "keep", adviceText: "是 hermes 的一部分，要删就卸载 hermes。它在 PATH 里排在系统的 Node 后面，不影响你敲 node。",
    usedBy: [], uninstall: null, setDefaultFix: null,
  },
  {
    id: "jbr", kind: "java", name: "Java 21（Android Studio 自带）", version: "21.0.8", path: "D:\\Android\\Android Studio\\jbr", source: "随 Android Studio 附带", bytes: 410 * MB, count: null,
    defaultFor: [],
    description: "Android Studio 自带的 Java，给它自己和安卓项目的编译工具 Gradle 用。",
    advice: "keep", adviceText: "是 Android Studio 的一部分。终端里敲 java 找不到是正常的，它没有加进 PATH。",
    usedBy: [{ projectId: 16, via: "android 目录（Gradle）" }], uninstall: null, setDefaultFix: null,
  },
  {
    id: "go", kind: "go", name: "Go 1.25.3", version: "1.25.3", path: "C:\\Program Files\\Go", source: "官方安装包", bytes: 262 * MB, count: null,
    defaultFor: ["go"],
    description: "Go 语言的编译器和工具。",
    advice: "check", adviceText: "2 个项目在用，都是暂停或学习用的项目。",
    usedBy: [{ projectId: 9, via: "go.mod：go 1.22" }, { projectId: 13, via: "go.mod：go 1.24" }],
    uninstall: { kind: "uninstaller", label: "用系统卸载程序", needsAdmin: true }, setDefaultFix: null,
  },
  {
    id: "rust", kind: "rust", name: "Rust 1.99.0", version: "1.99.0", path: `${U}\\.rustup`, source: "rustup", bytes: null, count: null,
    defaultFor: [],
    description: "Rust 编译器和 cargo，本程序就是用它编译的。装在你的用户目录里（.rustup 和 .cargo）。",
    advice: "keep", adviceText: "2 个项目在用，包括本程序。",
    usedBy: [{ projectId: 5, via: "Cargo.toml" }, { projectId: 8, via: "rust-toolchain.toml：stable" }],
    uninstall: { kind: "rustup", label: "用 rustup self uninstall", needsAdmin: false }, setDefaultFix: null,
  },
  {
    id: "dotnet9", kind: "dotnet", name: ".NET SDK 9.0.306", version: "9.0.306", path: "C:\\Program Files\\dotnet\\sdk\\9.0.306", source: "Visual Studio", bytes: 420 * MB, count: null,
    defaultFor: ["dotnet"],
    description: "写 C# 程序用的开发包。",
    advice: "check", adviceText: "没有已登记的项目用到。Visual Studio 需要它，还要用 Visual Studio 就别删。",
    usedBy: [], uninstall: { kind: "vsInstaller", label: "在 Visual Studio Installer 里修改", needsAdmin: true }, setDefaultFix: null,
  },
  {
    id: "dotnet8", kind: "dotnet", name: ".NET SDK 8.0.415", version: "8.0.415", path: "C:\\Program Files\\dotnet\\sdk\\8.0.415", source: "官方安装包", bytes: 380 * MB, count: null,
    defaultFor: [],
    description: "旧一版的 C# 开发包。",
    advice: "safe", adviceText: "已经有更新的 9.0，没有项目指定要用 8.0（global.json）。",
    usedBy: [], uninstall: { kind: "uninstaller", label: "用系统卸载程序", needsAdmin: true }, setDefaultFix: null,
  },
  {
    id: "dotnet-rt", kind: "dotnet", name: ".NET 运行库 8.0 / 9.0", version: null, path: "C:\\Program Files\\dotnet\\shared", source: "随各种软件安装", bytes: 290 * MB, count: 6,
    defaultFor: [],
    description: "用 C# 写的软件运行时需要的库（桌面版、ASP.NET）。",
    advice: "keep", adviceText: "很多软件运行要用它，删了那些软件会打不开。",
    usedBy: [], uninstall: null, setDefaultFix: null,
  },
  {
    id: "android-sdk", kind: "android", name: "Android SDK", version: null, path: "D:\\Android\\Sdk", source: "Android Studio", bytes: null, count: null,
    defaultFor: ["adb"],
    description: "安卓开发工具包：各版本的系统库、编译工具、模拟器、adb 调试工具。",
    advice: "check", adviceText: "Flutter 记账在用。里面的旧版本可以在 Android Studio 的 SDK Manager 里单独删。",
    usedBy: [{ projectId: 16, via: "android 目录" }], uninstall: null, setDefaultFix: null,
  },
  {
    id: "android-studio", kind: "android", name: "Android Studio 2026.1", version: "2026.1", path: "D:\\Android\\Android Studio", source: "官方安装包", bytes: 2.6 * GB, count: null,
    defaultFor: [],
    description: "官方的安卓开发工具。",
    advice: "check", adviceText: "Flutter 记账是安卓项目，45 天没打开了。",
    usedBy: [{ projectId: 16, via: "android 目录" }],
    uninstall: { kind: "uninstaller", label: "用系统卸载程序", needsAdmin: true }, setDefaultFix: null,
  },
  {
    id: "maui", kind: "android", name: ".NET MAUI / 安卓工作负载", version: "8.0 和 9.0", path: "C:\\Program Files\\dotnet\\packs", source: "Visual Studio", bytes: null, count: 26,
    defaultFor: [],
    description: "用 C# 写安卓、iOS 应用的开发包。安装 Visual Studio 时勾选“.NET 多平台应用 UI 开发”带进来的，8.0 和 9.0 各一套。",
    advice: "safe", adviceText: "没有已登记的项目是 .NET MAUI 或安卓 C# 项目。在 Visual Studio Installer 里取消勾选这个工作负载即可，不要一个个单独卸载。",
    usedBy: [], uninstall: { kind: "vsInstaller", label: "在 Visual Studio Installer 里修改", needsAdmin: true }, setDefaultFix: null,
  },
  {
    id: "netnative", kind: "android", name: ".NET Native SDK", version: "2.2", path: "C:\\Program Files (x86)\\Microsoft SDKs\\UWPNuGetPackages", source: "Visual Studio", bytes: 1.08 * GB, count: null,
    defaultFor: [],
    description: "编译旧式 UWP 应用（Windows 商店应用）的工具。",
    advice: "safe", adviceText: "没有已登记的 UWP 项目。在 Visual Studio Installer 里取消勾选“通用 Windows 平台开发”即可。",
    usedBy: [], uninstall: { kind: "vsInstaller", label: "在 Visual Studio Installer 里修改", needsAdmin: true }, setDefaultFix: null,
  },
  {
    id: "vcredist", kind: "system", name: "Microsoft Visual C++ 运行库 2005–2022", version: null, path: "C:\\Windows\\System32", source: "随各种软件安装", bytes: 180 * MB, count: 24,
    defaultFor: [],
    description: "用 C++ 写的软件运行时需要的库。游戏、驱动面板、开发工具装的时候会顺带装上自己要的那一版，所以会有很多个年份。",
    advice: "keep", adviceText: "Windows 不记录哪个软件用哪一版，删了可能导致某个软件打不开。一共才 180 MB，建议保留。",
    usedBy: [], uninstall: null, setDefaultFix: null,
  },
  {
    id: "buildtools", kind: "system", name: "Visual Studio Build Tools 2022", version: "17.14", path: "C:\\Program Files (x86)\\Microsoft Visual Studio\\2022\\BuildTools", source: "Visual Studio Installer", bytes: 4.2 * GB, count: null,
    defaultFor: [],
    description: "微软的 C++ 编译工具。Rust 在 Windows 上编译要用它的链接器。",
    advice: "keep", adviceText: "本程序和 rust-learning 编译都要用它。",
    usedBy: [{ projectId: 5, via: "Rust 的 MSVC 工具链" }, { projectId: 8, via: "Rust 的 MSVC 工具链" }], uninstall: null, setDefaultFix: null,
  },
  {
    id: "winsdk", kind: "system", name: "Windows SDK 10.0.26100", version: "10.0.26100", path: "C:\\Program Files (x86)\\Windows Kits\\10", source: "Visual Studio Installer", bytes: null, count: 14,
    defaultFor: [],
    description: "编译 Windows 程序需要的系统头文件和库，和 Build Tools 一起装的。",
    advice: "keep", adviceText: "Rust 和 C++ 编译要用它。",
    usedBy: [{ projectId: 5, via: "Rust 的 MSVC 工具链" }, { projectId: 8, via: "Rust 的 MSVC 工具链" }], uninstall: null, setDefaultFix: null,
  },
  {
    id: "webview2", kind: "system", name: "Microsoft Edge WebView2 运行时", version: "156.0", path: "C:\\Program Files (x86)\\Microsoft\\EdgeWebView", source: "Windows 自带", bytes: 640 * MB, count: null,
    defaultFor: [],
    description: "很多软件用它显示界面，本程序也是。",
    advice: "keep", adviceText: "Windows 11 自带，删了本程序和很多软件都打不开。",
    usedBy: [], uninstall: null, setDefaultFix: null,
  },
];

// ---------------------------------------------------------------- 命令和 PATH

const COMMANDS: EnvCommand[] = [
  { command: "python", resolved: `${PY311}\\python.exe`, version: "3.11.9", installId: "py311", scope: "user", shadowed: [`${APPS}\\python.exe`, `${PYBIN}\\python.exe`] },
  { command: "pip", resolved: `${PY311}\\Scripts\\pip.exe`, version: "24.0（Python 3.11）", installId: "py311", scope: "user", shadowed: [`${PYBIN}\\pip.exe`] },
  { command: "py", resolved: "C:\\WINDOWS\\py.exe", version: "3.14.6（旧版启动器选的）", installId: "pylauncher", scope: "machine", shadowed: [`${APPS}\\py.exe`] },
  { command: "pymanager", resolved: `${APPS}\\pymanager.exe`, version: "26.4（默认 3.14.6）", installId: "pymanager", scope: "user", shadowed: [] },
  { command: "node", resolved: "C:\\Program Files\\nodejs\\node.exe", version: "24.18.0", installId: "node24", scope: "machine", shadowed: [`${LOCAL}\\hermes\\node\\node.exe`] },
  { command: "npm", resolved: "C:\\Program Files\\nodejs\\npm.cmd", version: "11.6.2", installId: "node24", scope: "machine", shadowed: [`${LOCAL}\\hermes\\node\\npm.cmd`] },
  { command: "uv", resolved: `${LOCAL}\\hermes\\bin\\uv.exe`, version: "0.9.7（hermes 自带）", installId: null, scope: "user", shadowed: [] },
  { command: "java", resolved: null, version: null, installId: null, scope: null, shadowed: [] },
  { command: "go", resolved: "C:\\Program Files\\Go\\bin\\go.exe", version: "1.25.3", installId: "go", scope: "machine", shadowed: [] },
  { command: "cargo", resolved: null, version: null, installId: "rust", scope: null, shadowed: [] },
  { command: "dotnet", resolved: "C:\\Program Files\\dotnet\\dotnet.exe", version: "9.0.306", installId: "dotnet9", scope: "machine", shadowed: [] },
  { command: "adb", resolved: "D:\\Android\\Sdk\\platform-tools\\adb.exe", version: "36.0.0", installId: "android-sdk", scope: "user", shadowed: [] },
];

const MACHINE_PATH: [string, string[]][] = [
  ["C:\\WINDOWS\\system32", []],
  ["C:\\WINDOWS", ["py"]],
  ["C:\\WINDOWS\\System32\\Wbem", []],
  ["C:\\WINDOWS\\System32\\WindowsPowerShell\\v1.0\\", []],
  ["C:\\Program Files\\Git\\cmd", ["git"]],
  ["C:\\Program Files\\nodejs\\", ["node", "npm", "npx"]],
  ["C:\\Program Files\\dotnet\\", ["dotnet"]],
  ["C:\\Program Files\\Go\\bin", ["go"]],
  ["C:\\Program Files (x86)\\Windows Kits\\10\\Windows Performance Toolkit\\", []],
];

const USER_PATH: [string, string[]][] = [
  [`${PY311}\\Scripts\\`, ["pip"]],
  [`${PY311}\\`, ["python"]],
  [`${LOCAL}\\hermes\\node`, ["node", "npm"]],
  [`${LOCAL}\\hermes\\bin`, ["uv"]],
  [APPS, ["python", "py", "pymanager", "winget"]],
  [`${U}\\AppData\\Roaming\\npm`, []],
  [PYBIN, ["python", "pip"]],
  ["D:\\Android\\Sdk\\platform-tools", ["adb"]],
  ["D:\\Android\\Sdk\\emulator", []],
  [DEAD, ["java"]],
  [`${U}\\.dotnet\\tools`, []],
  ["D:\\cursor\\resources\\app\\bin", []],
  [`${U}\\.local\\bin`, []],
];

const pathEntries = (): EnvPathEntry[] => {
  const seen = new Set<string>();
  const row = (scope: EnvPathEntry["scope"]) => ([path, provides]: [string, string[]]): EnvPathEntry => {
    const key = path.toLowerCase().replace(/\\+$/, "");
    const duplicate = seen.has(key);
    seen.add(key);
    return { scope, path, exists: path !== DEAD, duplicate, provides: path === DEAD ? [] : provides };
  };
  return [...MACHINE_PATH.map(row("machine")), ...USER_PATH.map(row("user"))];
};

const ISSUES: EnvIssue[] = [
  {
    id: "python-mismatch", level: "warn",
    title: "python、pip 和 py 用的不是同一个 Python",
    detail: "python、pip 用的是 3.11，py 用的是 3.14。pip 装的包进了 3.11，用 py 运行脚本时会找不到。",
    fixes: [
      { id: "py-314", label: "统一用 Python 3.14", hint: "把安装管理器的目录排到最前面，python、pip 都改用 3.14。3.11 保留，项目里的 .venv 不受影响。", recommended: true },
      { id: "py-311", label: "统一用 Python 3.11", hint: "把默认版本设成 3.11，py 也改用 3.11。适合手上的脚本都是在 3.11 下写的。", recommended: false },
    ],
    installId: null,
  },
  {
    id: "old-launcher", level: "info",
    title: "旧版 py 启动器挡住了新版",
    detail: "C:\\WINDOWS\\py.exe 是 3.11 安装包带的旧启动器，排在新版前面，py list、py install 用不了。系统目录不能自动改，卸载它就好。",
    fixes: [],
    installId: "pylauncher",
  },
  {
    id: "cargo-missing", level: "info",
    title: "Rust 装了，但终端里找不到 cargo",
    detail: `Rust 装在 ${CARGO}，这个目录不在 PATH 里，终端里敲 cargo、rustc 会提示找不到。`,
    fixes: [{ id: "add-cargo", label: "把 .cargo\\bin 加进 PATH", hint: "加在你账户 PATH 的最后，不影响其他命令。", recommended: true }],
    installId: null,
  },
  {
    id: "dead-path", level: "info",
    title: "PATH 里有 1 个已经不存在的目录",
    detail: `${DEAD} 已经不存在了（可能是卸载 Java 17 时留下的），不影响使用。`,
    fixes: [{ id: "remove-dead", label: "从 PATH 里删掉它", hint: "只删这一条，其他不变。", recommended: true }],
    installId: null,
  },
];

// ---------------------------------------------------------------- 清理

const CACHES: EnvScan["caches"] = [
  { id: "c-npm", name: "npm 下载缓存", path: `${LOCAL}\\npm-cache`, bytes: 2.1 * GB, method: "npm cache clean --force", description: "npm install 下载过的包。删了以后再装包会重新下载。" },
  { id: "c-pip", name: "pip 下载缓存", path: `${LOCAL}\\pip\\cache`, bytes: 1.4 * GB, method: "pip cache purge", description: "pip install 下载过的包。删了以后再装包会重新下载。" },
  { id: "c-uv", name: "uv 缓存", path: `${LOCAL}\\uv\\cache`, bytes: 860 * MB, method: "uv cache clean", description: "uv 下载和解压过的 Python 包。" },
  { id: "c-nuget", name: "NuGet 包缓存", path: `${U}\\.nuget\\packages`, bytes: null, method: "dotnet nuget locals all --clear", description: "C# 项目用过的库，大部分是 Visual Studio 的安卓工作负载带进来的。" },
  { id: "c-gradle", name: "Gradle 缓存", path: `${U}\\.gradle\\caches`, bytes: null, method: "删除文件夹", description: "安卓项目编译时下载的依赖。删了以后，下次编译会重新下载，第一次会比较慢。" },
  { id: "c-cargo", name: "Cargo 下载缓存", path: `${U}\\.cargo\\registry`, bytes: 1.1 * GB, method: "删除文件夹", description: "Rust 项目下载过的库的源码。删了以后，下次编译会重新下载。" },
];

const ARTIFACTS: EnvScan["artifacts"] = [
  { id: "a-16-build", projectId: 16, name: "build", path: "D:\\mobile\\ledger-app\\build", bytes: 1.2 * GB, restore: "flutter build" },
  { id: "a-16-dart", projectId: 16, name: ".dart_tool", path: "D:\\mobile\\ledger-app\\.dart_tool", bytes: 150 * MB, restore: "flutter pub get" },
  { id: "a-4-venv", projectId: 4, name: ".venv", path: "D:\\work\\客户B\\quote-tool\\.venv", bytes: 85 * MB, restore: "重建 .venv 后 pip install -r requirements.txt" },
  { id: "a-3-nm", projectId: 3, name: "node_modules", path: "D:\\work\\客户B\\logistics-dashboard\\node_modules", bytes: 540 * MB, restore: "npm install" },
  { id: "a-7-venv", projectId: 7, name: ".venv", path: "D:\\scripts\\invoice-ocr\\.venv", bytes: 230 * MB, restore: "重建 .venv 后 pip install -r requirements.txt" },
  { id: "a-12-nm", projectId: 12, name: "node_modules", path: "D:\\oss\\markdown-lint-cn\\node_modules", bytes: 160 * MB, restore: "npm install" },
  { id: "a-10-nm", projectId: 10, name: "node_modules", path: "D:\\personal\\blog\\node_modules", bytes: 290 * MB, restore: "npm install" },
  { id: "a-8-target", projectId: 8, name: "target", path: "D:\\learn\\rust-learning\\target", bytes: null, restore: "cargo build" },
  { id: "a-2-nm", projectId: 2, name: "node_modules", path: "D:\\work\\客户A\\shop-miniapp\\node_modules", bytes: 380 * MB, restore: "npm install" },
  { id: "a-6-nm", projectId: 6, name: "node_modules", path: "D:\\Projects\\project-manager\\projects\\示例待办\\node_modules", bytes: 480 * MB, restore: "npm install" },
  { id: "a-1-nm", projectId: 1, name: "node_modules", path: "D:\\work\\客户A\\shop-admin\\node_modules", bytes: 610 * MB, restore: "npm install" },
  { id: "a-5-target", projectId: 5, name: "src-tauri\\target", path: "D:\\Projects\\project-manager\\src-tauri\\target", bytes: null, restore: "下次启动会重新编译，约 3–5 分钟" },
  { id: "a-5-nm", projectId: 5, name: "node_modules", path: "D:\\Projects\\project-manager\\node_modules", bytes: 420 * MB, restore: "npm install" },
];

const PM = "D:\\Projects\\project-manager";
const TODO = `${PM}\\projects\\示例待办`;
const INCR = "每个编译配置只用最新一份；删了以后，旧配置下次编译会慢一点";

const STALE: EnvStale[] = [
  { id: "s-5-pkg-020", kind: "package", projectId: 5, name: "安装包 0.2.0", path: `${PM}\\src-tauri\\target\\release\\bundle`, files: ["nsis\\project-manager_0.2.0_x64-setup.exe", "msi\\project-manager_0.2.0_x64_zh-CN.msi"], bytes: 10.9 * MB, reason: "保留了 0.3.1、0.3.0" },
  { id: "s-5-pkg-010", kind: "package", projectId: 5, name: "安装包 0.1.0", path: `${PM}\\src-tauri\\target\\release\\bundle`, files: ["nsis\\project-manager_0.1.0_x64-setup.exe", "msi\\project-manager_0.1.0_x64_zh-CN.msi"], bytes: 10.2 * MB, reason: "保留了 0.3.1、0.3.0" },
  { id: "s-6-pkg-101", kind: "package", projectId: 6, name: "安装包 1.0.1", path: `${TODO}\\dist`, files: ["示例待办-1.0.1-安装版.exe", "示例待办-1.0.1-便携版.exe", "示例待办-1.0.1-安装版.exe.blockmap"], bytes: 161 * MB, reason: "保留了 1.0.3、1.0.2" },
  { id: "s-6-pkg-100", kind: "package", projectId: 6, name: "安装包 1.0.0", path: `${TODO}\\dist`, files: ["示例待办-1.0.0-安装版.exe", "示例待办-1.0.0-便携版.exe", "示例待办-1.0.0-安装版.exe.blockmap"], bytes: 160 * MB, reason: "保留了 1.0.3、1.0.2" },
  { id: "s-16-pkg-100", kind: "package", projectId: 16, name: "安装包 v1.0.0", path: "D:\\mobile\\ledger-app\\dist", files: ["ledger-v1.0.0-debug.apk", "ledger-v1.0.0-release.apk"], bytes: 64 * MB, reason: "保留了 v1.2.0、v1.1.0" },
  { id: "s-5-incr", kind: "build", projectId: 5, name: "Rust 增量编译缓存", path: `${PM}\\src-tauri\\target\\debug\\incremental`, files: ["project_manager_lib：10 份旧记录", "project_manager：8 份旧记录", "build_script_build：1 份旧记录"], bytes: null, reason: INCR },
  { id: "s-8-incr", kind: "build", projectId: 8, name: "Rust 增量编译缓存", path: "D:\\learn\\rust-learning\\target\\debug\\incremental", files: ["rust_learning：4 份旧记录"], bytes: 620 * MB, reason: INCR },
  { id: "s-5-vite", kind: "tool", projectId: 5, name: "Vite 预构建缓存", path: `${PM}\\node_modules\\.vite`, files: [".vite"], bytes: 38 * MB, reason: "下次启动开发服务器时自动重建" },
  { id: "s-6-vite", kind: "tool", projectId: 6, name: "Vite 预构建缓存", path: `${TODO}\\node_modules\\.vite`, files: [".vite"], bytes: 22 * MB, reason: "下次启动开发服务器时自动重建" },
  { id: "s-10-astro", kind: "tool", projectId: 10, name: "Astro 构建缓存", path: "D:\\personal\\blog\\node_modules\\.astro", files: [".astro"], bytes: 54 * MB, reason: "下次构建时自动重建" },
  { id: "s-7-py", kind: "tool", projectId: 7, name: "Python 字节码缓存", path: "D:\\scripts\\invoice-ocr", files: ["__pycache__（6 个文件夹）"], bytes: 1.8 * MB, reason: "运行脚本时自动重建" },
  { id: "s-4-py", kind: "tool", projectId: 4, name: "Python 字节码和测试缓存", path: "D:\\work\\客户B\\quote-tool", files: ["__pycache__（4 个文件夹）", ".pytest_cache"], bytes: 0.9 * MB, reason: "运行脚本、跑测试时自动重建" },
  { id: "g-electron", kind: "global", projectId: null, name: "Electron 下载缓存", path: `${LOCAL}\\electron\\Cache`, files: ["v44.10.2", "v44.7.0", "v44.4.5（2 份）", "v40.10.2", "v38.8.6", "v37.10.3（2 份）", "v37.2.6", "v35.7.5"], bytes: 1.33 * GB, reason: "保留了 v45.2.1（示例待办在用）、v45.0.0" },
  { id: "g-playwright", kind: "global", projectId: null, name: "Playwright 浏览器", path: `${LOCAL}\\ms-playwright`, files: ["chromium-1217", "chromium_headless_shell-1217"], bytes: 0.66 * GB, reason: "保留了 1234、1228" },
  { id: "g-pnpm", kind: "global", projectId: null, name: "pnpm 旧格式存储", path: `${LOCAL}\\pnpm\\store\\v10`, files: ["v10"], bytes: 0.51 * GB, reason: "现在的 pnpm 11 用 v11，v10 不会再用到" },
  { id: "g-gradle", kind: "global", projectId: null, name: "Gradle 发行版", path: `${U}\\.gradle\\wrapper\\dists`, files: ["gradle-8.7-bin", "gradle-8.9-all"], bytes: null, reason: "保留了 9.2.1（Flutter 记账在用）、8.11.1" },
  { id: "g-android", kind: "global", projectId: null, name: "安卓 build-tools", path: "D:\\Android\\Sdk\\build-tools", files: ["33.0.1", "34.0.0"], bytes: 0.26 * GB, reason: "保留了 36.0.0、35.0.0" },
];

/** 扫描时还没算出来的大小，env_sizes 再一项项推送 */
const LATE_SIZES: EnvSize[] = [
  { id: "s-5-incr", bytes: 7.6 * GB },
  { id: "g-gradle", bytes: 0.45 * GB },
  { id: "maui", bytes: 3.3 * GB },
  { id: "a-5-target", bytes: 15.2 * GB },
  { id: "rust", bytes: 1.9 * GB },
  { id: "c-gradle", bytes: 4.6 * GB },
  { id: "android-sdk", bytes: 9.8 * GB },
  { id: "a-8-target", bytes: 2.3 * GB },
  { id: "c-nuget", bytes: 3.2 * GB },
  { id: "winsdk", bytes: 2.1 * GB },
];

// ---------------------------------------------------------------- 状态

const TEST_DIRS: EnvTestDir[] = [
  { id: "test-5-old", projectId: 5, name: "app-test-profile-20261015-v2", path: "D:\\work\\app-test-profile-20261015-v2", group: "app-test-profile", kind: "profile", modifiedAt: "2026-10-15T02:00:00+08:00", bytes: 13 * MB, status: "candidate", reason: "未发现运行占用或本项目脚本直接引用；请确认测试数据不再需要" },
  { id: "test-5-latest", projectId: 5, name: "app-test-profile-20261015-v5", path: "D:\\work\\app-test-profile-20261015-v5", group: "app-test-profile", kind: "profile", modifiedAt: "2026-11-05T02:00:00+08:00", bytes: 14 * MB, status: "latest", reason: "保留同组最新一份" },
  { id: "test-5-active", projectId: 5, name: "app-menu-test-profile-20261015", path: "D:\\work\\app-menu-test-profile-20261015", group: "app-menu-test-profile", kind: "profile", modifiedAt: "2026-11-10T02:00:00+08:00", bytes: 15 * MB, status: "inUse", reason: "运行中的程序正在使用这个目录" },
];

function fresh(): EnvScan {
  if (mode === "empty") {
    return {
      scannedAt: new Date().toISOString(),
      installs: INSTALLS.filter((i) => i.id === "vcredist" || i.id === "webview2").map(clone),
      commands: COMMANDS.map((c) => ({ ...c, resolved: null, version: null, installId: null, scope: null, shadowed: [] })),
      issues: [],
      path: pathEntries().filter((e) => e.scope === "machine" && !e.provides.length),
      caches: [],
      artifacts: [],
      stale: [],
      testDirs: [],
    };
  }
  return {
    scannedAt: new Date().toISOString(),
    installs: clone(INSTALLS),
    commands: clone(COMMANDS),
    issues: clone(ISSUES),
    path: pathEntries(),
    caches: clone(CACHES),
    artifacts: clone(ARTIFACTS),
    stale: clone(STALE),
    testDirs: clone(TEST_DIRS),
  };
}

/** 你账户里和 Python 默认版本有关的两个环境变量 */
type Vars = Record<"PYTHON_MANAGER_DEFAULT" | "PY_PYTHON", string | null>;

let state = fresh();
let vars: Vars = { PYTHON_MANAGER_DEFAULT: null, PY_PYTHON: null };
const sizes = new Map<string, number>();
let backups: (EnvBackup & { snapshot: { scan: EnvScan; vars: Vars } })[] = [];

function withSizes(s: EnvScan): EnvScan {
  const fill = <T extends { id: string; bytes: number | null }>(x: T) => (x.bytes === null && sizes.has(x.id) ? { ...x, bytes: sizes.get(x.id)! } : x);
  return { ...s, installs: s.installs.map(fill), caches: s.caches.map(fill), artifacts: s.artifacts.map(fill), stale: s.stale.map(fill), testDirs: s.testDirs.map(fill) };
}

const userPath = () => state.path.filter((e) => e.scope === "user").map((e) => e.path);
const cmd = (name: string) => state.commands.find((c) => c.command === name)!;
const inst = (id: string) => state.installs.find((i) => i.id === id);

function setUserPath(paths: string[]) {
  const providers = new Map(state.path.map((e) => [e.path, e.provides]));
  const machine = state.path.filter((e) => e.scope === "machine");
  const seen = new Set(machine.map((e) => e.path.toLowerCase().replace(/\\+$/, "")));
  state.path = [
    ...machine,
    ...paths.map((path) => {
      const key = path.toLowerCase().replace(/\\+$/, "");
      const duplicate = seen.has(key);
      seen.add(key);
      return { scope: "user" as const, path, exists: path !== DEAD, duplicate, provides: providers.get(path) ?? (path === CARGO ? ["cargo", "rustc", "rustup"] : []) };
    }),
  ];
}

interface Fix {
  title: string;
  resolves: string;
  /** 不依赖某个问题，随时都能做（比如把某个版本设为默认） */
  anytime?: boolean;
  pathAfter?: () => string[];
  vars?: () => EnvFixPreview["vars"];
  effects: () => EnvFixPreview["effects"];
  notes: string[];
  apply: () => void;
}

const COMMON_NOTES = ["只改你这个账户的设置，不需要管理员。", "改之前会自动备份，可以在“命令与 PATH”最下面恢复。", "已经打开的终端和编辑器不会变，重新打开以后才生效。"];

// Python 默认版本：两个修复动作都按当前状态算，改过一次以后还能改回去
type PyId = "py311" | "py314";
const PY_VER: Record<PyId, string> = { py311: "3.11.9", py314: "3.14.6" };
const PY_FIRST: Record<PyId, string[]> = { py311: [`${PY311}\\Scripts\\`, `${PY311}\\`], py314: [PYBIN] };
const PY_VARS: Record<PyId, Vars> = { py311: { PYTHON_MANAGER_DEFAULT: "3.11", PY_PYTHON: "3.11" }, py314: { PYTHON_MANAGER_DEFAULT: null, PY_PYTHON: null } };

const pyPathAfter = (id: PyId) => [...PY_FIRST[id], ...userPath().filter((p) => !PY_FIRST[id].includes(p))];
const varChanges = (target: Vars): EnvFixPreview["vars"] =>
  (Object.keys(target) as (keyof Vars)[]).filter((k) => vars[k] !== target[k]).map((name) => ({ name, before: vars[name], after: target[name] }));

function pyEffects(id: PyId): EnvFixPreview["effects"] {
  const to = PY_VER[id];
  const of = (installId: string | null) => (installId && installId in PY_VER ? PY_VER[installId as PyId] : null);
  const row = (command: string, before: string | null, after: string) => ({ command, before: before ?? "找不到", after: before === after ? `${after}（不变）` : after });
  const pip = (v: string | null) => (v ? `${v.slice(0, 4)} 的 pip` : null);
  return [
    row("python", of(cmd("python").installId), to),
    row("pip", pip(of(cmd("pip").installId)), pip(to)!),
    row("py", cmd("py").version?.match(/^[\d.]+/)?.[0] ?? null, to),
    row("pymanager 的默认版本", cmd("pymanager").version?.match(/默认 ([\d.]+)/)?.[1] ?? null, to),
  ];
}

function applyPyDefault(id: PyId) {
  const other: PyId = id === "py311" ? "py314" : "py311";
  const to = PY_VER[id];
  const bin = id === "py311" ? PY311 : PYBIN;
  setUserPath(pyPathAfter(id));
  vars = { ...PY_VARS[id] };
  Object.assign(cmd("python"), { resolved: `${bin}\\python.exe`, version: to, installId: id, shadowed: [`${id === "py311" ? PYBIN : PY311}\\python.exe`, `${APPS}\\python.exe`] });
  Object.assign(cmd("pip"), {
    resolved: id === "py311" ? `${PY311}\\Scripts\\pip.exe` : `${PYBIN}\\pip.exe`,
    version: id === "py311" ? "24.0（Python 3.11）" : "25.3（Python 3.14）",
    installId: id,
    shadowed: [id === "py311" ? `${PYBIN}\\pip.exe` : `${PY311}\\Scripts\\pip.exe`],
  });
  const py = cmd("py");
  if (py.resolved) py.version = py.installId === "pylauncher" ? `${to}（旧版启动器选的）` : to;
  cmd("pymanager").version = `26.4（默认 ${to}）`;
  Object.assign(inst(id) ?? {}, { defaultFor: ["python", "pip", "py", "pymanager"], setDefaultFix: null });
  Object.assign(inst(other) ?? {}, { defaultFor: [], setDefaultFix: other === "py311" ? "py-311" : "py-314" });
}

const FIXES: Record<string, Fix> = {
  "py-314": {
    title: "统一用 Python 3.14",
    resolves: "python-mismatch",
    anytime: true,
    pathAfter: () => pyPathAfter("py314"),
    vars: () => varChanges(PY_VARS.py314),
    effects: () => pyEffects("py314"),
    notes: [...COMMON_NOTES, "项目里的 .venv 不受影响：它们记着自己是用哪个 Python 建的。", "以后用 pip 装的包会装进 3.14；3.11 里已经装的包还在 3.11 里。"],
    apply: () => applyPyDefault("py314"),
  },
  "py-311": {
    title: "统一用 Python 3.11",
    resolves: "python-mismatch",
    anytime: true,
    pathAfter: () => pyPathAfter("py311"),
    vars: () => varChanges(PY_VARS.py311),
    effects: () => pyEffects("py311"),
    notes: [...COMMON_NOTES, "PYTHON_MANAGER_DEFAULT 给新的安装管理器看，PY_PYTHON 给旧版 py 启动器看，两个都设上才一致。"],
    apply: () => applyPyDefault("py311"),
  },
  "add-cargo": {
    title: "把 .cargo\\bin 加进 PATH",
    resolves: "cargo-missing",
    pathAfter: () => [...userPath(), CARGO],
    effects: () => [
      { command: "cargo", before: "找不到", after: "1.99.0" },
      { command: "rustc", before: "找不到", after: "1.99.0" },
    ],
    notes: COMMON_NOTES,
    apply: () => {
      setUserPath([...userPath(), CARGO]);
      Object.assign(cmd("cargo"), { resolved: `${CARGO}\\cargo.exe`, version: "1.99.0", scope: "user" });
      inst("rust")!.defaultFor = ["cargo", "rustc"];
    },
  },
  "remove-dead": {
    title: "从 PATH 里删掉不存在的目录",
    resolves: "dead-path",
    pathAfter: () => userPath().filter((p) => p !== DEAD),
    effects: () => [],
    notes: COMMON_NOTES,
    apply: () => setUserPath(userPath().filter((p) => p !== DEAD)),
  },
};

// ---------------------------------------------------------------- 命令

export async function scan(): Promise<EnvScan> {
  await wait(mode === "slow" ? 2500 : 500);
  if (mode === "error") throw "读取注册表失败：拒绝访问。 (os error 5)";
  state.scannedAt = new Date().toISOString();
  return clone(withSizes(state));
}

export async function computeSizes(onSize: (s: EnvSize) => void) {
  const missing = new Set([...state.installs, ...state.caches, ...state.artifacts, ...state.stale, ...state.testDirs].filter((x) => x.bytes === null).map((x) => x.id));
  for (const s of LATE_SIZES) {
    if (!missing.has(s.id) || sizes.has(s.id)) continue;
    await wait(500 + Math.random() * 700);
    sizes.set(s.id, s.bytes);
    onSize(s);
  }
}

function fix(id: string): Fix {
  const f = FIXES[id];
  if (!f) throw `没有这个修复动作：${id}`;
  if (!f.anytime && !state.issues.some((i) => i.id === f.resolves)) throw "这个问题已经不存在了，请重新扫描";
  return f;
}

export function fixPreview(id: string): EnvFixPreview {
  const f = fix(id);
  const before = userPath();
  return { fixId: id, title: f.title, pathBefore: before, pathAfter: f.pathAfter ? f.pathAfter() : before, vars: f.vars ? f.vars() : [], effects: f.effects(), notes: f.notes };
}

const snapshot = () => ({ scan: clone(state), vars: { ...vars } });

export async function fixApply(id: string): Promise<number> {
  const f = fix(id);
  await wait(400);
  const backupId = Math.max(0, ...backups.map((b) => b.id)) + 1;
  backups.unshift({ id: backupId, at: new Date().toISOString(), reason: `修改前自动备份：${f.title}`, snapshot: snapshot() });
  f.apply();
  state.issues = state.issues.filter((i) => i.id !== f.resolves);
  return backupId;
}

export const listBackups = (): EnvBackup[] => backups.map(({ snapshot: _s, ...b }) => b);

export async function restore(id: number) {
  const b = backups.find((x) => x.id === id);
  if (!b) throw "备份不存在";
  await wait(300);
  backups.unshift({ id: Math.max(...backups.map((x) => x.id)) + 1, at: new Date().toISOString(), reason: `恢复前自动备份（恢复到 #${id} 之前）`, snapshot: snapshot() });
  state = clone(b.snapshot.scan);
  vars = { ...b.snapshot.vars };
}

export async function uninstall(installId: string): Promise<boolean> {
  const it = inst(installId);
  if (!it?.uninstall) throw "这个组件不能在这里卸载";
  await wait(1500);
  // 演示“用户在卸载程序里点了取消”
  if (installId === "android-studio") return false;
  state.installs = state.installs.filter((i) => i.id !== installId);
  state.issues = state.issues.filter((i) => i.installId !== installId);
  for (const c of state.commands) {
    if (c.installId !== installId) continue;
    const [next, ...rest] = c.shadowed;
    Object.assign(c, next ? { resolved: next, version: null, installId: null, shadowed: rest } : { resolved: null, version: null, installId: null, scope: null });
  }
  if (installId === "pylauncher") Object.assign(cmd("py"), { version: "3.14.6", installId: "pymanager", scope: "user" });
  return true;
}

export async function clean(ids: string[]): Promise<EnvCleanResult[]> {
  const out: EnvCleanResult[] = [];
  for (const id of ids) {
    await wait(250);
    const item = [...state.caches, ...state.artifacts, ...state.stale, ...state.testDirs].find((x) => x.id === id);
    if (!item) {
      out.push({ id, ok: false, freed: 0, error: "已经不存在了" });
    } else if ("status" in item && item.status !== "candidate") {
      out.push({ id, ok: false, freed: 0, error: item.reason });
    } else if (id === "a-5-target") {
      out.push({ id, ok: false, freed: 0, error: "有文件正在被使用：debug\\project-manager.exe（本程序正在从这里运行）" });
    } else {
      out.push({ id, ok: true, freed: item.bytes ?? sizes.get(id) ?? 0, error: null });
    }
  }
  const done = new Set(out.filter((r) => r.ok).map((r) => r.id));
  const gone = [...state.artifacts, ...state.testDirs].filter((a) => done.has(a.id)).map((a) => a.path + "\\");
  state.caches = state.caches.filter((c) => !done.has(c.id));
  state.testDirs = state.testDirs.filter((d) => !done.has(d.id));
  state.artifacts = state.artifacts.filter((a) => !done.has(a.id));
  state.stale = state.stale.filter((s) => !done.has(s.id) && !gone.some((g) => s.path.startsWith(g)));
  return out;
}

/** 文件浏览里的“清理”：只看这一个项目，大小当场算好 */
export async function projectClean(projectId: number): Promise<EnvProjectClean> {
  const stale = state.stale.filter((s) => s.projectId === projectId);
  const artifacts = state.artifacts.filter((a) => a.projectId === projectId);
  const testDirs = state.testDirs.filter((d) => d.projectId === projectId);
  const all = [...stale, ...artifacts, ...testDirs];
  await wait(all.some((x) => x.bytes === null && !sizes.has(x.id)) ? 1500 : 500);
  for (const x of all) {
    const late = LATE_SIZES.find((s) => s.id === x.id);
    if (x.bytes === null && late) sizes.set(x.id, late.bytes);
  }
  const fill = <T extends { id: string; bytes: number | null }>(x: T): T => (x.bytes === null ? { ...x, bytes: sizes.get(x.id) ?? 0 } : x);
  return clone({ stale: stale.map(fill), artifacts: artifacts.map(fill), testDirs: testDirs.map(fill) });
}

export function projectUses(projectId: number): EnvProjectUse[] {
  return state.installs.flatMap((i) => i.usedBy.filter((u) => u.projectId === projectId).map((u) => ({ installId: i.id, name: i.name, via: u.via })));
}
