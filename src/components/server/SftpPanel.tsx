// SFTP 远程文件面板：面包屑、隐藏文件开关、拖拽/选择上传、下载、新建、重命名、chmod 权限修改、删除、双击 Monaco 编辑。
import { App, Button, Checkbox, Dropdown, Input, Modal, Progress, Space, Spin, Tooltip } from "antd";
import {
  ArrowUpOutlined,
  CloudDownloadOutlined,
  CloudUploadOutlined,
  DeleteOutlined,
  EditOutlined,
  EyeInvisibleOutlined,
  EyeOutlined,
  FileAddOutlined,
  FileOutlined,
  FolderAddOutlined,
  FolderOutlined,
  KeyOutlined,
  MoreOutlined,
  ReloadOutlined,
} from "@ant-design/icons";
import { listen } from "@tauri-apps/api/event";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { useCallback, useEffect, useRef, useState, type DragEvent } from "react";
import { api, errText, type RemoteTextFile, type SftpEntry, type SftpTransferProgress } from "../../api";
import { humanSize } from "../../lib/format";
import { RemoteEditorModal } from "./RemoteEditorModal";

function joinRemote(base: string, name: string): string {
  const clean = name.replace(/^\/+/, "");
  return base === "/" ? `/${clean}` : `${base.replace(/\/+$/, "")}/${clean}`;
}

function parentRemote(cwd: string): string {
  const norm = cwd.replace(/\/+$/, "") || "/";
  if (norm === "/") return "/";
  const idx = norm.lastIndexOf("/");
  return idx <= 0 ? "/" : norm.slice(0, idx);
}

/** chmod 权限弹窗（勾选 rwx 与八进制双向联动） */
function ChmodModal({
  entry,
  onClose,
  onSave,
}: {
  entry: SftpEntry | null;
  onClose: () => void;
  onSave: (mode: number) => Promise<void>;
}) {
  const [mode, setMode] = useState(0o644);
  const [octalText, setOctalText] = useState("644");
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    if (!entry) return;
    const m = entry.mode & 0o777;
    setMode(m);
    setOctalText(m.toString(8).padStart(3, "0"));
  }, [entry]);

  const toggleBit = (bit: number) => {
    const next = mode ^ bit;
    setMode(next);
    setOctalText(next.toString(8).padStart(3, "0"));
  };

  const onOctalChange = (v: string) => {
    const clean = v.replace(/[^0-7]/g, "").slice(0, 3);
    setOctalText(clean);
    if (clean.length === 3) setMode(parseInt(clean, 8));
  };

  const rows: { label: string; bits: [string, number][] }[] = [
    { label: "所有者 (Owner)", bits: [["读 r", 0o400], ["写 w", 0o200], ["执行 x", 0o100]] },
    { label: "所属组 (Group)", bits: [["读 r", 0o040], ["写 w", 0o020], ["执行 x", 0o010]] },
    { label: "其他人 (Other)", bits: [["读 r", 0o004], ["写 w", 0o002], ["执行 x", 0o001]] },
  ];

  return (
    <Modal
      open={Boolean(entry)}
      title={`修改权限 · ${entry?.name ?? ""}`}
      width={400}
      onCancel={onClose}
      confirmLoading={busy}
      okText="应用权限"
      cancelText="取消"
      onOk={async () => {
        setBusy(true);
        try {
          await onSave(mode);
          onClose();
        } finally {
          setBusy(false);
        }
      }}
    >
      <Space orientation="vertical" size={12} style={{ width: "100%" }}>
        <div className="muted-small mono">{entry?.path}</div>
        {rows.map((row) => (
          <div key={row.label} className="srv-chmod-row">
            <span className="srv-chmod-label">{row.label}</span>
            <Space size={12}>
              {row.bits.map(([lbl, bit]) => (
                <Checkbox key={lbl} checked={Boolean(mode & bit)} onChange={() => toggleBit(bit)}>
                  {lbl}
                </Checkbox>
              ))}
            </Space>
          </div>
        ))}
        <div className="srv-chmod-row">
          <span className="srv-chmod-label">八进制权限值</span>
          <Input className="mono" value={octalText} onChange={(e) => onOctalChange(e.target.value)} style={{ width: 96 }} maxLength={3} />
        </div>
      </Space>
    </Modal>
  );
}

export function SftpPanel({
  sessionId,
  serverId,
  initialCwd,
  visible,
}: {
  sessionId: string;
  serverId: number;
  initialCwd: string;
  visible: boolean;
}) {
  const { message, modal } = App.useApp();
  const [cwd, setCwd] = useState(initialCwd || "/");
  const [entries, setEntries] = useState<SftpEntry[]>([]);
  const [showHidden, setShowHidden] = useState(false);
  const [loading, setLoading] = useState(false);
  const [dragOver, setDragOver] = useState(false);
  const [transfer, setTransfer] = useState<SftpTransferProgress | null>(null);
  const [editingFile, setEditingFile] = useState<RemoteTextFile | null>(null);
  const [chmodEntry, setChmodEntry] = useState<SftpEntry | null>(null);
  const [nameModal, setNameModal] = useState<{
    kind: "mkdir" | "touch" | "rename";
    target?: SftpEntry;
    value: string;
  } | null>(null);

  const load = useCallback(
    async (dir: string, hidden = showHidden) => {
      setLoading(true);
      try {
        const res = await api.serverSftpList(sessionId, dir, hidden);
        setCwd(res.cwd);
        setEntries(res.entries);
      } catch (e) {
        message.error(errText(e));
      } finally {
        setLoading(false);
      }
    },
    [sessionId, showHidden, message],
  );

  useEffect(() => {
    if (visible) load(cwd, showHidden);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [visible, showHidden, sessionId]);

  const openFile = async (e: SftpEntry) => {
    if (e.isDir) {
      load(e.path);
      return;
    }
    try {
      const text = await api.serverSftpReadText(sessionId, e.path);
      setEditingFile(text);
    } catch (err) {
      const msg = errText(err);
      if (msg.startsWith("BINARY_OR_TOO_LARGE:")) {
        modal.confirm({
          title: `无法在线编辑 ${e.name}`,
          content: msg.replace("BINARY_OR_TOO_LARGE:", ""),
          okText: "下载到本地",
          cancelText: "取消",
          onOk: () => downloadEntry(e),
        });
      } else {
        message.error(msg);
      }
    }
  };

  const panelRef = useRef<HTMLDivElement>(null);
  const uploadRef = useRef<(paths: string[]) => Promise<void>>(async () => {});

  const uploadLocalPaths = async (paths: string[]) => {
    if (!paths.length) return;
    try {
      await api.serverSftpUpload(sessionId, paths, cwd, (p) => {
        setTransfer(p);
        if (p.done) setTimeout(() => setTransfer((cur) => (cur?.transferId === p.transferId ? null : cur)), 900);
      });
      message.success(`已上传 ${paths.length} 个文件到 ${cwd}`);
      load(cwd);
    } catch (e) {
      setTransfer(null);
      message.error(errText(e));
    }
  };
  uploadRef.current = uploadLocalPaths;

  // Tauri 2 原生拖放事件（WebView2 下 HTML5 File 不带本地绝对路径，需监听 tauri://drag-*）
  useEffect(() => {
    if (!visible) return;
    const isHit = (pos?: { x: number; y: number }) => {
      const el = panelRef.current;
      if (!el || !pos) return false;
      const rect = el.getBoundingClientRect();
      if (rect.width <= 0 || rect.height <= 0) return false;
      const dpr = window.devicePixelRatio || 1;
      const x = pos.x / dpr;
      const y = pos.y / dpr;
      return x >= rect.left && x <= rect.right && y >= rect.top && y <= rect.bottom;
    };
    const subs = [
      listen<{ position?: { x: number; y: number } }>("tauri://drag-enter", (ev) => {
        setDragOver(isHit(ev.payload?.position));
      }),
      listen<{ position?: { x: number; y: number } }>("tauri://drag-over", (ev) => {
        setDragOver(isHit(ev.payload?.position));
      }),
      listen("tauri://drag-leave", () => setDragOver(false)),
      listen<{ paths?: string[]; position?: { x: number; y: number } }>("tauri://drag-drop", (ev) => {
        setDragOver(false);
        if (ev.payload?.paths?.length && isHit(ev.payload.position)) {
          uploadRef.current(ev.payload.paths);
        }
      }),
    ];
    return () => {
      subs.forEach((p) => p.then((f) => f()).catch(() => {}));
    };
  }, [visible, sessionId]);

  const pickUpload = async () => {
    const picked = await openDialog({ title: "选择要上传的文件", multiple: true, directory: false });
    if (!picked) return;
    await uploadLocalPaths(Array.isArray(picked) ? picked : [picked]);
  };

  const downloadEntry = async (e: SftpEntry) => {
    const dir = await openDialog({ title: `选择下载「${e.name}」的保存目录`, directory: true, multiple: false });
    if (!dir || Array.isArray(dir)) return;
    try {
      await api.serverSftpDownload(sessionId, e.path, dir, (p) => {
        setTransfer(p);
        if (p.done) setTimeout(() => setTransfer((cur) => (cur?.transferId === p.transferId ? null : cur)), 900);
      });
      message.success(`已下载 ${e.name}`);
    } catch (err) {
      setTransfer(null);
      message.error(errText(err));
    }
  };

  const askDelete = (e: SftpEntry) => {
    modal.confirm({
      title: `永久删除远程${e.isDir ? "目录" : "文件"}「${e.name}」？`,
      content: `路径：${e.path}。远程删除不可撤销，请确认无误。`,
      okText: "确认删除",
      okButtonProps: { danger: true },
      cancelText: "取消",
      onOk: async () => {
        try {
          await api.serverSftpDelete(sessionId, e.path, e.isDir);
          message.success(`已删除 ${e.name}`);
          load(cwd);
        } catch (err) {
          message.error(errText(err));
        }
      },
    });
  };

  const submitNameModal = async () => {
    if (!nameModal) return;
    const val = nameModal.value.trim();
    if (!val) {
      message.warning("请输入名称");
      return;
    }
    try {
      if (nameModal.kind === "mkdir") {
        await api.serverSftpMkdir(sessionId, joinRemote(cwd, val));
        message.success(`已新建目录 ${val}`);
      } else if (nameModal.kind === "touch") {
        await api.serverSftpCreateFile(sessionId, joinRemote(cwd, val));
        message.success(`已新建文件 ${val}`);
      } else if (nameModal.kind === "rename" && nameModal.target) {
        const dst = joinRemote(parentRemote(nameModal.target.path), val);
        await api.serverSftpRename(sessionId, nameModal.target.path, dst);
        message.success(`已重命名为 ${val}`);
      }
      setNameModal(null);
      load(cwd);
    } catch (err) {
      message.error(errText(err));
    }
  };

  const handleDrop = (ev: DragEvent<HTMLDivElement>) => {
    ev.preventDefault();
    setDragOver(false);
    const files = Array.from(ev.dataTransfer.files);
    if (files.length > 0) {
      // 浏览器演示模式取文件名；真实桌面端也结合文件对话框/Tauri 拖放路径
      uploadLocalPaths(files.map((f) => (f as File & { path?: string }).path || f.name));
    }
  };

  if (!visible) return null;

  const parts = cwd.split("/").filter(Boolean);

  return (
    <div
      ref={panelRef}
      className={`srv-sftp-panel${dragOver ? " drag-over" : ""}`}
      onDragOver={(e) => {
        e.preventDefault();
        setDragOver(true);
      }}
      onDragLeave={() => setDragOver(false)}
      onDrop={handleDrop}
    >
      <div className="srv-sftp-head">
        <span className="srv-panel-title">远程文件 (SFTP)</span>
        <Space size={2}>
          <Tooltip title="上一级目录">
            <Button size="small" type="text" icon={<ArrowUpOutlined />} disabled={cwd === "/"} onClick={() => load(parentRemote(cwd))} />
          </Tooltip>
          <Tooltip title="上传文件（也可直接拖入面板）">
            <Button size="small" type="text" icon={<CloudUploadOutlined />} onClick={pickUpload} />
          </Tooltip>
          <Tooltip title="新建文件夹">
            <Button size="small" type="text" icon={<FolderAddOutlined />} onClick={() => setNameModal({ kind: "mkdir", value: "" })} />
          </Tooltip>
          <Tooltip title="新建文件">
            <Button size="small" type="text" icon={<FileAddOutlined />} onClick={() => setNameModal({ kind: "touch", value: "" })} />
          </Tooltip>
          <Tooltip title={showHidden ? "隐藏点文件" : "显示隐藏文件（.开头）"}>
            <Button
              size="small"
              type={showHidden ? "default" : "text"}
              icon={showHidden ? <EyeOutlined /> : <EyeInvisibleOutlined />}
              onClick={() => setShowHidden((v) => !v)}
            />
          </Tooltip>
          <Tooltip title="刷新">
            <Button size="small" type="text" icon={<ReloadOutlined />} onClick={() => load(cwd)} />
          </Tooltip>
        </Space>
      </div>

      <div className="srv-sftp-crumbs mono">
        <button type="button" className="srv-crumb" onClick={() => load("/")}>
          /
        </button>
        {parts.map((seg, i) => {
          const target = "/" + parts.slice(0, i + 1).join("/");
          return (
            <span key={target} className="srv-crumb-seg">
              {i > 0 && <span className="muted-small">/</span>}
              <button type="button" className="srv-crumb" onClick={() => load(target)}>
                {seg}
              </button>
            </span>
          );
        })}
      </div>

      <div className="srv-sftp-list">
        {loading ? (
          <div className="srv-sftp-empty">
            <Spin size="small" />
          </div>
        ) : entries.length === 0 ? (
          <div className="srv-sftp-empty muted-small">目录为空，可拖入文件上传</div>
        ) : (
          entries.map((e) => (
            <div key={e.path} className="srv-sftp-row" onDoubleClick={() => openFile(e)}>
              <span className="srv-sftp-icon">{e.isDir ? <FolderOutlined /> : <FileOutlined />}</span>
              <div className="srv-sftp-main">
                <div className="srv-sftp-name" title={e.name}>
                  {e.name}
                </div>
                <div className="srv-sftp-meta mono">
                  <span>{e.permText}</span>
                  <span>{e.isDir ? "目录" : humanSize(e.size)}</span>
                </div>
              </div>
              <Dropdown
                trigger={["click"]}
                menu={{
                  items: [
                    !e.isDir
                      ? { key: "edit", icon: <EditOutlined />, label: "在线编辑", onClick: () => openFile(e) }
                      : { key: "open", icon: <FolderOutlined />, label: "打开目录", onClick: () => load(e.path) },
                    ...(!e.isDir ? [{ key: "down", icon: <CloudDownloadOutlined />, label: "下载到本地", onClick: () => downloadEntry(e) }] : []),
                    { key: "rename", icon: <EditOutlined />, label: "重命名", onClick: () => setNameModal({ kind: "rename", target: e, value: e.name }) },
                    { key: "chmod", icon: <KeyOutlined />, label: "修改权限 (chmod)", onClick: () => setChmodEntry(e) },
                    { type: "divider" },
                    { key: "del", icon: <DeleteOutlined />, label: "删除", danger: true, onClick: () => askDelete(e) },
                  ],
                }}
              >
                <Button size="small" type="text" icon={<MoreOutlined />} onClick={(ev) => ev.stopPropagation()} />
              </Dropdown>
            </div>
          ))
        )}
      </div>

      {transfer && (
        <div className="srv-sftp-transfer">
          <div className="srv-sftp-transfer-top">
            <span className="mono" style={{ overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }}>
              {transfer.direction === "upload" ? "上传 " : "下载 "}
              {transfer.fileName}
            </span>
            {!transfer.done && (
              <Button
                size="small"
                type="link"
                danger
                style={{ padding: 0, height: "auto" }}
                onClick={() => {
                  api.serverSftpCancelTransfer(transfer.transferId).catch(() => {});
                  setTransfer(null);
                }}
              >
                取消
              </Button>
            )}
          </div>
          <Progress
            size="small"
            percent={transfer.bytesTotal > 0 ? Math.round((transfer.bytesDone / transfer.bytesTotal) * 100) : 0}
            status={transfer.error ? "exception" : transfer.done ? "success" : "active"}
          />
        </div>
      )}

      <Modal
        open={Boolean(nameModal)}
        title={nameModal?.kind === "mkdir" ? "新建远程文件夹" : nameModal?.kind === "touch" ? "新建远程文件" : "重命名"}
        width={400}
        onCancel={() => setNameModal(null)}
        onOk={submitNameModal}
        okText="确定"
        cancelText="取消"
        destroyOnHidden
      >
        <Input
          autoFocus
          className="mono"
          value={nameModal?.value ?? ""}
          onChange={(e) => setNameModal((m) => (m ? { ...m, value: e.target.value } : null))}
          onPressEnter={submitNameModal}
          placeholder="输入名称（不能包含 /）"
        />
      </Modal>

      <ChmodModal
        entry={chmodEntry}
        onClose={() => setChmodEntry(null)}
        onSave={async (m) => {
          if (!chmodEntry) return;
          await api.serverSftpChmod(sessionId, chmodEntry.path, m);
          message.success(`已修改 ${chmodEntry.name} 权限为 ${m.toString(8).padStart(3, "0")}`);
          load(cwd);
        }}
      />

      <RemoteEditorModal
        sessionId={sessionId}
        serverId={serverId}
        file={editingFile}
        onClose={() => setEditingFile(null)}
        onSaved={() => load(cwd)}
      />
    </div>
  );
}
