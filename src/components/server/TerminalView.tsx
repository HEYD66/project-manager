// 内置 SSH 终端组件：基于 @xterm/xterm + FitAddon + WebLinksAddon。
// 支持中文 IME、窗口和折叠面板自适应缩放、右键复制/粘贴。
import { Terminal } from "@xterm/xterm";
import { FitAddon } from "@xterm/addon-fit";
import { WebLinksAddon } from "@xterm/addon-web-links";
import "@xterm/xterm/css/xterm.css";
import { listen } from "@tauri-apps/api/event";
import { useEffect, useImperativeHandle, useRef, forwardRef } from "react";
import { api, type ServerTermDataEvent } from "../../api";
import { useThemeInfo } from "../../theme";
import { FONT_MONO } from "../../tokens";

export interface TerminalHandle {
  fit: () => void;
  focus: () => void;
  clear: () => void;
}

/** 暖炭黑终端配色：与暖色柔和界面协调，浅色/深色模式下均保持高对比度与护眼观感 */
function buildTermTheme(dark: boolean, accent: string) {
  return {
    background: dark ? "#191512" : "#241f1c",
    foreground: "#f2ebe4",
    cursor: accent,
    cursorAccent: "#191512",
    selectionBackground: "rgba(232, 97, 26, 0.34)",
    black: "#2b241f",
    red: "#e86a76",
    green: "#5dc491",
    yellow: "#e6b84c",
    blue: "#6ea4d8",
    magenta: "#c28bd6",
    cyan: "#5cc2c2",
    white: "#e8dfd7",
    brightBlack: "#7b6e64",
    brightRed: "#f58a94",
    brightGreen: "#80d9ac",
    brightYellow: "#f2cc72",
    brightBlue: "#90bde8",
    brightMagenta: "#d6a8e8",
    brightCyan: "#82d9d9",
    brightWhite: "#fffaf5",
  };
}

export const TerminalView = forwardRef<
  TerminalHandle,
  {
    sessionId: string;
    active: boolean;
    layoutKey: string;
  }
>(function TerminalView({ sessionId, active, layoutKey }, ref) {
  const { dark, accent } = useThemeInfo();
  const hostRef = useRef<HTMLDivElement>(null);
  const termRef = useRef<Terminal | null>(null);
  const fitRef = useRef<FitAddon | null>(null);

  useImperativeHandle(ref, () => ({
    fit: () => {
      try {
        fitRef.current?.fit();
        const t = termRef.current;
        if (t) api.serverTermResize(sessionId, t.cols, t.rows).catch(() => {});
      } catch {
        // 隐藏态下 fit 可能抛错，忽略
      }
    },
    focus: () => termRef.current?.focus(),
    clear: () => termRef.current?.clear(),
  }));

  useEffect(() => {
    const el = hostRef.current;
    if (!el) return;

    const term = new Terminal({
      fontFamily: FONT_MONO,
      fontSize: 13.5,
      lineHeight: 1.28,
      cursorBlink: true,
      cursorStyle: "bar",
      scrollback: 5000,
      allowProposedApi: false,
      theme: buildTermTheme(dark, accent),
    });
    const fitAddon = new FitAddon();
    const linksAddon = new WebLinksAddon((_, uri) => {
      api.openUrl(uri).catch(() => {});
    });
    term.loadAddon(fitAddon);
    term.loadAddon(linksAddon);
    term.open(el);
    termRef.current = term;
    fitRef.current = fitAddon;

    const doFit = () => {
      if (el.offsetWidth < 40 || el.offsetHeight < 40) return;
      try {
        fitAddon.fit();
        api.serverTermResize(sessionId, term.cols, term.rows).catch(() => {});
      } catch {
        // 忽略隐藏时尺寸异常
      }
    };

    const initTimer = setTimeout(doFit, 30);

    const dataSub = term.onData((data) => {
      api.serverTermWrite(sessionId, data).catch(() => {});
    });

    // 支持 Ctrl+Shift+C 复制、Ctrl+Shift+V 粘贴（避免与 Ctrl+C 中断信号冲突）
    term.attachCustomKeyEventHandler((ev) => {
      if (ev.type === "keydown" && ev.ctrlKey && ev.shiftKey) {
        const k = ev.key.toLowerCase();
        if (k === "c") {
          const sel = term.getSelection();
          if (sel) {
            navigator.clipboard.writeText(sel).catch(() => {});
            term.clearSelection();
          }
          return false;
        }
        if (k === "v") {
          navigator.clipboard
            .readText()
            .then((clip) => {
              if (clip) api.serverTermWrite(sessionId, clip).catch(() => {});
            })
            .catch(() => {});
          return false;
        }
      }
      return true;
    });

    // 右键智能复制 / 粘贴
    const onContextMenu = async (e: MouseEvent) => {
      e.preventDefault();
      const sel = term.getSelection();
      if (sel) {
        await navigator.clipboard.writeText(sel).catch(() => {});
        term.clearSelection();
      } else {
        const clip = await navigator.clipboard.readText().catch(() => "");
        if (clip) api.serverTermWrite(sessionId, clip).catch(() => {});
      }
    };
    el.addEventListener("contextmenu", onContextMenu);

    let resizeTimer: ReturnType<typeof setTimeout> | null = null;
    const ro = new ResizeObserver(() => {
      if (resizeTimer) clearTimeout(resizeTimer);
      resizeTimer = setTimeout(doFit, 60);
    });
    ro.observe(el);

    const unlistenPromise = listen<ServerTermDataEvent>("server-term-data", (ev) => {
      if (ev.payload.sessionId === sessionId) {
        term.write(ev.payload.data);
      }
    });

    return () => {
      clearTimeout(initTimer);
      if (resizeTimer) clearTimeout(resizeTimer);
      ro.disconnect();
      el.removeEventListener("contextmenu", onContextMenu);
      dataSub.dispose();
      unlistenPromise.then((f) => f());
      term.dispose();
      termRef.current = null;
      fitRef.current = null;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [sessionId]);

  useEffect(() => {
    if (termRef.current) {
      termRef.current.options.theme = buildTermTheme(dark, accent);
    }
  }, [dark, accent]);

  useEffect(() => {
    if (!active) return;
    const t = setTimeout(() => {
      try {
        fitRef.current?.fit();
        const term = termRef.current;
        if (term) {
          api.serverTermResize(sessionId, term.cols, term.rows).catch(() => {});
          term.focus();
        }
      } catch {
        // 忽略
      }
    }, 50);
    return () => clearTimeout(t);
  }, [active, layoutKey, sessionId]);

  return <div ref={hostRef} className="srv-term-host" />;
});
