// 内置编辑器界面：左侧文件树，右侧多标签 Monaco 编辑器和状态栏。
import { App, Button, Dropdown, Empty, Input, Modal, Select, Space, Tabs, Tag, Tooltip, Tree, Typography } from "antd";
import type { MenuProps, TreeDataNode } from "antd";
import { FileAddOutlined, ReloadOutlined, SaveOutlined } from "@ant-design/icons";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { api, errText, type DirEntry, type Project } from "../../api";
import { humanSize, joinPath } from "../../lib/format";
import { fileUri, monaco } from "../../lib/monaco";
import { useStore } from "../../store";
import { useThemeInfo } from "../../theme";
import { FONT_MONO, PALETTE } from "../../tokens";
import { useEditor, type Encoding } from "./EditorStore";
import { ImageView } from "./ImageView";
import { CursorMenu } from "../BlankMenu";

const ENCODINGS: { value: Encoding; label: string }[] = [
  { value: "utf-8", label: "UTF-8" },
  { value: "utf-8-bom", label: "UTF-8 BOM" },
  { value: "gbk", label: "GBK" },
];

/** 编辑器配色：在 Monaco 自带的深 / 浅主题上换成界面的底色、选区和强调色。Monaco 只认 #RRGGBB / #RRGGBBAA */
function editorTheme(dark: boolean, accent: string): string {
  const p = dark ? PALETTE.dark : PALETTE.light;
  const ink = dark ? "#ffffff" : "#000000";
  const name = dark ? "pm-dark" : "pm-light";
  monaco.editor.defineTheme(name, {
    base: dark ? "vs-dark" : "vs",
    inherit: true,
    rules: [],
    colors: {
      "editor.background": p.bg1,
      "editor.foreground": p.text1,
      "editorGutter.background": p.bg1,
      "minimap.background": p.bg1,
      "editorLineNumber.foreground": p.text3,
      "editorLineNumber.activeForeground": p.text2,
      "editor.lineHighlightBackground": ink + (dark ? "08" : "07"),
      "editor.lineHighlightBorder": "#00000000",
      "editor.selectionBackground": accent + (dark ? "59" : "40"),
      "editor.inactiveSelectionBackground": accent + "26",
      "editor.selectionHighlightBackground": accent + "1f",
      "editor.wordHighlightBackground": accent + "1f",
      "editorCursor.foreground": accent,
      "editorIndentGuide.background1": ink + "12",
      "editorIndentGuide.activeBackground1": ink + "2a",
      "editorWhitespace.foreground": ink + "26",
      "editorWidget.background": p.bg3,
      "editorWidget.border": ink + "21",
      "editorHoverWidget.background": p.bg3,
      "editorHoverWidget.border": ink + "21",
      "editorSuggestWidget.background": p.bg3,
      "editorSuggestWidget.border": ink + "21",
      "editorSuggestWidget.selectedBackground": accent + "33",
      "list.hoverBackground": ink + "0a",
      "input.background": p.bg2,
      "focusBorder": accent + "99",
      "scrollbarSlider.background": ink + "1a",
      "scrollbarSlider.hoverBackground": ink + "2e",
      "scrollbarSlider.activeBackground": accent + "66",
    },
  });
  return name;
}

/** 打开文件：文本文件进编辑器；打不开的文件先询问，用户同意后才交给系统默认程序 */
export function useOpenInEditor() {
  const editor = useEditor();
  const { message, modal } = App.useApp();
  return useCallback(
    async (projectId: number, rel: string): Promise<boolean> => {
      const r = await editor.openFile(projectId, rel);
      if (r.kind === "opened") return true;
      if (r.kind === "error") return false;
      const name = rel.split("/").pop() ?? rel;
      const reason =
        r.kind === "image"
          ? "这是图片文件，内置编辑器不能显示图片。"
          : r.kind === "binary"
            ? "这不是文本文件（可能是程序、压缩包或其他二进制文件），内置编辑器打不开。"
            : `文件有 ${humanSize("size" in r ? r.size : 0)}，超过 5 MB，内置编辑器打不开这么大的文件。`;
      modal.confirm({
        title: `无法在内置编辑器中打开 ${name}`,
        content: `${reason}要用系统默认程序打开它吗？`,
        okText: "用系统默认程序打开",
        cancelText: "取消",
        onOk: () => api.openEntry(projectId, rel).catch((e) => message.error(errText(e))),
      });
      return false;
    },
    [editor, message, modal],
  );
}

// ---------------------------------------------------------------- 文件树

function FileTree({ project, onOpen, activeRel }: { project: Project; onOpen: (rel: string) => void; activeRel?: string }) {
  const store = useStore();
  const { message } = App.useApp();
  const [children, setChildren] = useState<Record<string, DirEntry[]>>({});
  const [expanded, setExpanded] = useState<string[]>([]);
  const [menu, setMenu] = useState<{ x: number; y: number; entry: DirEntry | null } | null>(null);
  const [creating, setCreating] = useState<{ dir: string; name: string } | null>(null);
  const showHidden = store.settings?.showHidden ?? false;

  const load = useCallback(
    async (rel: string) => {
      try {
        const l = await api.listDir(project.id, rel, showHidden);
        setChildren((c) => ({ ...c, [rel]: l.entries }));
      } catch (e) {
        message.error(errText(e));
      }
    },
    [project.id, showHidden, message],
  );

  useEffect(() => {
    setChildren({});
    setExpanded([]);
    load("");
  }, [project.id, showHidden]); // eslint-disable-line react-hooks/exhaustive-deps

  const build = (rel: string): TreeDataNode[] =>
    (children[rel] ?? []).map((e) => ({
      key: e.relPath,
      title: <span className={e.hidden ? "tree-hidden" : undefined}>{e.name}</span>,
      isLeaf: !e.isDir,
      children: e.isDir && children[e.relPath] ? build(e.relPath) : undefined,
    }));
  const data = useMemo(() => build(""), [children]); // eslint-disable-line react-hooks/exhaustive-deps
  const byRel = useMemo(() => {
    const m = new Map<string, DirEntry>();
    for (const list of Object.values(children)) for (const e of list) m.set(e.relPath, e);
    return m;
  }, [children]);

  const parentOf = (rel: string) => rel.split("/").slice(0, -1).join("/");
  const refreshAll = async () => {
    for (const k of ["", ...expanded]) await load(k);
  };

  const menuItems: MenuProps["items"] = menu
    ? [
        { key: "new", icon: <FileAddOutlined />, label: "新建文件…" },
        ...(menu.entry && !menu.entry.isDir ? [{ key: "open", label: "在编辑器中打开" }] : []),
        ...(menu.entry ? [{ key: "shell", label: "用系统默认程序打开" }, { key: "reveal", label: "在资源管理器中显示" }, { key: "copy", label: "复制路径" }] : []),
        { type: "divider" as const },
        { key: "refresh", icon: <ReloadOutlined />, label: "刷新" },
      ]
    : [];

  const onMenu = async (key: string) => {
    const e = menu?.entry ?? null;
    setMenu(null);
    try {
      if (key === "new") setCreating({ dir: e ? (e.isDir ? e.relPath : parentOf(e.relPath)) : "", name: "" });
      else if (key === "open" && e) onOpen(e.relPath);
      else if (key === "shell" && e) await api.openEntry(project.id, e.relPath);
      else if (key === "reveal" && e) await api.revealEntry(project.id, e.relPath);
      else if (key === "copy" && e) {
        await navigator.clipboard.writeText(joinPath(project.path, e.relPath));
        message.success("已复制路径");
      } else if (key === "refresh") await refreshAll();
    } catch (err) {
      message.error(errText(err));
    }
  };

  const create = async () => {
    if (!creating) return;
    try {
      const rel = await api.editorCreate(project.id, creating.dir, creating.name);
      await load(creating.dir);
      if (creating.dir && !expanded.includes(creating.dir)) setExpanded((x) => [...x, creating.dir]);
      setCreating(null);
      onOpen(rel);
    } catch (e) {
      message.error(errText(e));
    }
  };

  return (
    <div
      className="editor-tree"
      onContextMenu={(ev) => {
        if ((ev.target as HTMLElement).closest(".ant-tree-treenode")) return;
        ev.preventDefault();
        setMenu({ x: ev.clientX, y: ev.clientY, entry: null });
      }}
    >
      <div className="editor-tree-head">
        <Typography.Text strong ellipsis>
          {project.name}
        </Typography.Text>
        <Space size={0}>
          <Button size="small" type="text" icon={<FileAddOutlined />} title="新建文件" onClick={() => setCreating({ dir: "", name: "" })} />
          <Button size="small" type="text" icon={<ReloadOutlined />} title="刷新" onClick={refreshAll} />
        </Space>
      </div>
      <Tree.DirectoryTree
        treeData={data}
        expandAction="click"
        expandedKeys={expanded}
        selectedKeys={activeRel ? [activeRel] : []}
        onExpand={(keys) => setExpanded(keys.map(String))}
        loadData={async (node) => {
          if (!children[String(node.key)]) await load(String(node.key));
        }}
        onSelect={(keys, info) => {
          if (info.node.isLeaf) onOpen(String(keys[0]));
        }}
        onRightClick={({ event, node }) => {
          event.preventDefault();
          setMenu({ x: event.clientX, y: event.clientY, entry: byRel.get(String(node.key)) ?? null });
        }}
      />
      <CursorMenu pos={menu} items={menuItems} onClick={onMenu} onClose={() => setMenu(null)} />
      <Modal open={!!creating} title={`新建文件${creating?.dir ? `（在 ${creating.dir}/ 下）` : ""}`} okText="创建" cancelText="取消" onOk={create} onCancel={() => setCreating(null)} destroyOnHidden>
        <Input autoFocus placeholder="例如 notes.md" value={creating?.name} onChange={(e) => creating && setCreating({ ...creating, name: e.target.value })} onPressEnter={create} />
      </Modal>
    </div>
  );
}

// ---------------------------------------------------------------- 编辑器

export function EditorPane({ project }: { project: Project }) {
  const ed = useEditor();
  const openInEditor = useOpenInEditor();
  const { dark, accent } = useThemeInfo();
  const host = useRef<HTMLDivElement>(null);
  const inst = useRef<monaco.editor.IStandaloneCodeEditor | null>(null);
  const viewStates = useRef(new Map<string, monaco.editor.ICodeEditorViewState | null>());
  const shownKey = useRef<string | null>(null);
  const [cursor, setCursor] = useState({ line: 1, col: 1, sel: 0 });
  const [wrap, setWrap] = useState(false);
  const [lang, setLang] = useState("plaintext");
  const [eol, setEol] = useState<"crlf" | "lf">("lf");

  const files = ed.files.filter((f) => f.projectId === project.id);
  const activeKey = ed.active[project.id];
  const active = files.find((f) => f.key === activeKey);
  const saveRef = useRef<() => void>(() => {});
  saveRef.current = () => activeKey && ed.save(activeKey);
  const saveAllRef = useRef<() => void>(() => {});
  saveAllRef.current = () => ed.saveAll(project.id);

  // 创建编辑器实例（离开这个页面时销毁；文件内容保存在模型里，不会丢）
  useEffect(() => {
    if (!host.current) return;
    const e = monaco.editor.create(host.current, {
      model: null,
      automaticLayout: true,
      fontSize: 14,
      fontFamily: FONT_MONO,
      minimap: { enabled: true },
      renderWhitespace: "selection",
      tabSize: 2,
      unicodeHighlight: { ambiguousCharacters: false },
      theme: editorTheme(dark, accent),
    });
    inst.current = e;
    e.addCommand(monaco.KeyMod.CtrlCmd | monaco.KeyCode.KeyS, () => saveRef.current());
    e.addCommand(monaco.KeyMod.CtrlCmd | monaco.KeyMod.Shift | monaco.KeyCode.KeyS, () => saveAllRef.current());
    const d1 = e.onDidChangeCursorSelection((ev) => {
      const s = ev.selection;
      const m = e.getModel();
      setCursor({ line: s.positionLineNumber, col: s.positionColumn, sel: m ? m.getValueLengthInRange(s) : 0 });
    });
    return () => {
      if (shownKey.current) viewStates.current.set(shownKey.current, e.saveViewState());
      d1.dispose();
      e.dispose();
      inst.current = null;
      shownKey.current = null;
    };
  }, []); // eslint-disable-line react-hooks/exhaustive-deps

  useEffect(() => {
    monaco.editor.setTheme(editorTheme(dark, accent));
  }, [dark, accent]);

  // Ctrl+S / Ctrl+Shift+S：焦点在文件树或标签上时也能保存；同时阻止 WebView 自己的“保存网页”
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (!(e.ctrlKey || e.metaKey) || e.key.toLowerCase() !== "s" || e.altKey) return;
      if ((e.target as HTMLElement | null)?.closest(".ant-modal")) return;
      e.preventDefault();
      e.stopPropagation();
      if (e.shiftKey) saveAllRef.current();
      else saveRef.current();
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, []);

  // 切换标签：换模型，并恢复光标和滚动位置
  useEffect(() => {
    const e = inst.current;
    if (!e) return;
    if (shownKey.current && shownKey.current !== activeKey) viewStates.current.set(shownKey.current, e.saveViewState());
    const m = active?.kind === "text" ? monaco.editor.getModel(fileUri(active.projectId, active.rel)) : null;
    if (e.getModel() !== m) {
      e.setModel(m);
      const vs = activeKey ? viewStates.current.get(activeKey) : null;
      if (vs) e.restoreViewState(vs);
      e.focus();
    }
    shownKey.current = activeKey ?? null;
    if (m) {
      setLang(m.getLanguageId());
      setEol(m.getEOL() === "\r\n" ? "crlf" : "lf");
    }
    e.updateOptions({ readOnly: !!active?.readonly });
  }, [activeKey, active?.readonly]); // eslint-disable-line react-hooks/exhaustive-deps

  useEffect(() => {
    inst.current?.updateOptions({ wordWrap: wrap ? "on" : "off" });
  }, [wrap]);

  const languages = useMemo(
    () =>
      monaco.languages
        .getLanguages()
        .map((l) => ({ value: l.id, label: l.aliases?.[0] ?? l.id }))
        .sort((a, b) => a.label.localeCompare(b.label)),
    [],
  );

  const tabMenu = (key: string): MenuProps => ({
    items: [
      { key: "close", label: "关闭" },
      { key: "others", label: "关闭其他" },
      { key: "all", label: "全部关闭" },
      { type: "divider" },
      { key: "reload", label: "从磁盘重新加载" },
      { key: "copy", label: "复制路径" },
      { key: "reveal", label: "在资源管理器中显示" },
    ],
    onClick: async ({ key: k }) => {
      const f = files.find((x) => x.key === key);
      if (!f) return;
      if (k === "close") ed.close(key);
      else if (k === "others") ed.closeMany(files.filter((x) => x.key !== key).map((x) => x.key));
      else if (k === "all") ed.closeMany(files.map((x) => x.key));
      else if (k === "reload") await ed.reload(key);
      else if (k === "copy") await navigator.clipboard.writeText(joinPath(project.path, f.rel));
      else if (k === "reveal") await api.revealEntry(project.id, f.rel);
    },
  });

  return (
    <div className="editor-page">
      <FileTree project={project} activeRel={active?.rel} onOpen={(rel) => openInEditor(project.id, rel)} />
      <div className="editor-main">
        {files.length > 0 && (
          <Tabs
            type="editable-card"
            hideAdd
            size="small"
            className="editor-tabs"
            activeKey={activeKey}
            onChange={(k) => ed.setActive(project.id, k)}
            onEdit={(k, action) => action === "remove" && ed.close(String(k))}
            items={files.map((f) => ({
              key: f.key,
              label: (
                <Dropdown trigger={["contextMenu"]} menu={tabMenu(f.key)}>
                  <Tooltip title={f.rel} mouseEnterDelay={0.6}>
                    <span>
                      {f.rel.split("/").pop()}
                      {f.dirty && <span className="dirty-dot">●</span>}
                    </span>
                  </Tooltip>
                </Dropdown>
              ),
            }))}
          />
        )}
        <div className="editor-host" ref={host} style={{ display: active && active.kind === "text" ? "block" : "none" }} />
        {active?.kind === "image" && <ImageView file={active} />}
        {!active && (
          <Empty
            style={{ marginTop: 100 }}
            description={
              <span>
                从左边选择一个文件开始编辑
                <br />
                <Typography.Text type="secondary" style={{ fontSize: 12 }}>
                  Ctrl+S 保存 · Ctrl+Shift+S 全部保存 · Ctrl+F 查找 · Ctrl+H 替换 · F1 命令面板
                </Typography.Text>
              </span>
            }
          />
        )}
        {active?.kind === "image" && (
          <div className="editor-status">
            <Space size="middle">
              <Typography.Text type="secondary">{active.rel}</Typography.Text>
              <Tag>图片预览 · 只读</Tag>
            </Space>
            <Typography.Text type="secondary">Ctrl+滚轮缩放 · 双击切换适应窗口 / 实际大小</Typography.Text>
          </div>
        )}
        {active?.kind === "text" && (
          <div className="editor-status">
            <Space size="middle">
              <Typography.Text type="secondary">{active.rel}</Typography.Text>
              {active.readonly && <Tag color="warning">只读</Tag>}
              {active.dirty ? <Typography.Text type="warning">未保存</Typography.Text> : <Typography.Text type="secondary">已保存</Typography.Text>}
            </Space>
            <Space size="small">
              <Typography.Text type="secondary">
                行 {cursor.line}，列 {cursor.col}
                {cursor.sel ? `（已选 ${cursor.sel}）` : ""}
              </Typography.Text>
              <Select
                size="small"
                variant="borderless"
                value={active.encoding}
                options={ENCODINGS}
                popupMatchSelectWidth={false}
                onChange={(v) => ed.setEncoding(active.key, v)}
                title="保存时使用的编码"
              />
              <Select
                size="small"
                variant="borderless"
                value={eol}
                options={[
                  { value: "crlf", label: "CRLF" },
                  { value: "lf", label: "LF" },
                ]}
                onChange={(v) => {
                  ed.model(active.key)?.pushEOL(v === "crlf" ? monaco.editor.EndOfLineSequence.CRLF : monaco.editor.EndOfLineSequence.LF);
                  setEol(v);
                }}
                title="换行符"
              />
              <Select
                size="small"
                variant="borderless"
                showSearch
                value={lang}
                options={languages}
                popupMatchSelectWidth={false}
                onChange={(v) => {
                  const m = ed.model(active.key);
                  if (m) monaco.editor.setModelLanguage(m, v);
                  setLang(v);
                }}
                title="语言"
              />
              <Button size="small" type={wrap ? "primary" : "text"} onClick={() => setWrap((w) => !w)} title="自动换行">
                换行
              </Button>
              <Button size="small" type="primary" icon={<SaveOutlined />} disabled={!active.dirty || active.readonly} onClick={() => ed.save(active.key)}>
                保存
              </Button>
            </Space>
          </div>
        )}
      </div>
    </div>
  );
}

