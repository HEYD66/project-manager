// 一体化可折叠服务器工作台：主区 SSH 终端 + 左侧/底部可折叠 SFTP 文件面板 + 可折叠实时状态条 + 右侧滑出快捷命令。
import { App, Button, Space, Tooltip } from "antd";
import {
  BorderBottomOutlined,
  BorderLeftOutlined,
  ClearOutlined,
  CodeOutlined,
  DashboardOutlined,
  FolderOpenOutlined,
  LinkOutlined,
  ReloadOutlined,
  WindowsOutlined,
} from "@ant-design/icons";
import { useEffect, useRef, useState } from "react";
import { api, errText, type ServerItem } from "../../api";
import { Dot } from "../Chips";
import { MonitorBar } from "./MonitorBar";
import { SftpPanel } from "./SftpPanel";
import { SnippetDrawer } from "./SnippetDrawer";
import { TerminalView, type TerminalHandle } from "./TerminalView";
import { TunnelDrawer } from "./TunnelDrawer";

export interface OpenSession {
  sessionId: string;
  server: ServerItem;
  initialCwd: string;
  osHint: "linux" | "windows" | "unknown";
  status: "connected" | "disconnected" | "error";
  statusReason: string | null;
}

const PREF_KEY = "pm.server.workspace.pref";

interface WorkspacePref {
  sftpOpen: boolean;
  sftpDock: "left" | "bottom";
  monitorOpen: boolean;
}

function loadPref(): WorkspacePref {
  try {
    const raw = localStorage.getItem(PREF_KEY);
    if (raw) {
      const p = JSON.parse(raw) as Partial<WorkspacePref>;
      return {
        sftpOpen: p.sftpOpen ?? true,
        sftpDock: p.sftpDock === "bottom" ? "bottom" : "left",
        monitorOpen: p.monitorOpen ?? true,
      };
    }
  } catch {
    // 忽略存储读取失败
  }
  return { sftpOpen: true, sftpDock: "left", monitorOpen: true };
}

function savePref(p: WorkspacePref) {
  try {
    localStorage.setItem(PREF_KEY, JSON.stringify(p));
  } catch {
    // 忽略
  }
}

export function ServerWorkspace({
  session,
  active,
  onReconnect,
}: {
  session: OpenSession;
  active: boolean;
  onReconnect: (server: ServerItem, oldSessionId: string) => void;
}) {
  const { message } = App.useApp();
  const termRef = useRef<TerminalHandle>(null);
  const [pref, setPref] = useState<WorkspacePref>(loadPref);
  const [snippetsOpen, setSnippetsOpen] = useState(false);
  const [tunnelsOpen, setTunnelsOpen] = useState(false);
  const [activeTunnels, setActiveTunnels] = useState(0);

  useEffect(() => {
    api
      .serverTunnelList(session.server.id)
      .then((list) => setActiveTunnels(list.filter((t) => t.active).length))
      .catch(() => {});
  }, [session.server.id, session.status]);

  const patchPref = (patch: Partial<WorkspacePref>) => {
    setPref((old) => {
      const next = { ...old, ...patch };
      savePref(next);
      return next;
    });
  };

  const sendSnippet = async (command: string, autoEnter: boolean) => {
    try {
      await api.serverTermWrite(session.sessionId, autoEnter ? `${command}\r` : command);
      termRef.current?.focus();
      message.success(autoEnter ? "已发送并执行" : "已填入终端命令行");
    } catch (e) {
      message.error(errText(e));
    }
  };

  const openExternal = async () => {
    try {
      await api.serverOpenExternalWt(session.server.id);
      message.success(`已在 Windows Terminal 打开 ${session.server.name}`);
    } catch (e) {
      message.error(errText(e));
    }
  };

  const layoutKey = `${pref.sftpOpen ? pref.sftpDock : "none"}-${pref.monitorOpen ? 1 : 0}`;
  const isConnected = session.status === "connected";

  return (
    <div className="srv-workspace">
      <div className="srv-ws-bar">
        <div className="srv-ws-info">
          <Dot tone={isConnected ? "ok" : session.status === "error" ? "err" : "neutral"} />
          <span className="srv-ws-title">{session.server.name}</span>
          <span className="mono muted-small">
            {session.server.username}@{session.server.host}
            {session.server.port !== 22 ? `:${session.server.port}` : ""}
          </span>
          {!isConnected && (
            <span className="srv-ws-disconnected">
              {session.statusReason || "连接已断开"}
            </span>
          )}
        </div>
        <Space size={6}>
          <Tooltip title={pref.sftpOpen ? "折叠 SFTP 文件面板" : "展开 SFTP 文件面板"}>
            <Button
              size="small"
              type={pref.sftpOpen ? "default" : "text"}
              icon={<FolderOpenOutlined />}
              onClick={() => patchPref({ sftpOpen: !pref.sftpOpen })}
            >
              SFTP
            </Button>
          </Tooltip>
          {pref.sftpOpen && (
            <Tooltip title={pref.sftpDock === "left" ? "切换 SFTP 到底部" : "切换 SFTP 到左侧"}>
              <Button
                size="small"
                type="text"
                icon={pref.sftpDock === "left" ? <BorderBottomOutlined /> : <BorderLeftOutlined />}
                onClick={() => patchPref({ sftpDock: pref.sftpDock === "left" ? "bottom" : "left" })}
              />
            </Tooltip>
          )}
          <Tooltip title={pref.monitorOpen ? "折叠状态监控条" : "展开状态监控条"}>
            <Button
              size="small"
              type={pref.monitorOpen ? "default" : "text"}
              icon={<DashboardOutlined />}
              onClick={() => patchPref({ monitorOpen: !pref.monitorOpen })}
            >
              状态
            </Button>
          </Tooltip>
          <Button size="small" icon={<LinkOutlined />} onClick={() => setTunnelsOpen(true)}>
            {activeTunnels > 0 ? `隧道 · ${activeTunnels}` : "隧道"}
          </Button>
          <Button size="small" icon={<CodeOutlined />} onClick={() => setSnippetsOpen(true)}>
            快捷命令
          </Button>
          <Tooltip title="清屏">
            <Button size="small" type="text" icon={<ClearOutlined />} onClick={() => termRef.current?.clear()} />
          </Tooltip>
          <Tooltip title="重新连接">
            <Button
              size="small"
              type={isConnected ? "text" : "primary"}
              icon={<ReloadOutlined />}
              onClick={() => onReconnect(session.server, session.sessionId)}
            >
              {isConnected ? undefined : "重连"}
            </Button>
          </Tooltip>
          <Tooltip title="用外部 Windows Terminal 打开">
            <Button size="small" type="text" icon={<WindowsOutlined />} onClick={openExternal} />
          </Tooltip>
        </Space>
      </div>

      <MonitorBar sessionId={session.sessionId} active={active && isConnected} visible={pref.monitorOpen} />

      <div className={`srv-ws-body dock-${pref.sftpDock}`}>
        {pref.sftpOpen && (
          <SftpPanel
            sessionId={session.sessionId}
            serverId={session.server.id}
            initialCwd={session.initialCwd}
            visible={pref.sftpOpen}
          />
        )}
        <div className="srv-term-pane">
          <TerminalView ref={termRef} sessionId={session.sessionId} active={active} layoutKey={layoutKey} />
        </div>
      </div>

      <SnippetDrawer open={snippetsOpen} onClose={() => setSnippetsOpen(false)} onSend={sendSnippet} />
      <TunnelDrawer
        open={tunnelsOpen}
        serverId={session.server.id}
        sessionId={session.sessionId}
        connected={isConnected}
        onClose={() => setTunnelsOpen(false)}
        onActiveCountChange={setActiveTunnels}
      />
    </div>
  );
}
