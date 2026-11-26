// 远程文本文件在线编辑弹窗：复用项目内置 Monaco 编辑器，使用独立 URI 避免与本地项目编辑器冲突。
import { App, Button, Modal, Space, Tag } from "antd";
import { SaveOutlined } from "@ant-design/icons";
import { useCallback, useEffect, useRef, useState } from "react";
import { api, errText, type RemoteTextFile } from "../../api";
import { humanSize } from "../../lib/format";
import { monaco } from "../../lib/monaco";
import { useThemeInfo } from "../../theme";
import { FONT_MONO, PALETTE } from "../../tokens";

function ensureRemoteTheme(dark: boolean, accent: string): string {
  const p = dark ? PALETTE.dark : PALETTE.light;
  const name = dark ? "pm-remote-dark" : "pm-remote-light";
  monaco.editor.defineTheme(name, {
    base: dark ? "vs-dark" : "vs",
    inherit: true,
    rules: [],
    colors: {
      "editor.background": p.bg1,
      "editor.foreground": p.text1,
      "editorGutter.background": p.bg1,
      "editorCursor.foreground": accent,
      "editor.selectionBackground": accent + (dark ? "55" : "38"),
    },
  });
  return name;
}

/** 独立子组件：随 Modal body 挂载而挂载，保证容器 DOM 就绪后再初始化 Monaco */
function RemoteMonacoCanvas({
  file,
  serverId,
  dark,
  accent,
  onDirty,
  onSaveHotkey,
  onValueRef,
}: {
  file: RemoteTextFile;
  serverId: number;
  dark: boolean;
  accent: string;
  onDirty: () => void;
  onSaveHotkey: () => void;
  onValueRef: (getter: (() => string) | null) => void;
}) {
  const boxRef = useRef<HTMLDivElement>(null);
  const editorRef = useRef<monaco.editor.IStandaloneCodeEditor | null>(null);
  const onSaveRef = useRef(onSaveHotkey);
  onSaveRef.current = onSaveHotkey;
  const onDirtyRef = useRef(onDirty);
  onDirtyRef.current = onDirty;

  useEffect(() => {
    const el = boxRef.current;
    if (!el) return;
    const uri = monaco.Uri.parse(`pm-remote://server-${serverId}${file.path.startsWith("/") ? file.path : "/" + file.path}`);
    const existing = monaco.editor.getModel(uri);
    const model = existing ?? monaco.editor.createModel(file.content, undefined, uri);
    if (existing) existing.setValue(file.content);

    const ed = monaco.editor.create(el, {
      model,
      theme: ensureRemoteTheme(dark, accent),
      fontFamily: FONT_MONO,
      fontSize: 13.5,
      minimap: { enabled: false },
      automaticLayout: true,
      wordWrap: "off",
      readOnly: file.readonly,
      scrollBeyondLastLine: false,
    });
    editorRef.current = ed;
    onValueRef(() => model.getValue());

    const sub = model.onDidChangeContent(() => onDirtyRef.current());
    ed.addCommand(monaco.KeyMod.CtrlCmd | monaco.KeyCode.KeyS, () => {
      onSaveRef.current();
    });
    const layoutTimer = setTimeout(() => ed.layout(), 60);

    return () => {
      clearTimeout(layoutTimer);
      onValueRef(null);
      sub.dispose();
      ed.dispose();
      model.dispose();
      editorRef.current = null;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [file, serverId]);

  useEffect(() => {
    if (editorRef.current) {
      monaco.editor.setTheme(ensureRemoteTheme(dark, accent));
    }
  }, [dark, accent]);

  return <div ref={boxRef} className="srv-remote-editor-box" />;
}

export function RemoteEditorModal({
  sessionId,
  serverId,
  file,
  onClose,
  onSaved,
}: {
  sessionId: string;
  serverId: number;
  file: RemoteTextFile | null;
  onClose: () => void;
  onSaved: () => void;
}) {
  const { message, modal } = App.useApp();
  const { dark, accent } = useThemeInfo();
  const getValueRef = useRef<(() => string) | null>(null);
  const [dirty, setDirty] = useState(false);
  const [saving, setSaving] = useState(false);

  useEffect(() => {
    setDirty(false);
  }, [file]);

  const doSave = useCallback(async () => {
    if (!file || !getValueRef.current) return;
    setSaving(true);
    try {
      await api.serverSftpWriteText(sessionId, file.path, getValueRef.current());
      setDirty(false);
      message.success(`已保存远程文件 ${file.path}`);
      onSaved();
    } catch (e) {
      message.error(errText(e));
    } finally {
      setSaving(false);
    }
  }, [file, sessionId, message, onSaved]);

  const askClose = () => {
    if (!dirty) {
      onClose();
      return;
    }
    modal.confirm({
      title: "放弃未保存的远程文件修改？",
      content: `${file?.path} 有尚未写回服务器的改动，关闭将丢失这些修改。`,
      okText: "放弃修改并关闭",
      okButtonProps: { danger: true },
      cancelText: "继续编辑",
      onOk: onClose,
    });
  };

  return (
    <Modal
      open={Boolean(file)}
      width="78%"
      style={{ maxWidth: 980, top: 36 }}
      title={
        <Space size={8}>
          <span className="mono">{file?.path}</span>
          {file && <Tag>{humanSize(file.size)}</Tag>}
          {dirty && <Tag color="warning">未保存</Tag>}
        </Space>
      }
      onCancel={askClose}
      footer={
        <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center" }}>
          <span className="muted-small">快捷键 Ctrl+S 直接写回服务器 · UTF-8</span>
          <Space>
            <Button onClick={askClose}>关闭</Button>
            <Button type="primary" icon={<SaveOutlined />} loading={saving} disabled={!dirty || file?.readonly} onClick={doSave}>
              保存到服务器
            </Button>
          </Space>
        </div>
      }
      destroyOnHidden
    >
      {file && (
        <RemoteMonacoCanvas
          file={file}
          serverId={serverId}
          dark={dark}
          accent={accent}
          onDirty={() => setDirty(true)}
          onSaveHotkey={doSave}
          onValueRef={(fn) => {
            getValueRef.current = fn;
          }}
        />
      )}
    </Modal>
  );
}
