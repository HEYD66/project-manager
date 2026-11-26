import { getCurrentWindow } from "@tauri-apps/api/window";
import { Spin } from "antd";
import { Component, lazy, StrictMode, Suspense, type ErrorInfo, type ReactNode } from "react";
import { createRoot } from "react-dom/client";
import { QuickSearch } from "./pages/QuickSearch";
import { StoreProvider } from "./store";
import { Themed } from "./theme";
import "./styles.css";

// 主窗口按需加载（里面包含 Monaco 编辑器），快速搜索小窗不需要
const MainApp = lazy(() => import("./MainWithEditor"));

const isQuick = getCurrentWindow().label === "quick";
document.documentElement.dataset.window = isQuick ? "quick" : "main";

// 发布版禁用浏览器默认右键菜单（我们有自己的右键菜单）
window.addEventListener("contextmenu", (e) => {
  const t = e.target as HTMLElement;
  if (!(t.tagName === "INPUT" || t.tagName === "TEXTAREA")) e.preventDefault();
});

/** 界面渲染出错时显示错误和“重新加载”，不再只剩一个空白窗口。不用 Ant Design，出错的可能就是它。 */
class CrashGuard extends Component<{ children: ReactNode }, { error: Error | null }> {
  state = { error: null as Error | null };
  static getDerivedStateFromError(error: Error) {
    return { error };
  }
  componentDidCatch(error: Error, info: ErrorInfo) {
    const w = window as unknown as { __reportError?: (m: string) => void };
    w.__reportError?.(`[react] ${error.stack ?? error.message}\n组件位置：${info.componentStack ?? ""}`);
  }
  render() {
    const e = this.state.error;
    if (!e) return this.props.children;
    return (
      <div className="crash-guard">
        <div className="crash-title">界面出错了</div>
        <div className="crash-hint">数据没有受影响。可以先重新加载；如果反复出现，把下面的内容发给开发者。</div>
        <button onClick={() => location.reload()}>重新加载</button>
        <pre>{`${e.stack ?? e.message}`}</pre>
      </div>
    );
  }
}

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <CrashGuard>
      <StoreProvider withGit={!isQuick}>
        <Themed quick={isQuick}>
          {isQuick ? (
            <QuickSearch />
          ) : (
            <Suspense fallback={<Spin style={{ display: "block", marginTop: 120 }} />}>
              <MainApp />
            </Suspense>
          )}
        </Themed>
      </StoreProvider>
    </CrashGuard>
  </StrictMode>,
);
