// 运行环境页：电脑上装了哪些开发环境和系统组件、敲命令用的是哪个版本、被哪些项目用到、能不能删，以及清理。
// 扫描结果留在模块里，切到别的页面再回来不用重新扫；大小在后台算，算好一项更新一项。
import { Alert, App, Button, Space, Spin, Tabs, Tooltip } from "antd";
import { ReloadOutlined } from "@ant-design/icons";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { api, errText, type EnvInstall, type EnvKind, type EnvScan, type EnvSize } from "../api";
import { EnvCleanup } from "../components/env/EnvCleanup";
import { EnvCommands } from "../components/env/EnvCommands";
import { EnvInstalls } from "../components/env/EnvInstalls";
import { EnvOverview } from "../components/env/EnvOverview";
import { FixModal } from "../components/env/FixModal";
import { EnvCtx, reclaimable, type EnvCtxValue, type EnvTab } from "../components/env/shared";
import { fullTime, humanSize, relativeTime } from "../lib/format";
import { useStore } from "../store";

let cached: EnvScan | null = null;
let lastTab: EnvTab = "overview";
const listeners = new Set<(s: EnvScan) => void>();

function applySize(s: EnvScan, { id, bytes }: EnvSize): EnvScan {
  const fill = <T extends { id: string; bytes: number | null }>(x: T) => (x.id === id ? { ...x, bytes } : x);
  return { ...s, installs: s.installs.map(fill), caches: s.caches.map(fill), artifacts: s.artifacts.map(fill), stale: s.stale.map(fill), testDirs: s.testDirs.map(fill) };
}

/** 别的页面删过文件夹以后调用：下次打开运行环境页重新扫描，不显示已经删掉的东西 */
export function forgetEnvScan() {
  cached = null;
}

/** 后台补算大小；离开页面也继续算，结果写进模块缓存 */
function startSizes() {
  api
    .envSizes((size) => {
      if (!cached) return;
      cached = applySize(cached, size);
      listeners.forEach((f) => f(cached!));
    })
    .catch(() => {});
}

export function EnvPage() {
  const { projects } = useStore();
  const { message, modal } = App.useApp();
  const [scan, setScan] = useState<EnvScan | null>(cached);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [tab, setTabState] = useState<EnvTab>(lastTab);
  const setTab = useCallback((t: EnvTab) => {
    lastTab = t;
    setTabState(t);
  }, []);
  const [kind, setKind] = useState<EnvKind | "all">("all");
  const [fixId, setFixId] = useState<string | null>(null);
  const mounted = useRef(true);

  useEffect(() => {
    mounted.current = true;
    listeners.add(setScan);
    return () => {
      mounted.current = false;
      listeners.delete(setScan);
    };
  }, []);

  const reload = useCallback(async () => {
    setLoading(true);
    setError(null);
    try {
      cached = await api.envScan();
      if (mounted.current) setScan(cached);
      startSizes();
    } catch (e) {
      if (mounted.current) setError(errText(e));
    } finally {
      if (mounted.current) setLoading(false);
    }
  }, []);

  useEffect(() => {
    if (!cached) reload();
  }, [reload]);

  const askUninstall = useCallback(
    (it: EnvInstall) => {
      const u = it.uninstall;
      if (!u) return;
      // 确认框渲染在导航上下文之外，这里只显示项目名，不做成链接
      const users = it.usedBy.map((x) => projects.find((p) => p.id === x.projectId)?.name).filter((n) => !!n);
      modal.confirm({
        title: `卸载 ${it.name}？`,
        width: 560,
        okText: "开始卸载",
        okButtonProps: { danger: true },
        cancelText: "取消",
        content: (
          <Space orientation="vertical" style={{ width: "100%" }}>
            {users.length > 0 && (
              <Alert
                type="warning"
                showIcon
                title={`有 ${users.length} 个项目在用它，卸载后它们可能运行不了`}
                description={users.join("、")}
              />
            )}
            <div className="env-meta mono">{it.path}</div>
            <div>
              {!!it.bytes && `占用 ${humanSize(it.bytes)}。`}
              {it.adviceText}
            </div>
            <div className="muted-small">
              {u.kind === "vsInstaller"
                ? /^(vs|buildtools)\b/.test(it.id)
                  ? `会打开 Visual Studio Installer：在列表里找到装在 ${it.path} 的那一套，点“更多”→“卸载”。完成后回到这里点“重新扫描”。`
                  : "会打开 Visual Studio Installer：在用到它的那一套上点“修改”，取消勾选对应的工作负载，再点右下角的“修改”。完成后回到这里点“重新扫描”。"
                : u.kind === "pymanager"
                  ? "会用 Python 安装管理器卸载（pymanager uninstall），不会弹别的窗口。"
                  : u.kind === "rustup"
                    ? "会运行 rustup self uninstall，删除 Rust 工具链和 cargo 装的所有程序。"
                    : "会打开它自己的卸载程序，按提示完成即可。"}
              {u.needsAdmin && "卸载程序会请求管理员权限。"}
            </div>
          </Space>
        ),
        onOk: async () => {
          if (u.kind === "vsInstaller") {
            try {
              await api.envUninstall(it.id);
              message.info("已打开 Visual Studio Installer，改完后回到这里点“重新扫描”");
            } catch (e) {
              message.error(errText(e));
            }
            return;
          }
          const hide = message.loading(`正在等${it.name}的卸载程序结束…`, 0);
          try {
            const done = await api.envUninstall(it.id);
            hide();
            if (done) message.success(`${it.name} 已卸载`);
            else message.info(`卸载程序已关闭，${it.name} 还在。可能取消了，也可能还没卸载完，稍后点“重新扫描”看看`, 6);
            await reload();
          } catch (e) {
            hide();
            message.error(errText(e));
          }
        },
      });
    },
    [modal, message, reload, projects],
  );

  const ctx = useMemo<EnvCtxValue | null>(
    () =>
      scan && {
        scan,
        reload,
        openFix: setFixId,
        askUninstall,
        goTab: (t, k) => {
          setTab(t);
          if (t === "installs") setKind(k ?? "all");
        },
      },
    [scan, reload, askUninstall, setTab],
  );

  if (!scan) {
    return (
      <div className="page-scroll env-page">
        {error ? (
          <Alert
            type="error"
            showIcon
            title="扫描失败"
            description={error}
            action={
              <Button size="small" onClick={reload}>
                重试
              </Button>
            }
          />
        ) : (
          <div className="env-loading">
            <Spin />
            <div>正在扫描电脑上的运行环境…</div>
            <div className="muted-small">读取已安装程序列表、PATH 和各个命令的版本，只读不改，通常几秒钟。</div>
          </div>
        )}
      </div>
    );
  }

  const reclaim = reclaimable(scan);

  return (
    <EnvCtx.Provider value={ctx}>
      <div className="page-scroll env-page">
        {error && <Alert type="error" showIcon closable title={`重新扫描失败：${error}`} style={{ marginBottom: 12 }} />}
        <Tabs
          activeKey={tab}
          onChange={(k) => setTab(k as EnvTab)}
          tabBarExtraContent={
            <Space>
              <Tooltip title={fullTime(scan.scannedAt)}>
                <span className="muted-small">扫描于 {relativeTime(scan.scannedAt)}</span>
              </Tooltip>
              <Button icon={<ReloadOutlined />} loading={loading} onClick={reload}>
                重新扫描
              </Button>
            </Space>
          }
          items={[
            { key: "overview", label: scan.issues.length ? `概览 · ${scan.issues.length} 个问题` : "概览", children: <EnvOverview /> },
            { key: "installs", label: "已安装", children: <EnvInstalls kind={kind} onKind={setKind} /> },
            { key: "commands", label: "命令与 PATH", children: <EnvCommands /> },
            { key: "cleanup", label: `清理 · 可腾出 ${humanSize(reclaim.bytes)}`, children: <EnvCleanup /> },
          ]}
        />
      </div>
      <FixModal fixId={fixId} onClose={() => setFixId(null)} onDone={reload} />
    </EnvCtx.Provider>
  );
}
