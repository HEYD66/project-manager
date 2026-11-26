// 内置编辑器的全局状态：打开的文件、未保存标记、保存（含冲突和编码处理）。
// 放在主窗口最外层，切换页面或项目时打开的文件和撤销记录都会保留。
import { App, Button, Space } from "antd";
import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { invoke } from "@tauri-apps/api/core";
import { api, errText } from "../../api";
import { fileUri, guessLanguage, monaco } from "../../lib/monaco";

export type Encoding = "utf-8" | "utf-8-bom" | "gbk";

export interface OpenFile {
  key: string;
  projectId: number;
  rel: string;
  /** text：Monaco 编辑；image：图片预览（只读） */
  kind: "text" | "image";
  /** 图片重新加载时递增，用来触发重新读取 */
  rev: number;
  encoding: Encoding;
  /** 打开或上次保存时磁盘上的修改时间，用于发现外部修改 */
  modified: string | null;
  readonly: boolean;
  savedVersion: number;
  savedEncoding: Encoding;
  dirty: boolean;
}

export type OpenResult = { kind: "opened" | "binary" | "image" | "error" } | { kind: "too-large"; size: number };

interface EditorStore {
  files: OpenFile[];
  active: Record<number, string | undefined>;
  setActive: (projectId: number, key: string) => void;
  openFile: (projectId: number, rel: string) => Promise<OpenResult>;
  save: (key: string) => Promise<boolean>;
  saveAll: (projectId?: number) => Promise<void>;
  close: (key: string) => void;
  closeMany: (keys: string[]) => void;
  reload: (key: string) => Promise<void>;
  setEncoding: (key: string, e: Encoding) => void;
  model: (key: string) => monaco.editor.ITextModel | null;
}

const Ctx = createContext<EditorStore | null>(null);

export const fileKey = (projectId: number, rel: string) => `${projectId}:${rel}`;

/** 能在编辑器里预览的图片（和后端 editor::image_mime 保持一致） */
export const isImage = (rel: string) => /\.(png|jpe?g|jfif|gif|webp|bmp|ico|svg|avif)$/i.test(rel);

export function EditorProvider({ children }: { children: ReactNode }) {
  const { message, modal } = App.useApp();
  const [files, setFiles] = useState<OpenFile[]>([]);
  const [active, setActiveMap] = useState<Record<number, string | undefined>>({});
  const filesRef = useRef(files);
  filesRef.current = files;
  const subs = useRef(new Map<string, monaco.IDisposable>());

  const model = useCallback((key: string) => {
    const f = filesRef.current.find((x) => x.key === key);
    return f ? monaco.editor.getModel(fileUri(f.projectId, f.rel)) : null;
  }, []);

  const patch = (key: string, p: Partial<OpenFile> | ((f: OpenFile) => Partial<OpenFile>)) =>
    setFiles((fs) => fs.map((f) => (f.key === key ? { ...f, ...(typeof p === "function" ? p(f) : p) } : f)));

  const recompute = (key: string) => {
    const m = model(key);
    if (!m) return;
    const v = m.getAlternativeVersionId();
    patch(key, (f) => ({ dirty: v !== f.savedVersion || f.encoding !== f.savedEncoding }));
  };

  const setActive = useCallback((projectId: number, key: string) => setActiveMap((a) => ({ ...a, [projectId]: key })), []);

  const openFile = useCallback(
    async (projectId: number, rel: string): Promise<OpenResult> => {
      const key = fileKey(projectId, rel);
      if (filesRef.current.some((f) => f.key === key)) {
        setActive(projectId, key);
        return { kind: "opened" };
      }
      if (isImage(rel)) {
        // 图片在标签页里预览，内容由预览组件自己读取
        const f: OpenFile = { key, projectId, rel, kind: "image", rev: 0, encoding: "utf-8", savedEncoding: "utf-8", modified: null, readonly: true, savedVersion: 0, dirty: false };
        setFiles((fs) => [...fs, f]);
        setActive(projectId, key);
        return { kind: "opened" };
      }
      try {
        const r = await api.editorRead(projectId, rel);
        const uri = fileUri(projectId, rel);
        monaco.editor.getModel(uri)?.dispose();
        const m = monaco.editor.createModel(r.content, guessLanguage(rel), uri);
        const savedVersion = m.getAlternativeVersionId();
        subs.current.set(key, m.onDidChangeContent(() => recompute(key)));
        const f: OpenFile = {
          key,
          projectId,
          rel,
          kind: "text",
          rev: 0,
          encoding: r.encoding as Encoding,
          savedEncoding: r.encoding as Encoding,
          modified: r.modified,
          readonly: r.readonly,
          savedVersion,
          dirty: false,
        };
        setFiles((fs) => [...fs, f]);
        setActive(projectId, key);
        return { kind: "opened" };
      } catch (e) {
        const t = errText(e);
        if (t === "BINARY") return { kind: "binary" };
        if (t === "IMAGE") return { kind: "image" };
        if (t.startsWith("TOO_LARGE:")) return { kind: "too-large", size: Number(t.slice("TOO_LARGE:".length)) || 0 };
        message.error(t);
        return { kind: "error" };
      }
    },
    [message, setActive], // eslint-disable-line react-hooks/exhaustive-deps
  );

  const doSave = useCallback(
    async (key: string, opts: { force?: boolean; encoding?: Encoding } = {}): Promise<boolean> => {
      const f = filesRef.current.find((x) => x.key === key);
      const m = model(key);
      if (!f || !m) return false;
      const encoding = opts.encoding ?? f.encoding;
      const version = m.getAlternativeVersionId();
      try {
        const r = await api.editorSave(f.projectId, {
          relPath: f.rel,
          content: m.getValue(),
          encoding,
          expectedModified: f.modified,
          force: !!opts.force,
        });
        patch(key, () => ({
          modified: r.modified,
          savedVersion: version,
          encoding,
          savedEncoding: encoding,
          dirty: m.getAlternativeVersionId() !== version,
        }));
        return true;
      } catch (e) {
        const t = errText(e);
        if (t === "CONFLICT") {
          return new Promise<boolean>((resolve) => {
            const inst = modal.confirm({
              title: `${f.rel.split("/").pop()} 在外部被修改过`,
              content: "这个文件在打开之后被其他程序改动了。覆盖保存会丢掉外部的改动；重新加载会丢掉你在这里的改动。",
              footer: (
                <Space style={{ display: "flex", justifyContent: "flex-end", marginTop: 16 }}>
                  <Button onClick={() => (inst.destroy(), resolve(false))}>取消</Button>
                  <Button onClick={async () => (inst.destroy(), await reloadRef.current(key), resolve(false))}>重新加载</Button>
                  <Button danger type="primary" onClick={async () => (inst.destroy(), resolve(await doSave(key, { ...opts, force: true })))}>
                    覆盖保存
                  </Button>
                </Space>
              ),
            });
          });
        }
        if (t.startsWith("GBK_UNMAPPABLE:")) {
          const chars = t.slice("GBK_UNMAPPABLE:".length);
          return new Promise<boolean>((resolve) => {
            modal.confirm({
              title: "有字符无法用 GBK 编码保存",
              content: `这些字符在 GBK 里不存在：${chars}。可以改用 UTF-8 保存（大多数编辑器和程序都支持），或者取消后删掉这些字符。`,
              okText: "改用 UTF-8 保存",
              cancelText: "取消",
              onOk: async () => resolve(await doSave(key, { ...opts, encoding: "utf-8" })),
              onCancel: () => resolve(false),
            });
          });
        }
        message.error(t);
        return false;
      }
    },
    [message, modal, model], // eslint-disable-line react-hooks/exhaustive-deps
  );

  const reload = useCallback(
    async (key: string) => {
      const f = filesRef.current.find((x) => x.key === key);
      if (f?.kind === "image") {
        patch(key, (cur) => ({ rev: cur.rev + 1 }));
        return;
      }
      const m = model(key);
      if (!f || !m) return;
      try {
        const r = await api.editorRead(f.projectId, f.rel);
        m.setValue(r.content);
        patch(key, { modified: r.modified, encoding: r.encoding as Encoding, savedEncoding: r.encoding as Encoding, savedVersion: m.getAlternativeVersionId(), dirty: false, readonly: r.readonly });
      } catch (e) {
        message.error(errText(e));
      }
    },
    [message, model],
  );
  const reloadRef = useRef(reload);
  reloadRef.current = reload;

  const dispose = (keys: string[]) => {
    for (const k of keys) {
      subs.current.get(k)?.dispose();
      subs.current.delete(k);
      model(k)?.dispose();
    }
    setFiles((fs) => {
      const next = fs.filter((f) => !keys.includes(f.key));
      setActiveMap((a) => {
        const out = { ...a };
        for (const [pid, k] of Object.entries(a)) {
          if (k && keys.includes(k)) {
            const left = next.filter((f) => f.projectId === Number(pid));
            out[Number(pid)] = left[left.length - 1]?.key;
          }
        }
        return out;
      });
      return next;
    });
  };

  const closeMany = useCallback(
    (keys: string[]) => {
      const dirty = filesRef.current.filter((f) => keys.includes(f.key) && f.dirty);
      if (!dirty.length) return dispose(keys);
      const names = dirty.map((f) => f.rel.split("/").pop()).join("、");
      const inst = modal.confirm({
        title: dirty.length === 1 ? `${names} 有未保存的改动` : `${dirty.length} 个文件有未保存的改动`,
        content: dirty.length > 1 ? names : "关闭前要保存吗？",
        footer: (
          <Space style={{ display: "flex", justifyContent: "flex-end", marginTop: 16 }}>
            <Button onClick={() => inst.destroy()}>取消</Button>
            <Button danger onClick={() => (inst.destroy(), dispose(keys))}>
              不保存
            </Button>
            <Button
              type="primary"
              onClick={async () => {
                inst.destroy();
                for (const f of dirty) if (!(await doSave(f.key))) return;
                dispose(keys);
              }}
            >
              保存
            </Button>
          </Space>
        ),
      });
    },
    [modal, doSave], // eslint-disable-line react-hooks/exhaustive-deps
  );

  const saveAll = useCallback(
    async (projectId?: number) => {
      for (const f of filesRef.current.filter((x) => x.dirty && (projectId === undefined || x.projectId === projectId))) {
        if (!(await doSave(f.key))) return;
      }
    },
    [doSave],
  );

  // 告诉后端还有多少未保存的文件，退出程序时会提醒
  const unsaved = files.filter((f) => f.dirty).length;
  useEffect(() => {
    invoke("editor_set_unsaved", { count: unsaved }).catch(() => {});
  }, [unsaved]);

  const value = useMemo<EditorStore>(
    () => ({
      files,
      active,
      setActive,
      openFile,
      save: (k) => doSave(k),
      saveAll,
      close: (k) => closeMany([k]),
      closeMany,
      reload,
      setEncoding: (k, e) => {
        patch(k, { encoding: e });
        setTimeout(() => recompute(k), 0);
      },
      model,
    }),
    [files, active, setActive, openFile, doSave, saveAll, closeMany, reload, model], // eslint-disable-line react-hooks/exhaustive-deps
  );
  return <Ctx.Provider value={value}>{children}</Ctx.Provider>;
}

export function useEditor(): EditorStore {
  const s = useContext(Ctx);
  if (!s) throw new Error("useEditor 必须在 EditorProvider 内使用");
  return s;
}
