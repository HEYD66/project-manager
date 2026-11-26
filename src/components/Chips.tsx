// 小部件：状态圆点、小标签、快捷键键帽。
// 状态用一个小圆点表示；标签是圆角小色块，用 face 选一种颜色（不跟主题色走），
// 同一类信息用同一种颜色：分类黄、技术栈蓝、标签橘、分支青。
import { Tag } from "antd";
import type { TagProps } from "antd";
import type { ReactNode } from "react";
import type { Status } from "../api";
import type { Face } from "../tokens";

export type Tone = "ok" | "warn" | "err" | "accent" | "neutral";

export const STATUS_TONE: Record<Status, Tone> = { active: "ok", paused: "warn", archived: "neutral" };

/** Git 文件状态对应的三角颜色 */
export const FILE_TONE: Record<string, Tone> = { A: "ok", M: "warn", D: "err", R: "accent", C: "accent", T: "neutral", "?": "ok", U: "err" };

export function Dot({ tone = "neutral" }: { tone?: Tone }) {
  return <span className={`dot dot-${tone}`} />;
}

/** 小标签；dot 给出前面的状态圆点，accent 用于“当前筛选条件”这类需要强调的标签，face 是标签颜色 */
export function Chip({ dot, accent, face, className, children, ...rest }: TagProps & { dot?: Tone; accent?: boolean; face?: Face }) {
  return (
    <Tag {...rest} className={["chip", accent ? "chip-accent" : "", face ? `chip-${face}` : "", className ?? ""].join(" ").trim()}>
      {dot && <Dot tone={dot} />}
      {children}
    </Tag>
  );
}

export function Kbd({ children }: { children: ReactNode }) {
  return <kbd className="kbd">{children}</kbd>;
}
