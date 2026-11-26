import type { GitInfo } from "../api/types";

export function humanSize(b: number): string {
  const units = ["B", "KB", "MB", "GB", "TB"];
  let v = b;
  let i = 0;
  while (v >= 1024 && i < units.length - 1) {
    v /= 1024;
    i++;
  }
  return i === 0 ? `${b} B` : `${v.toFixed(1)} ${units[i]}`;
}

/** 相对时间：刚刚 / N 分钟前 / N 小时前 / N 天前 / 日期 */
export function relativeTime(iso: string | null | undefined, now: Date = new Date()): string {
  if (!iso) return "—";
  const t = new Date(iso);
  if (Number.isNaN(t.getTime())) return "—";
  const sec = Math.floor((now.getTime() - t.getTime()) / 1000);
  if (sec < 60) return "刚刚";
  if (sec < 3600) return `${Math.floor(sec / 60)} 分钟前`;
  if (sec < 86400) return `${Math.floor(sec / 3600)} 小时前`;
  if (sec < 86400 * 30) return `${Math.floor(sec / 86400)} 天前`;
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${t.getFullYear()}-${pad(t.getMonth() + 1)}-${pad(t.getDate())}`;
}

export function fullTime(iso: string | null | undefined): string {
  if (!iso) return "—";
  const t = new Date(iso);
  if (Number.isNaN(t.getTime())) return iso;
  return t.toLocaleString("zh-CN", { hour12: false });
}

/** Git 状态的简短文字，例如 "main ●3 ↑1 ↓2"；干净的仓库显示 "main ✓" */
export function gitSummary(g: GitInfo | undefined): { branch: string; marks: string; clean: boolean } | null {
  if (!g || !g.isRepo) return null;
  const branch = g.detached ? "(分离)" : g.branch ?? "?";
  const marks = [g.changes ? `●${g.changes}` : "", g.ahead ? `↑${g.ahead}` : "", g.behind ? `↓${g.behind}` : ""]
    .filter(Boolean)
    .join(" ");
  return { branch, marks: marks || "✓", clean: !g.changes && !g.ahead && !g.behind };
}

/** 备注在列表里的预览：多行合成一行，去掉首尾空白。没有备注返回空字符串 */
export function notePreview(notes: string | null | undefined): string {
  return (notes ?? "").trim().replace(/\s*\r?\n\s*/g, " · ").replace(/[ \t]+/g, " ");
}

/** 项目路径与文件浏览器里的相对路径拼成完整的 Windows 路径 */
export function joinPath(root: string, rel: string): string {
  if (!rel) return root;
  return root.replace(/[\\/]+$/, "") + "\\" + rel.replace(/\//g, "\\");
}
