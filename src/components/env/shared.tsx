// 运行环境页共用的小部件和上下文。
import { Spin, Tooltip } from "antd";
import { createContext, useContext } from "react";
import type { EnvAdvice, EnvCleanResult, EnvInstall, EnvKind, EnvScan, EnvStale, EnvStaleKind } from "../../api";
import { humanSize } from "../../lib/format";
import { useNav } from "../../nav";
import { useStore } from "../../store";
import { Chip, Dot, type Tone } from "../Chips";

export const KIND_ORDER: EnvKind[] = ["python", "node", "java", "go", "rust", "dotnet", "android", "system"];

export const KIND_LABEL: Record<EnvKind, string> = {
  python: "Python",
  node: "Node.js",
  java: "Java",
  go: "Go",
  rust: "Rust",
  dotnet: ".NET",
  android: "安卓 / VS 组件",
  system: "系统组件",
};

/** 每类最常敲的命令：“终端里用的”按它认，例如 py 指向 3.14 但 python 指向 3.11 时显示 3.11 */
export const KIND_MAIN_COMMAND: Record<EnvKind, string | null> = {
  python: "python",
  node: "node",
  java: "java",
  go: "go",
  rust: "cargo",
  dotnet: "dotnet",
  android: "adb",
  system: null,
};

export const KIND_HINT: Record<EnvKind, string> = {
  python: "运行 .py 脚本",
  node: "前端、Electron、各种 JS 工具",
  java: "安卓编译、Java 程序",
  go: "Go 语言",
  rust: "Rust 语言，本程序就是用它写的",
  dotnet: "C# 程序",
  android: "安卓开发、Visual Studio 带进来的开发包",
  system: "别的软件运行和编译要用的公共组件",
};

const ADVICE: Record<EnvAdvice, { label: string; tone: Tone }> = {
  safe: { label: "可以删", tone: "ok" },
  check: { label: "看情况", tone: "warn" },
  keep: { label: "别删", tone: "neutral" },
};

/** 建议标签；text 是理由，悬停显示 */
export function AdviceChip({ advice, text }: { advice: EnvAdvice; text?: string }) {
  const a = ADVICE[advice];
  const chip = <Chip dot={a.tone}>{a.label}</Chip>;
  return text ? <Tooltip title={text}>{chip}</Tooltip> : chip;
}

/** 大小；null 表示后台还在算 */
export function SizeText({ bytes }: { bytes: number | null }) {
  if (bytes === null)
    return (
      <span className="muted-small">
        <Spin size="small" /> 计算中
      </span>
    );
  return <span className="num">{humanSize(bytes)}</span>;
}

/** 一组条目的大小合计；pending 是还没算完的条数 */
export function sumSize(items: { bytes: number | null }[]): { bytes: number; pending: number } {
  return { bytes: items.reduce((s, x) => s + (x.bytes ?? 0), 0), pending: items.filter((x) => x.bytes === null).length };
}

/** 合计大小；没算完时后面跟一个转圈，悬停说明 */
export function SumText({ items = [], sum }: { items?: { bytes: number | null }[]; sum?: ReturnType<typeof sumSize> }) {
  const { bytes, pending } = sum ?? sumSize(items);
  return (
    <span className="num env-sum">
      {humanSize(bytes)}
      {pending > 0 && (
        <Tooltip title={`还有 ${pending} 项的大小在计算，算完会自动更新`}>
          <Spin size="small" />
        </Tooltip>
      )}
    </span>
  );
}

export const STALE_KIND_LABEL: Record<EnvStaleKind, string> = {
  package: "旧版本安装包",
  build: "过期的编译缓存",
  tool: "工具临时缓存",
  global: "全局缓存旧版本",
};

/** path 落在 folders 里哪个文件夹之内（含它本身），返回那个文件夹 */
export function coveringFolder(path: string, folders: string[]): string | undefined {
  const p = path.toLowerCase();
  return folders.find((f) => {
    const d = f.toLowerCase().replace(/\\+$/, "");
    return p === d || p.startsWith(d + "\\");
  });
}

/** 能腾出的总量：在整个删掉的文件夹里面的旧产物不重复算 */
export function reclaimable(scan: EnvScan) {
  const history = scan.testDirs.filter((d) => d.status === "candidate");
  const folders = [...scan.artifacts, ...history].map((a) => a.path);
  return sumSize([...scan.caches, ...scan.artifacts, ...history, ...scan.stale.filter((s) => !coveringFolder(s.path, folders))]);
}

/** 旧产物的名字；悬停显示位置和具体删哪些 */
export function StaleName({ it }: { it: EnvStale }) {
  return (
    <Tooltip
      title={
        <>
          <div className="mono">{it.path}</div>
          {it.files.map((f) => (
            <div key={f}>· {f}</div>
          ))}
        </>
      }
    >
      <span className="env-name">{it.name}</span>
    </Tooltip>
  );
}

export type LabeledResult = EnvCleanResult & { label: string };

/** 清理结果：一共腾出多少，哪些没删掉、为什么 */
export function CleanResults({ results }: { results: LabeledResult[] }) {
  const failed = results.filter((r) => !r.ok).length;
  return (
    <>
      <p>
        腾出了 <b>{humanSize(results.reduce((s, r) => s + r.freed, 0))}</b>。
        {failed ? `${failed} 项没删掉，原因如下；关掉占用的程序后可以再试。` : "全部删除成功。"}
      </p>
      <div className="env-confirm-list">
        {results.map((r) => (
          <div key={r.id} className="env-confirm-row">
            <span>
              <Dot tone={r.ok ? "ok" : "err"} /> {r.label}
              {r.error && <div className="env-meta">{r.error}</div>}
            </span>
            <span className="num">{r.ok ? humanSize(r.freed) : "没删掉"}</span>
          </div>
        ))}
      </div>
    </>
  );
}

/** 项目名链接：详情抽屉只在项目页里，所以先切过去再打开 */
export function ProjectLinks({ ids, max = 3 }: { ids: number[]; max?: number }) {
  const store = useStore();
  const nav = useNav();
  const names = ids.map((id) => store.projects.find((p) => p.id === id)).filter((p) => !!p);
  if (!names.length) return <span className="muted-small">没有已登记的项目用到</span>;
  const shown = names.slice(0, max);
  const rest = names.slice(max);
  return (
    <span className="env-projects">
      {shown.map((p) => (
        <a
          key={p.id}
          title="到项目页查看详情"
          onClick={() => {
            nav.setPage("projects");
            nav.edit(p.id);
          }}
        >
          {p.name}
        </a>
      ))}
      {rest.length > 0 && (
        <Tooltip title={rest.map((p) => p.name).join("、")}>
          <span className="muted-small">等 {names.length} 个</span>
        </Tooltip>
      )}
    </span>
  );
}

/** 表格里的“N 个项目”，悬停列出名字 */
export function ProjectCount({ ids }: { ids: number[] }) {
  const store = useStore();
  const names = ids.map((id) => store.projects.find((p) => p.id === id)?.name).filter((n) => !!n);
  if (!names.length) return <span className="muted-small">—</span>;
  return (
    <Tooltip title={names.join("、")}>
      <span className="num">{names.length} 个</span>
    </Tooltip>
  );
}

export type EnvTab = "overview" | "installs" | "commands" | "cleanup";

export interface EnvCtxValue {
  scan: EnvScan;
  reload: () => Promise<void>;
  /** 打开修复动作的预览确认框 */
  openFix: (fixId: string) => void;
  /** 打开卸载确认框 */
  askUninstall: (install: EnvInstall) => void;
  goTab: (tab: EnvTab, kind?: EnvKind) => void;
}

export const EnvCtx = createContext<EnvCtxValue | null>(null);

export function useEnv(): EnvCtxValue {
  const v = useContext(EnvCtx);
  if (!v) throw new Error("useEnv 必须在运行环境页内使用");
  return v;
}
