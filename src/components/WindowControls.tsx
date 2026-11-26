import { useEffect, useState } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";

// Segoe Fluent Icons 里系统标题栏用的字形
const GLYPH = { min: "\uE921", max: "\uE922", restore: "\uE923", close: "\uE8BB" };

/** 主窗口没有系统标题栏（tauri.conf.json 里 decorations: false），最小化、最大化、关闭按钮画在顶栏最右边。 */
export function WindowControls() {
  const [maximized, setMaximized] = useState(false);
  const [active, setActive] = useState(true);

  useEffect(() => {
    const w = getCurrentWindow();
    const sync = () => w.isMaximized().then(setMaximized, () => {});
    sync();
    const unResize = w.onResized(sync);
    const unFocus = w.onFocusChanged(({ payload }) => setActive(payload));
    return () => {
      unResize.then((f) => f());
      unFocus.then((f) => f());
    };
  }, []);

  const w = getCurrentWindow();
  return (
    <div className="win-controls" data-active={active ? "1" : "0"}>
      <button type="button" tabIndex={-1} className="win-btn" title="最小化" onClick={() => w.minimize()}>
        {GLYPH.min}
      </button>
      <button type="button" tabIndex={-1} className="win-btn" title={maximized ? "向下还原" : "最大化"} onClick={() => w.toggleMaximize()}>
        {maximized ? GLYPH.restore : GLYPH.max}
      </button>
      <button type="button" tabIndex={-1} className="win-btn win-close" title="关闭" onClick={() => w.close()}>
        {GLYPH.close}
      </button>
    </div>
  );
}
