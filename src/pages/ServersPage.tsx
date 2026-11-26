// 服务器连接与管理主页面：按需解锁保险库、资产清单、多会话保活标签栏、TOFU 指纹确认。
import { App, Button, Spin } from "antd";
import { CloseOutlined, CloudServerOutlined, UnorderedListOutlined } from "@ant-design/icons";
import { listen } from "@tauri-apps/api/event";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  api,
  errText,
  type HostKeyPrompt,
  type ServerItem,
  type ServerSessionStatusEvent,
  type ServerVaultStatus,
} from "../api";
import { Dot } from "../components/Chips";
import { HostKeyModal } from "../components/server/HostKeyModal";
import { ServerFormModal } from "../components/server/ServerFormModal";
import { ServerList } from "../components/server/ServerList";
import { ServerWorkspace, type OpenSession } from "../components/server/ServerWorkspace";
import { VaultGate, VaultSecurityModal } from "../components/server/VaultGate";

const LIST_TAB = "__list__";

export function ServersPage({ visible }: { visible: boolean }) {
  const { message, modal } = App.useApp();
  const [vault, setVault] = useState<ServerVaultStatus | null>(null);
  const [servers, setServers] = useState<ServerItem[]>([]);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [sessions, setSessions] = useState<OpenSession[]>([]);
  const [activeTab, setActiveTab] = useState<string>(LIST_TAB);
  const [connectingId, setConnectingId] = useState<number | null>(null);
  const [formOpen, setFormOpen] = useState(false);
  const [editing, setEditing] = useState<ServerItem | null>(null);
  const [securityOpen, setSecurityOpen] = useState(false);
  const [hostKeyReq, setHostKeyReq] = useState<{
    server: ServerItem;
    prompt: HostKeyPrompt;
    replaceSessionId?: string;
  } | null>(null);
  const lastActivityRef = useRef(Date.now());

  const loadServers = useCallback(async () => {
    setLoading(true);
    setError(null);
    try {
      setServers(await api.serverList());
    } catch (e) {
      setError(errText(e));
    } finally {
      setLoading(false);
    }
  }, []);

  const refreshVault = useCallback(async () => {
    try {
      const st = await api.serverVaultStatus();
      setVault(st);
      if (st.initialized && st.unlocked) {
        loadServers();
      }
    } catch (e) {
      setError(errText(e));
    }
  }, [loadServers]);

  useEffect(() => {
    refreshVault();
  }, [refreshVault]);

  // 订阅后端会话断线 / 错误事件
  useEffect(() => {
    const un = listen<ServerSessionStatusEvent>("server-session-status", (ev) => {
      const { sessionId, state, reason } = ev.payload;
      setSessions((list) =>
        list.map((s) => (s.sessionId === sessionId ? { ...s, status: state, statusReason: reason } : s)),
      );
    });
    return () => {
      un.then((f) => f());
    };
  }, []);

  // 空闲自动锁定检测（仅在服务器页可见时刷新活跃时间，离开页面后照常计入空闲时长）
  useEffect(() => {
    if (visible) lastActivityRef.current = Date.now();
  }, [visible]);

  useEffect(() => {
    if (!vault?.unlocked || !vault.idleLockMinutes) return;
    const touch = () => {
      if (visible) lastActivityRef.current = Date.now();
    };
    window.addEventListener("pointerdown", touch);
    window.addEventListener("keydown", touch);
    const timer = setInterval(async () => {
      const elapsedMin = (Date.now() - lastActivityRef.current) / 60_000;
      if (elapsedMin >= vault.idleLockMinutes) {
        const next = await api.serverVaultLock().catch(() => null);
        if (next) {
          setVault(next);
          setSessions([]);
          setActiveTab(LIST_TAB);
          message.info(`超过 ${vault.idleLockMinutes} 分钟无操作，服务器保险库已自动锁定`);
        }
      }
    }, 30_000);
    return () => {
      window.removeEventListener("pointerdown", touch);
      window.removeEventListener("keydown", touch);
      clearInterval(timer);
    };
  }, [vault?.unlocked, vault?.idleLockMinutes, visible, message]);

  const doConnect = useCallback(
    async (server: ServerItem, acceptFingerprint?: string | null, replaceSessionId?: string) => {
      // 已经连接着这台且不是重连：直接切到已有标签
      if (!replaceSessionId) {
        const existing = sessions.find((s) => s.server.id === server.id && s.status === "connected");
        if (existing) {
          setActiveTab(existing.sessionId);
          return;
        }
      }
      setConnectingId(server.id);
      try {
        const res = await api.serverConnect(server.id, 120, 32, acceptFingerprint);
        if (res.status === "host_key") {
          setHostKeyReq({ server, prompt: res.prompt, replaceSessionId });
          return;
        }
        setHostKeyReq(null);
        const nextSess: OpenSession = {
          sessionId: res.sessionId,
          server,
          initialCwd: res.initialCwd,
          osHint: res.osHint,
          status: "connected",
          statusReason: null,
        };
        if (replaceSessionId) {
          api.serverDisconnect(replaceSessionId).catch(() => {});
          setSessions((old) => old.map((x) => (x.sessionId === replaceSessionId ? nextSess : x)));
        } else {
          setSessions((old) => [...old, nextSess]);
        }
        setActiveTab(res.sessionId);
        loadServers();
      } catch (e) {
        message.error(`连接「${server.name}」失败：${errText(e)}`);
      } finally {
        setConnectingId(null);
      }
    },
    [sessions, loadServers, message],
  );

  const closeSession = (sessionId: string) => {
    const target = sessions.find((s) => s.sessionId === sessionId);
    const finish = () => {
      api.serverDisconnect(sessionId).catch(() => {});
      const rest = sessions.filter((s) => s.sessionId !== sessionId);
      setSessions(rest);
      if (activeTab === sessionId) {
        setActiveTab(rest.length ? rest[rest.length - 1].sessionId : LIST_TAB);
      }
    };
    if (target?.status === "connected") {
      modal.confirm({
        title: `断开并关闭「${target.server.name}」会话？`,
        content: "正在运行的交互式终端与 SFTP 连接将立即断开。",
        okText: "断开并关闭",
        cancelText: "取消",
        onOk: finish,
      });
    } else {
      finish();
    }
  };

  const askDeleteServer = (s: ServerItem) => {
    modal.confirm({
      title: `删除服务器「${s.name}」？`,
      content: `将从本地清单移除 ${s.username}@${s.host}:${s.port} 及其保存的加密凭证，不影响远程服务器本身。`,
      okText: "删除",
      okButtonProps: { danger: true },
      cancelText: "取消",
      onOk: async () => {
        await api.serverDelete(s.id);
        message.success(`已删除 ${s.name}`);
        loadServers();
      },
    });
  };

  const handleLock = async () => {
    const finish = async () => {
      const next = await api.serverVaultLock();
      setVault(next);
      setSessions([]);
      setActiveTab(LIST_TAB);
      message.success("已锁定服务器保险库");
    };
    if (sessions.some((s) => s.status === "connected")) {
      modal.confirm({
        title: "锁定保险库将断开所有活跃服务器会话",
        content: `当前有 ${sessions.filter((s) => s.status === "connected").length} 个终端正在连接，确定立即锁定吗？`,
        okText: "断开并锁定",
        cancelText: "取消",
        onOk: finish,
      });
    } else {
      await finish();
    }
  };

  const activeServerIds = useMemo(
    () => new Set(sessions.filter((s) => s.status === "connected").map((s) => s.server.id)),
    [sessions],
  );
  const groups = useMemo(() => [...new Set(servers.map((s) => s.groupName).filter(Boolean))], [servers]);
  const allTags = useMemo(() => [...new Set(servers.flatMap((s) => s.tags))], [servers]);

  if (!vault) {
    return (
      <div className="srv-loading">
        <Spin />
        <span className="muted-small">正在读取服务器保险库状态…</span>
      </div>
    );
  }

  if (!vault.initialized || !vault.unlocked) {
    return (
      <VaultGate
        status={vault}
        onChanged={(next) => {
          setVault(next);
          if (next.initialized && next.unlocked) {
            lastActivityRef.current = Date.now();
            loadServers();
          }
        }}
      />
    );
  }

  return (
    <div className="srv-shell">
      <div className="srv-tabs-bar">
        <button
          type="button"
          className={`srv-tab${activeTab === LIST_TAB ? " active" : ""}`}
          onClick={() => setActiveTab(LIST_TAB)}
        >
          <UnorderedListOutlined />
          <span>服务器清单</span>
          <span className="srv-tab-count mono num">{servers.length}</span>
        </button>

        {sessions.map((s) => (
          <div
            key={s.sessionId}
            className={`srv-tab${activeTab === s.sessionId ? " active" : ""}`}
            onClick={() => setActiveTab(s.sessionId)}
          >
            <Dot tone={s.status === "connected" ? "ok" : s.status === "error" ? "err" : "neutral"} />
            <CloudServerOutlined />
            <span className="srv-tab-name">{s.server.name}</span>
            <Button
              size="small"
              type="text"
              className="srv-tab-close"
              icon={<CloseOutlined />}
              onClick={(ev) => {
                ev.stopPropagation();
                closeSession(s.sessionId);
              }}
            />
          </div>
        ))}
      </div>

      <div className="srv-stage">
        <div className="srv-pane" style={{ display: activeTab === LIST_TAB ? "flex" : "none" }}>
          <ServerList
            servers={servers}
            loading={loading}
            error={error}
            activeServerIds={activeServerIds}
            connectingId={connectingId}
            onReload={loadServers}
            onAdd={() => {
              setEditing(null);
              setFormOpen(true);
            }}
            onEdit={(s) => {
              setEditing(s);
              setFormOpen(true);
            }}
            onDelete={askDeleteServer}
            onConnect={(s) => doConnect(s)}
            onOpenSecurity={() => setSecurityOpen(true)}
            onLock={handleLock}
          />
        </div>

        {sessions.map((s) => (
          <div
            key={s.sessionId}
            className="srv-pane"
            style={{ display: activeTab === s.sessionId ? "flex" : "none" }}
          >
            <ServerWorkspace
              session={s}
              active={visible && activeTab === s.sessionId}
              onReconnect={(srv, oldId) => doConnect(srv, null, oldId)}
            />
          </div>
        ))}
      </div>

      <ServerFormModal
        open={formOpen}
        editing={editing}
        groups={groups}
        allTags={allTags}
        onClose={() => setFormOpen(false)}
        onSaved={() => loadServers()}
      />

      <HostKeyModal
        prompt={hostKeyReq?.prompt ?? null}
        serverName={hostKeyReq?.server.name ?? ""}
        busy={connectingId !== null}
        onCancel={() => setHostKeyReq(null)}
        onAccept={(fp) => {
          if (hostKeyReq) doConnect(hostKeyReq.server, fp, hostKeyReq.replaceSessionId);
        }}
      />

      <VaultSecurityModal
        open={securityOpen}
        status={vault}
        onClose={() => setSecurityOpen(false)}
        onChanged={setVault}
      />
    </div>
  );
}
