// 设计令牌：界面风格是“暖色柔和”——奶油白底、右上角一团淡橘光晕、内容放在大圆角的半透明白卡片上，
// 细边框 + 很淡的模糊投影；主按钮是深石板色，暖橘只用在当前项、进度、状态点、浅橘小按钮这类强调的地方。
// 这里是唯一的数值来源：theme.tsx 用它生成 Ant Design 主题，同时写成 <html> 上的 CSS 变量（--bg-0 等），styles.css 只用变量。
//
// 风格色和主题色分工：底色、卡片、线条、标签纸色、主按钮的深石板色固定不变；
// 设置里的“主题色”（默认暖橘）给强调的东西：侧栏当前项、链接、焦点框、勾选框、选中行、进度条、浅色强调按钮。

export interface Palette {
  /** 窗口底色（奶油白）：侧栏、顶部栏、内容面板外 */
  bg0: string;
  /** 内容面板：盖在光晕上的半透明白卡片 */
  panel: string;
  /** 实色的面板底（Ant Design 的 colorBgContainer） */
  bg1: string;
  /** 面板里的卡片、输入框、默认按钮 */
  bg2: string;
  /** 浮层：右键菜单、下拉、弹窗、抽屉 */
  bg3: string;
  /** 键帽 */
  bgKey: string;
  /** 次一级的底：表头、分段控件底、小色块 */
  band: string;
  /** 正在排序的表头，比 band 再深一点 */
  bandStrong: string;
  /** 卡片视图的卡片：底色、悬停底色、边框、悬停边框 */
  card: string;
  cardHover: string;
  cardEdge: string;
  cardEdgeHover: string;
  text1: string;
  text2: string;
  text3: string;
  /** 细线：表格行分隔、卡片边框 */
  line: string;
  /** 稍明显的线：输入框、按钮描边 */
  lineStrong: string;
  hover: string;
  active: string;
  success: string;
  warning: string;
  error: string;
  /** 状态“归档”等中性标记 */
  neutral: string;
  /** 卡片的淡投影 */
  shadowCard: string;
  /** 浮层投影 */
  shadowFloat: string;
  mask: string;
  /** 窗口底上的两团光晕：右上角、左下角 */
  glow: [string, string];
  /** 提示气泡底色 */
  tooltip: string;
  /** 小标签的四种颜色：[底色, 文字色] */
  tint: Record<Face, [string, string]>;
  /** 半透明外观：窗口底色覆层（下面是系统 Mica） */
  glassWin: string;
  /** 半透明外观：内容面板 */
  glassPanel: string;
  /** 半透明外观：浮层的磨砂底色 */
  glassFloat: string;
}

export type Face = "blue" | "orange" | "yellow" | "teal";

/** 品牌色：暖橘是主题色的默认值，深石板是主按钮；两种深浅下都用这一组 */
export const BRAND = {
  orange: "#e8611a",
  slate: "#3d4651",
  slateHover: "#4b5563",
  slateActive: "#2f3741",
  /** 深色界面的主按钮：浅暖灰底、深色字 */
  paper: "#efe7e0",
  paperHover: "#fbf5f0",
  paperActive: "#ddd2c8",
};

export const PALETTE: { dark: Palette; light: Palette } = {
  light: {
    bg0: "#fbf6f2",
    panel: "rgba(255, 255, 255, 0.7)",
    bg1: "#fffdfb",
    bg2: "#ffffff",
    bg3: "#ffffff",
    bgKey: "#f4ece6",
    band: "#f8f1ec",
    bandStrong: "#f1e7df",
    card: "#ffffff",
    cardHover: "#ffffff",
    cardEdge: "#f0e6de",
    cardEdgeHover: "#e6d6c9",
    text1: "#2b231e",
    text2: "#6f635b",
    text3: "#a3978e",
    line: "#f1e8e1",
    lineStrong: "#e6dad0",
    hover: "rgba(120, 72, 40, 0.045)",
    active: "rgba(120, 72, 40, 0.085)",
    success: "#2e9d6b",
    warning: "#c99400",
    error: "#d03b4b",
    neutral: "#b5a99f",
    shadowCard: "0 1px 2px rgba(84, 52, 30, 0.04), 0 6px 18px rgba(84, 52, 30, 0.05)",
    shadowFloat: "0 14px 36px rgba(84, 52, 30, 0.13), 0 2px 6px rgba(84, 52, 30, 0.06)",
    mask: "rgba(43, 35, 30, 0.3)",
    glow: ["rgba(255, 150, 92, 0.38)", "rgba(255, 190, 140, 0.26)"],
    tooltip: "#3d4651",
    tint: {
      blue: ["rgba(84, 110, 150, 0.1)", "#4a6185"],
      orange: ["rgba(232, 97, 26, 0.1)", "#b4511c"],
      yellow: ["rgba(201, 150, 20, 0.13)", "#87660c"],
      teal: ["rgba(46, 140, 110, 0.11)", "#2b7860"],
    },
    glassWin: "rgba(251, 246, 242, 0.55)",
    glassPanel: "rgba(255, 255, 255, 0.6)",
    glassFloat: "rgba(255, 255, 255, 0.84)",
  },
  dark: {
    bg0: "#1a1613",
    panel: "rgba(43, 36, 31, 0.62)",
    bg1: "#221c18",
    bg2: "#2a231e",
    bg3: "#2c2520",
    bgKey: "#362d26",
    band: "#2d2621",
    bandStrong: "#372e27",
    card: "#29221d",
    cardHover: "#2e2621",
    cardEdge: "#382f28",
    cardEdgeHover: "#4c4037",
    text1: "#f3ece6",
    text2: "#bcafa5",
    text3: "#85786e",
    line: "#352c26",
    lineStrong: "#463a31",
    hover: "rgba(255, 220, 190, 0.05)",
    active: "rgba(255, 220, 190, 0.09)",
    success: "#4cc08a",
    warning: "#e6b33a",
    error: "#f06b78",
    neutral: "#7d7067",
    shadowCard: "0 1px 2px rgba(0, 0, 0, 0.22)",
    shadowFloat: "0 16px 40px rgba(0, 0, 0, 0.45), 0 2px 8px rgba(0, 0, 0, 0.3)",
    mask: "rgba(10, 8, 6, 0.6)",
    glow: ["rgba(240, 122, 60, 0.13)", "rgba(240, 150, 90, 0.06)"],
    tooltip: "#3a312a",
    tint: {
      blue: ["rgba(130, 160, 210, 0.14)", "#a9bedf"],
      orange: ["rgba(240, 122, 60, 0.15)", "#f4a06e"],
      yellow: ["rgba(230, 179, 58, 0.14)", "#e9c46a"],
      teal: ["rgba(76, 192, 138, 0.13)", "#7ed3aa"],
    },
    glassWin: "rgba(26, 22, 19, 0.5)",
    glassPanel: "rgba(43, 36, 31, 0.5)",
    glassFloat: "rgba(44, 37, 32, 0.86)",
  },
};

/** 侧栏配色：侧栏不画底色，直接是窗口底；当前项是一块浅色的主题色圆角底 */
export interface SidePalette {
  text: string;
  /** 分组标题、图标、数量 */
  text2: string;
  hover: string;
  /** 分隔线 */
  line: string;
  /** 滚动条（鼠标移到侧栏上才显示） */
  thumb: string;
  /** “路径失效”等警示 */
  danger: string;
}

export const SIDE: { light: SidePalette; dark: SidePalette } = {
  light: {
    text: "#3a302a",
    text2: "#8c8078",
    hover: "rgba(120, 72, 40, 0.06)",
    line: "#eee3da",
    thumb: "rgba(84, 52, 30, 0.2)",
    danger: "#c23646",
  },
  dark: {
    text: "#e9e1da",
    text2: "#9c8f85",
    hover: "rgba(255, 220, 190, 0.06)",
    line: "#352c26",
    thumb: "rgba(255, 255, 255, 0.16)",
    danger: "#f38a94",
  },
};

function sideVars(s: SidePalette): Record<string, string> {
  return {
    "--side-text": s.text,
    "--side-text-2": s.text2,
    "--side-hover": s.hover,
    "--side-line": s.line,
    "--side-thumb": s.thumb,
    "--side-danger": s.danger,
  };
}

/** 强调色的默认值（读不到系统强调色时、以及“自定义”的初始颜色） */
export const WARM_ACCENT = BRAND.orange;

/** Git 提交图的分支线颜色：第 0 条用强调色，其余取几个同样柔和的暖色调 */
export const LANE_COLORS = ["#4a8fb5", "#c99400", "#2e9d6b", "#9a6fb5", "#c25a7a", "#6b7f3a", "#7a8a99"];

// 字体：Inter（只取拉丁字符，见 styles.css 的 @font-face）+ 微软雅黑；等宽字体用于快捷键、路径、哈希、时间
export const FONT_SANS = '"Inter PM", "Microsoft YaHei UI", "Segoe UI Variable Text", "Segoe UI", "PingFang SC", sans-serif';
export const FONT_MONO = '"Cascadia Mono", Consolas, "Microsoft YaHei UI", monospace';

/** 字号：正文 14（中文不小于 14），辅助信息 12 */
export const FONT_SIZE = { xs: 11, sm: 12, md: 14, lg: 16, xl: 20 };

/** 字重：正文 400，标题、按钮、当前项 600 */
export const FONT_WEIGHT = { body: 400, strong: 600 };

/** 圆角：小控件 6、按钮和输入框 8、卡片 12、内容面板和弹窗 16 */
export const RADIUS = { xs: 6, sm: 8, md: 12, lg: 16 };

/** 间距：4 的倍数；--gutter 是内容区左右留白 */
export const SPACE = { 1: 4, 2: 8, 3: 12, 4: 16, 5: 20, 6: 24 };

/** 动效：短、轻，只做淡入和几像素的位移 */
export const MOTION = { fast: 0.12, mid: 0.18, slow: 0.28, ease: "cubic-bezier(0.4, 0, 0.2, 1)" };

/** 控件高度：紧凑 */
export const CONTROL = { sm: 24, md: 30, lg: 36 };

/** #rrggbb + 不透明度 → rgba()，Ant Design 的令牌需要具体颜色值，不能用 color-mix */
export function alpha(hex: string, a: number): string {
  const n = parseInt(hex.replace("#", ""), 16);
  return `rgba(${(n >> 16) & 255}, ${(n >> 8) & 255}, ${n & 255}, ${a})`;
}

/** 把颜色往黑色（t > 0）或白色（t < 0）推一点，用来算浅色底上的强调文字 */
export function shade(hex: string, t: number): string {
  const n = parseInt(hex.replace("#", ""), 16);
  const to = t > 0 ? 0 : 255;
  const k = Math.abs(t);
  const ch = (v: number) => Math.round(v + (to - v) * k);
  return `#${[(n >> 16) & 255, (n >> 8) & 255, n & 255].map((v) => ch(v).toString(16).padStart(2, "0")).join("")}`;
}

/** 写到 <html> 上的 CSS 变量 */
export function cssVars(p: Palette, accent: string, side: SidePalette, dark: boolean): Record<string, string> {
  const vars: Record<string, string> = {
    "--bg-0": p.bg0,
    "--panel": p.panel,
    "--bg-1": p.bg1,
    "--bg-2": p.bg2,
    "--bg-3": p.bg3,
    "--bg-key": p.bgKey,
    "--band": p.band,
    "--band-strong": p.bandStrong,
    "--card": p.card,
    "--card-hover": p.cardHover,
    "--card-edge": p.cardEdge,
    "--card-edge-hover": p.cardEdgeHover,
    "--text-1": p.text1,
    "--text-2": p.text2,
    "--text-3": p.text3,
    "--line": p.line,
    "--line-strong": p.lineStrong,
    "--hover": p.hover,
    "--active": p.active,
    "--ok": p.success,
    "--warn": p.warning,
    "--err": p.error,
    "--neutral": p.neutral,
    "--shadow-card": p.shadowCard,
    "--shadow-float": p.shadowFloat,
    "--glow-1": p.glow[0],
    "--glow-2": p.glow[1],
    "--glass-win": p.glassWin,
    "--glass-panel": p.glassPanel,
    "--glass-float": p.glassFloat,
    ...sideVars(side),
    "--brand": BRAND.orange,
    "--accent": accent,
    "--accent-soft": alpha(accent, dark ? 0.16 : 0.1),
    "--accent-softer": alpha(accent, dark ? 0.09 : 0.06),
    "--accent-line": alpha(accent, 0.4),
    "--accent-text": dark ? shade(accent, -0.25) : shade(accent, 0.12),
    "--font-sans": FONT_SANS,
    "--font-mono": FONT_MONO,
    "--fw": String(FONT_WEIGHT.body),
    "--fw-strong": String(FONT_WEIGHT.strong),
    "--fs-xs": `${FONT_SIZE.xs}px`,
    "--fs-sm": `${FONT_SIZE.sm}px`,
    "--fs-md": `${FONT_SIZE.md}px`,
    "--fs-lg": `${FONT_SIZE.lg}px`,
    "--fs-xl": `${FONT_SIZE.xl}px`,
    "--r-xs": `${RADIUS.xs}px`,
    "--r-sm": `${RADIUS.sm}px`,
    "--r-md": `${RADIUS.md}px`,
    "--r-lg": `${RADIUS.lg}px`,
    "--sp-1": `${SPACE[1]}px`,
    "--sp-2": `${SPACE[2]}px`,
    "--sp-3": `${SPACE[3]}px`,
    "--sp-4": `${SPACE[4]}px`,
    "--sp-6": `${SPACE[6]}px`,
    "--gutter": `${SPACE[5]}px`,
    "--dur-fast": `${MOTION.fast}s`,
    "--dur": `${MOTION.mid}s`,
    "--dur-slow": `${MOTION.slow}s`,
    "--ease": MOTION.ease,
    "--control-h": `${CONTROL.md}px`,
  };
  for (const [face, [bg, fg]] of Object.entries(p.tint)) {
    vars[`--tint-${face}-bg`] = bg;
    vars[`--tint-${face}-fg`] = fg;
  }
  return vars;
}
