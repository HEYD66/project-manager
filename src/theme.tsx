// 主题：深浅色、主题色（默认暖橘，也可以跟随 Windows 强调色）、动画（跟随系统“减少动画”设置）。
// 界面风格是暖色柔和，所有数值来自 tokens.ts：这里把它们交给 Ant Design，同时写成 <html> 上的 CSS 变量给 styles.css 用。
// 主题色进强调的令牌（链接、焦点、勾选、选中行、进度）；主按钮固定用深石板色，底色、卡片、标签色固定不变。
import { App as AntApp, ConfigProvider, theme } from "antd";
import type { ThemeConfig } from "antd";
import zhCN from "antd/locale/zh_CN";
import { invoke } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { createContext, useContext, useEffect, useMemo, useState, type ReactNode } from "react";
import { useStore, useSystemDark } from "./store";
import { alpha, BRAND, CONTROL, cssVars, FONT_MONO, FONT_SANS, FONT_SIZE, FONT_WEIGHT, MOTION, PALETTE, RADIUS, SIDE, WARM_ACCENT } from "./tokens";

export const DEFAULT_ACCENT = WARM_ACCENT;

interface Appearance {
  mica: boolean;
  accent: string | null;
  build: number;
  /** Windows 的应用模式是否为深色（从注册表读，不受程序设置的窗口主题影响） */
  systemDark: boolean;
}

function useMedia(q: string): boolean {
  const [v, setV] = useState(() => window.matchMedia(q).matches);
  useEffect(() => {
    const m = window.matchMedia(q);
    const on = (e: MediaQueryListEvent) => setV(e.matches);
    m.addEventListener("change", on);
    return () => m.removeEventListener("change", on);
  }, [q]);
  return v;
}

/** 读取系统外观；窗口获得焦点时、以及每 15 秒再读一次，系统里改了深浅色或强调色能跟着变 */
function useAppearance(): Appearance | null {
  const [a, setA] = useState<Appearance | null>(null);
  useEffect(() => {
    const load = () =>
      invoke<Appearance>("system_appearance")
        .then((n) =>
          // 内容没变时不更新，避免无意义的重新渲染
          setA((old) => (old && old.mica === n.mica && old.accent === n.accent && old.systemDark === n.systemDark ? old : n)),
        )
        .catch(() => setA((old) => old ?? { mica: false, accent: null, build: 0, systemDark: false }));
    load();
    const timer = setInterval(load, 15000);
    const un = getCurrentWindow().onFocusChanged(({ payload }) => payload && load());
    return () => {
      clearInterval(timer);
      un.then((f) => f());
    };
  }, []);
  return a;
}

/** 太暗或太亮的强调色在深色 / 浅色界面上看不清，做一点修正 */
function usableAccent(hex: string, dark: boolean): string {
  const m = /^#?([0-9a-f]{6})$/i.exec(hex.trim());
  if (!m) return DEFAULT_ACCENT;
  const n = parseInt(m[1], 16);
  let [r, g, b] = [(n >> 16) & 255, (n >> 8) & 255, n & 255];
  const lum = (0.299 * r + 0.587 * g + 0.114 * b) / 255;
  const mix = (t: number, to: number) => {
    r = Math.round(r + (to - r) * t);
    g = Math.round(g + (to - g) * t);
    b = Math.round(b + (to - b) * t);
  };
  if (dark && lum < 0.35) mix(0.35, 255);
  if (!dark && lum > 0.75) mix(0.4, 0);
  return `#${[r, g, b].map((x) => x.toString(16).padStart(2, "0")).join("")}`;
}

export interface ThemeInfo {
  dark: boolean;
  /** 实际使用的强调色（已按深浅色修正） */
  accent: string;
  /** 主窗口有没有系统 Mica（Windows 11 才有） */
  mica: boolean;
  /** 半透明外观是否实际生效（开关打开且有 Mica） */
  glass: boolean;
}
const ThemeInfoCtx = createContext<ThemeInfo>({ dark: false, accent: DEFAULT_ACCENT, mica: false, glass: false });
/** 程序实际的深浅色和强调色（Monaco、Git 提交图这类不走 Ant Design 主题的地方用） */
export const useThemeInfo = () => useContext(ThemeInfoCtx);

export function Themed({ children, quick }: { children: ReactNode; quick?: boolean }) {
  const { settings } = useStore();
  const mediaDark = useSystemDark();
  const reduceMotion = useMedia("(prefers-reduced-motion: reduce)");
  const appearance = useAppearance();
  const pref = settings?.theme ?? "system";
  // 系统深浅色以注册表为准；还没读到时先用网页的判断
  const sysDark = appearance ? appearance.systemDark : mediaDark;
  const dark = pref === "dark" || (pref === "system" && sysDark);
  const accentPref = settings?.accent ?? "system";
  const rawAccent = accentPref === "system" ? appearance?.accent ?? DEFAULT_ACCENT : accentPref;
  const accent = usableAccent(rawAccent, dark);
  const p = dark ? PALETTE.dark : PALETTE.light;
  const sp = dark ? SIDE.dark : SIDE.light;
  // 半透明：窗口底材是系统 Mica，前端只把对应区域的背景改成半透明。快速搜索小窗不是透明窗口，不参与
  const mica = !quick && !!appearance?.mica;
  const glass = mica && (settings?.glass ?? true);

  // 窗口标题栏跟着程序实际的深浅色走（只在深浅色真正变化时调用）
  const settingsLoaded = !!settings;
  useEffect(() => {
    if (!quick && settingsLoaded && appearance) invoke("set_window_theme", { dark }).catch(() => {});
  }, [dark, quick, settingsLoaded, appearance === null]); // eslint-disable-line react-hooks/exhaustive-deps

  const root = document.documentElement;
  root.dataset.theme = dark ? "dark" : "light";
  root.dataset.motion = reduceMotion ? "reduce" : "full";
  root.dataset.glass = glass ? "1" : "0";
  const vars = useMemo(() => cssVars(p, accent, sp, dark), [p, accent, sp, dark]);
  for (const [k, v] of Object.entries(vars)) root.style.setProperty(k, v);

  const cfg = useMemo<ThemeConfig>(() => {
    const accentSoft = alpha(accent, dark ? 0.16 : 0.1);
    // 主按钮：浅色下深石板底白字，深色下浅暖灰底深色字
    const ink = dark
      ? { bg: BRAND.paper, hover: BRAND.paperHover, active: BRAND.paperActive, text: "#221c18" }
      : { bg: BRAND.slate, hover: BRAND.slateHover, active: BRAND.slateActive, text: "#ffffff" };
    return {
      algorithm: dark ? theme.darkAlgorithm : theme.defaultAlgorithm,
      token: {
        colorPrimary: accent,
        colorInfo: accent,
        colorLink: accent,
        colorSuccess: p.success,
        colorWarning: p.warning,
        colorError: p.error,
        // 半透明时外层背景透明，让系统 Mica 透出来（颜色覆层在 styles.css 里）
        colorBgLayout: glass ? "transparent" : p.bg0,
        colorBgContainer: p.bg1,
        colorBgElevated: p.bg3,
        colorBgSpotlight: p.tooltip,
        colorBgMask: p.mask,
        colorBorder: p.lineStrong,
        colorBorderSecondary: p.line,
        colorSplit: p.line,
        colorText: p.text1,
        colorTextSecondary: p.text2,
        colorTextTertiary: p.text3,
        colorTextDescription: p.text2,
        colorTextPlaceholder: p.text3,
        colorTextHeading: p.text1,
        colorFillAlter: p.band,
        controlItemBgHover: p.hover,
        controlItemBgActive: accentSoft,
        controlItemBgActiveHover: alpha(accent, 0.16),
        controlOutline: alpha(accent, 0.3),
        fontFamily: FONT_SANS,
        fontFamilyCode: FONT_MONO,
        fontSize: FONT_SIZE.md,
        fontSizeSM: FONT_SIZE.sm,
        fontSizeLG: FONT_SIZE.lg,
        fontSizeHeading3: 20,
        fontSizeHeading4: 16,
        fontSizeHeading5: 14,
        fontWeightStrong: FONT_WEIGHT.strong,
        borderRadius: RADIUS.sm,
        borderRadiusSM: RADIUS.xs,
        borderRadiusXS: 4,
        borderRadiusLG: RADIUS.md,
        borderRadiusOuter: 4,
        controlHeight: CONTROL.md,
        controlHeightSM: CONTROL.sm,
        controlHeightLG: CONTROL.lg,
        lineWidthFocus: 2,
        motion: !reduceMotion,
        motionDurationFast: `${MOTION.fast}s`,
        motionDurationMid: `${MOTION.mid}s`,
        motionDurationSlow: `${MOTION.slow}s`,
        motionEaseInOut: MOTION.ease,
        motionEaseOut: MOTION.ease,
        boxShadow: p.shadowFloat,
        boxShadowSecondary: p.shadowFloat,
        boxShadowTertiary: p.shadowCard,
        wireframe: false,
      },
      components: {
        Layout: { siderBg: "transparent", lightSiderBg: "transparent", headerBg: "transparent", bodyBg: "transparent" },
        Table: {
          colorBgContainer: "transparent",
          headerBg: p.band,
          headerColor: p.text1,
          headerSplitColor: "transparent",
          borderColor: p.line,
          rowHoverBg: p.hover,
          rowSelectedBg: alpha(accent, 0.08),
          rowSelectedHoverBg: alpha(accent, 0.12),
          // 正在排序的列：默认颜色是从背景色推算的，背景透明时会变成黑色，这里显式指定
          headerSortActiveBg: p.bandStrong,
          headerSortHoverBg: p.bandStrong,
          fixedHeaderSortActiveBg: p.bandStrong,
          bodySortBg: dark ? "rgba(255,220,190,0.025)" : "rgba(120,72,40,0.02)",
          footerBg: "transparent",
          cellPaddingBlockSM: 7,
          cellPaddingInlineSM: 8,
        },
        Card: { colorBgContainer: p.bg2, headerBg: "transparent", headerFontSize: FONT_SIZE.md, headerFontSizeSM: FONT_SIZE.md },
        Tree: { colorBgContainer: "transparent", nodeHoverBg: p.hover, nodeSelectedBg: p.active },
        Segmented: {
          trackBg: p.band,
          trackPadding: 2,
          itemColor: p.text2,
          itemHoverColor: p.text1,
          itemHoverBg: p.hover,
          itemSelectedBg: p.bg2,
          itemSelectedColor: p.text1,
          borderRadius: RADIUS.sm,
          borderRadiusSM: RADIUS.xs,
        },
        Tabs: { cardBg: "transparent", itemColor: p.text2, itemHoverColor: p.text1, itemSelectedColor: p.text1, inkBarColor: accent, titleFontSize: FONT_SIZE.md },
        Modal: { contentBg: p.bg3, headerBg: "transparent", footerBg: "transparent", titleFontSize: 15, borderRadiusLG: RADIUS.lg },
        Drawer: { colorBgElevated: p.bg3 },
        Tag: { defaultBg: p.band, defaultColor: p.text2 },
        Button: {
          colorPrimary: ink.bg,
          colorPrimaryHover: ink.hover,
          colorPrimaryActive: ink.active,
          colorTextLightSolid: ink.text,
          primaryShadow: dark ? "none" : "0 2px 6px rgba(61, 70, 81, 0.22)",
          defaultShadow: "none",
          dangerShadow: "none",
          fontWeight: FONT_WEIGHT.strong,
          defaultBg: p.bg2,
          defaultBorderColor: p.lineStrong,
          defaultColor: p.text1,
          // 默认按钮悬停：描边深一档、底色微微发暖，不变成强调色
          defaultHoverBg: dark ? "#322a24" : "#fffaf6",
          defaultHoverBorderColor: dark ? "#5a4c41" : "#d8c8bb",
          defaultHoverColor: p.text1,
          defaultActiveBg: p.band,
          defaultActiveBorderColor: dark ? "#6a5a4d" : "#cbb8a8",
          defaultActiveColor: p.text1,
          textHoverBg: p.hover,
          textTextHoverColor: p.text1,
        },
        Input: {
          colorBgContainer: p.bg2,
          hoverBorderColor: p.text3,
          activeBorderColor: accent,
          activeShadow: `0 0 0 1px ${accent}`,
        },
        InputNumber: { colorBgContainer: p.bg2, activeShadow: `0 0 0 1px ${accent}` },
        Select: {
          colorBgContainer: p.bg2,
          activeOutlineColor: alpha(accent, 0.2),
          optionSelectedBg: accentSoft,
          optionSelectedColor: p.text1,
          optionSelectedFontWeight: FONT_WEIGHT.strong,
          optionActiveBg: p.hover,
        },
        AutoComplete: { colorBgContainer: p.bg2 },
        Dropdown: { paddingBlock: 6, controlPaddingHorizontal: 10 },
        Menu: { itemBorderRadius: RADIUS.xs, itemHoverBg: p.hover, itemSelectedBg: accentSoft },
        Descriptions: { labelBg: p.band, labelColor: p.text2 },
        Breadcrumb: { itemColor: p.text2, lastItemColor: p.text1, linkColor: p.text2, linkHoverColor: p.text1, separatorColor: p.text3 },
        Checkbox: { colorBorder: p.text3 },
        Progress: { remainingColor: p.band },
        Tooltip: { colorTextLightSolid: "#ffffff" },
        Popover: { colorBgElevated: p.bg3 },
        Alert: { withDescriptionPadding: "12px 16px" },
        Switch: { handleShadow: "0 1px 2px rgba(0, 0, 0, 0.2)" },
      },
    };
  }, [dark, accent, p, reduceMotion, glass]);

  const info = useMemo(() => ({ dark, accent, mica, glass }), [dark, accent, mica, glass]);

  return (
    <ThemeInfoCtx.Provider value={info}>
      <ConfigProvider locale={zhCN} theme={cfg}>
        <AntApp className="ant-app-root">{children}</AntApp>
      </ConfigProvider>
    </ThemeInfoCtx.Provider>
  );
}
