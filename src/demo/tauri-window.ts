// 演示模式下替代 @tauri-apps/api/window。地址带 ?quick=1 时扮演快速搜索小窗。
const quick = new URLSearchParams(location.search).has("quick");
document.title = quick ? "快速搜索（演示）" : "项目管理器（演示）";

if (quick) {
  // 浏览器里没有独立的小窗：把小窗内容放在页面中间，大小接近真实小窗
  const style = document.createElement("style");
  style.textContent = `
    :root[data-window="quick"] body { background: #6b6f78; display: flex; justify-content: center; padding-top: 12vh; box-sizing: border-box; }
    html[data-window="quick"] #root { width: 640px; height: 420px; flex: none; }
    html[data-window="quick"] .quick-root { height: 100%; box-shadow: 0 16px 48px rgba(0, 0, 0, 0.35); }
  `;
  document.head.appendChild(style);
} else {
  // 浏览器里没有系统 Mica：半透明外观打开时，在页面最底下画一张假的桌面壁纸（纯 CSS 色块），
  // 再盖一层接近 Mica 的灰白/深灰调和色，模拟真实窗口透出来的效果
  const style = document.createElement("style");
  style.textContent = `
    html[data-window="main"][data-glass="1"] body::before {
      content: ""; position: fixed; inset: 0; z-index: -1; pointer-events: none;
      --mica-tint: rgba(243, 243, 243, 0.7);
      background:
        linear-gradient(var(--mica-tint), var(--mica-tint)),
        radial-gradient(55% 75% at 12% 18%, #2f7ae5 0, transparent 72%),
        radial-gradient(45% 60% at 88% 22%, #b05ce6 0, transparent 70%),
        radial-gradient(60% 55% at 55% 100%, #12a594 0, transparent 72%),
        linear-gradient(135deg, #1d3d8f, #0d6b62);
    }
    html[data-window="main"][data-glass="1"][data-theme="dark"] body::before { --mica-tint: rgba(32, 32, 32, 0.78); }
  `;
  document.head.appendChild(style);
}

const noop = async () => {};

export function getCurrentWindow() {
  return {
    label: quick ? "quick" : "main",
    onFocusChanged: async (_cb: (e: { payload: boolean }) => void) => () => {},
    onResized: async (_cb: () => void) => () => {},
    isMaximized: async () => false,
    minimize: noop,
    toggleMaximize: noop,
    close: noop,
    show: noop,
    hide: noop,
    setFocus: noop,
    unminimize: noop,
  };
}
