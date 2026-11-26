// 设置页：外观、打开方式、扫描规则、迁移、托盘与快捷键、数据导入导出。
import {
  Alert,
  App,
  Button,
  Card,
  Checkbox,
  ColorPicker,
  Descriptions,
  Form,
  Input,
  Modal,
  Popconfirm,
  Radio,
  Select,
  Space,
  Switch,
  Table,
  Tag,
  Typography,
} from "antd";
import { CheckCircleFilled, CloseCircleFilled, DeleteOutlined, EditOutlined, FolderOpenOutlined, PlusOutlined } from "@ant-design/icons";
import { open as openDialog, save as saveDialog } from "@tauri-apps/plugin-dialog";
import { useEffect, useState, type KeyboardEvent, type ReactNode } from "react";
import { api, errText, type ImportOptions, type ImportPreview, type Launcher, type Settings } from "../api";
import { useStore } from "../store";
import { DEFAULT_ACCENT, useThemeInfo } from "../theme";

const DEFAULT_MARKERS = [".git", "package.json", "pyproject.toml", "requirements.txt", "Cargo.toml", "*.sln", "*.csproj", "pom.xml", "build.gradle", "go.mod"];
const DEFAULT_EXCLUDES = ["node_modules", ".venv", "venv", "target", "dist", "build", ".git", "$Recycle.Bin", "System Volume Information", "Windows", "Program Files*", "ProgramData", "AppData"];

function Section({ title, children, extra }: { title: string; children: ReactNode; extra?: ReactNode }) {
  return (
    <Card size="small" title={title} extra={extra} style={{ marginBottom: 16 }}>
      {children}
    </Card>
  );
}

/** 按下组合键录制快捷键，格式如 Ctrl+Alt+P */
function shortcutFromEvent(e: KeyboardEvent): string | null {
  const mods = [e.ctrlKey && "Ctrl", e.altKey && "Alt", e.shiftKey && "Shift", e.metaKey && "Super"].filter(Boolean) as string[];
  let key = "";
  if (/^Key[A-Z]$/.test(e.code)) key = e.code.slice(3);
  else if (/^Digit\d$/.test(e.code)) key = e.code.slice(5);
  else if (/^F\d{1,2}$/.test(e.code)) key = e.code;
  else if (e.code === "Space") key = "Space";
  if (!key || !mods.length) return null;
  return [...mods, key].join("+");
}

function LaunchersSection() {
  const store = useStore();
  const { message } = App.useApp();
  const [resolved, setResolved] = useState<Record<string, string | { error: string }>>({});
  const [editing, setEditing] = useState<Launcher | null>(null);
  const [form] = Form.useForm<Launcher>();

  useEffect(() => {
    (async () => {
      const r: Record<string, string | { error: string }> = {};
      for (const l of store.launchers) {
        try {
          r[l.id] = await api.checkLauncher(l.program);
        } catch (e) {
          r[l.id] = { error: errText(e) };
        }
      }
      setResolved(r);
    })();
  }, [store.launchers]);

  const openEdit = (l: Launcher | null) => {
    const v = l ?? { id: "", name: "", program: "", args: '"{path}"', terminal: false, builtin: false, sort: 0 };
    setEditing(v);
    form.setFieldsValue(v);
  };

  const saveEdit = async () => {
    const v = await form.validateFields();
    try {
      await api.saveLauncher({ ...editing!, ...v });
      await store.reloadLaunchers();
      setEditing(null);
      message.success("已保存");
    } catch (e) {
      message.error(errText(e));
    }
  };

  return (
    <Section
      title="打开方式"
      extra={
        <Button size="small" icon={<PlusOutlined />} onClick={() => openEdit(null)}>
          新增自定义命令
        </Button>
      }
    >
      <Space style={{ marginBottom: 12 }}>
        默认打开方式：
        <Select
          style={{ width: 200 }}
          value={store.settings?.defaultLauncher}
          options={store.launchers.map((l) => ({ value: l.id, label: l.name }))}
          onChange={(v) => store.saveSettings({ defaultLauncher: v })}
        />
        <Typography.Text type="secondary">单个项目可以在详情里另外指定</Typography.Text>
      </Space>
      <Table<Launcher>
        rowKey="id"
        size="small"
        pagination={false}
        dataSource={store.launchers}
        columns={[
          { title: "名称", dataIndex: "name", width: 150, render: (n: string, l) => <Space>{n}{l.builtin && <Tag>内置</Tag>}</Space> },
          { title: "程序", dataIndex: "program", ellipsis: true },
          { title: "参数", dataIndex: "args", width: 150, render: (a: string) => <Typography.Text code>{a || "（无）"}</Typography.Text> },
          {
            title: "检测",
            key: "check",
            width: 260,
            ellipsis: true,
            render: (_, l) => {
              const r = resolved[l.id];
              if (r === undefined) return "…";
              return typeof r === "string" ? (
                <Space>
                  <CheckCircleFilled style={{ color: "var(--ok)" }} />
                  <Typography.Text type="secondary" ellipsis={{ tooltip: r }} style={{ maxWidth: 220 }}>
                    {r}
                  </Typography.Text>
                </Space>
              ) : (
                <Space>
                  <CloseCircleFilled style={{ color: "var(--err)" }} />
                  <Typography.Text type="danger">未找到</Typography.Text>
                </Space>
              );
            },
          },
          {
            title: "",
            key: "ops",
            width: 90,
            render: (_, l) => (
              <Space>
                {l.program !== "explorer" && <Button size="small" type="text" icon={<EditOutlined />} onClick={() => openEdit(l)} />}
                {!l.builtin && (
                  <Popconfirm
                    title="删除这个打开方式？"
                    onConfirm={async () => {
                      try {
                        await api.deleteLauncher(l.id);
                        await store.reloadLaunchers();
                      } catch (e) {
                        message.error(errText(e));
                      }
                    }}
                  >
                    <Button size="small" type="text" danger icon={<DeleteOutlined />} />
                  </Popconfirm>
                )}
              </Space>
            ),
          },
        ]}
      />
      <Modal open={!!editing} title={editing?.id ? "编辑打开方式" : "新增自定义命令"} onCancel={() => setEditing(null)} onOk={saveEdit} okText="保存" cancelText="取消">
        <Form form={form} layout="vertical">
          <Form.Item name="name" label="名称" rules={[{ required: true, message: "请填写名称" }]}>
            <Input placeholder="例如 Cursor" disabled={editing?.builtin} />
          </Form.Item>
          <Form.Item
            name="program"
            label="程序"
            rules={[{ required: true, message: "请填写程序" }]}
            tooltip="可以填 PATH 中的命令名（如 cursor、idea64.exe），也可以填完整路径"
          >
            <Input
              placeholder="例如 cursor 或 C:\\Program Files\\JetBrains\\...\\idea64.exe"
              addonAfter={
                <FolderOpenOutlined
                  onClick={async () => {
                    const f = await openDialog({ filters: [{ name: "程序", extensions: ["exe", "cmd", "bat"] }] });
                    if (typeof f === "string") form.setFieldValue("program", f);
                  }}
                />
              }
            />
          </Form.Item>
          <Form.Item name="args" label="参数模板" tooltip="{path} 会替换为项目路径，作为一个完整参数传入，不会经过命令行拼接">
            <Input placeholder={'例如 "{path}" 或 --new-window "{path}"'} />
          </Form.Item>
          <Form.Item name="terminal" valuePropName="checked">
            <Checkbox>这是终端类程序（打开新的控制台窗口）</Checkbox>
          </Form.Item>
        </Form>
      </Modal>
    </Section>
  );
}

function ProjectsRootSection({ s }: { s: Settings }) {
  const store = useStore();
  const { message } = App.useApp();
  const [def, setDef] = useState("");
  const [val, setVal] = useState(s.newProjectRoot);
  useEffect(() => {
    api.newProjectRoot().then((r) => setDef(r.defaultPath));
  }, []);
  useEffect(() => setVal(s.newProjectRoot), [s.newProjectRoot]);
  const save = async (v: string) => {
    try {
      await store.saveSettings({ newProjectRoot: v.trim() });
      message.success(v.trim() ? "已保存" : "已恢复默认位置");
    } catch (e) {
      message.error(errText(e));
    }
  };
  return (
    <Section title="新建 / 克隆项目">
      <Form layout="vertical">
        <Form.Item label="默认放在哪个文件夹下" extra={`留空表示使用程序自带的 projects 文件夹：${def}`}>
          <Space.Compact style={{ width: "100%" }}>
            <Input value={val} placeholder={def} onChange={(e) => setVal(e.target.value)} />
            <Button
              icon={<FolderOpenOutlined />}
              onClick={async () => {
                const d = await openDialog({ directory: true });
                if (typeof d === "string") setVal(d);
              }}
            />
            <Button type="primary" disabled={val.trim() === s.newProjectRoot.trim()} onClick={() => save(val)}>
              保存
            </Button>
            <Button disabled={!s.newProjectRoot} onClick={() => save("")}>
              恢复默认
            </Button>
          </Space.Compact>
        </Form.Item>
      </Form>
    </Section>
  );
}

function MigrationSection({ s }: { s: Settings }) {
  const store = useStore();
  const { message } = App.useApp();
  const [root, setRoot] = useState(s.migrationRoot);
  const [tpl, setTpl] = useState(s.pathTemplate);
  const [preview, setPreview] = useState<{ ok: boolean; text: string }>({ ok: true, text: "" });
  // 留空时和“新建 / 克隆项目”用同一个文件夹；新建项目的位置改了，这里跟着变
  const [def, setDef] = useState("");
  useEffect(() => {
    api.newProjectRoot().then((r) => setDef(r.path));
  }, [s.newProjectRoot]);

  useEffect(() => {
    const t = setTimeout(async () => {
      try {
        setPreview({ ok: true, text: await api.previewTemplate(root.trim() || def || "D:\\Projects", tpl) });
      } catch (e) {
        setPreview({ ok: false, text: errText(e) });
      }
    }, 200);
    return () => clearTimeout(t);
  }, [root, tpl, def]);

  const save = async () => {
    try {
      await store.saveSettings({ migrationRoot: root.trim(), pathTemplate: tpl.trim() });
      message.success("已保存");
    } catch (e) {
      message.error(errText(e));
    }
  };

  const dirty = root !== s.migrationRoot || tpl !== s.pathTemplate;

  return (
    <Section title="迁移">
      <Form layout="vertical">
        <Form.Item
          label="迁移根目录"
          tooltip="项目会被整理到这个目录下"
          extra={`留空表示和新建 / 克隆项目放在同一个文件夹：${def}`}
        >
          <Space.Compact style={{ width: "100%" }}>
            <Input value={root} onChange={(e) => setRoot(e.target.value)} placeholder={def} allowClear />
            <Button
              icon={<FolderOpenOutlined />}
              onClick={async () => {
                const d = await openDialog({ directory: true });
                if (typeof d === "string") setRoot(d);
              }}
            />
          </Space.Compact>
        </Form.Item>
        <Form.Item
          label="路径模板"
          extra={
            <span>
              可用占位符：<Typography.Text code>{"{root}"}</Typography.Text> 根目录、
              <Typography.Text code>{"{category}"}</Typography.Text> 分类（多级会生成多层目录）、
              <Typography.Text code>{"{status}"}</Typography.Text> 状态、
              <Typography.Text code>{"{stack}"}</Typography.Text> 技术栈、
              <Typography.Text code>{"{name}"}</Typography.Text> 名称、
              <Typography.Text code>{"{host}"}</Typography.Text>/<Typography.Text code>{"{owner}"}</Typography.Text> Git 远程地址的主机和所有者（没有远程地址时为“本地”）
            </span>
          }
        >
          <Input value={tpl} onChange={(e) => setTpl(e.target.value)} />
        </Form.Item>
        <Form.Item label="示例效果">
          {preview.ok ? <Typography.Text code>{preview.text}</Typography.Text> : <Typography.Text type="danger">{preview.text}</Typography.Text>}
        </Form.Item>
        <Space>
          <Button type="primary" disabled={!dirty} onClick={save}>
            保存
          </Button>
          <Checkbox checked={s.hashVerify} onChange={(e) => store.saveSettings({ hashVerify: e.target.checked })}>
            复制后逐个文件比对 SHA-256（更可靠，但更慢）
          </Checkbox>
        </Space>
      </Form>
    </Section>
  );
}

function DataSection() {
  const store = useStore();
  const { message } = App.useApp();
  const [imp, setImp] = useState<{ path: string; preview: ImportPreview } | null>(null);
  const [opts, setOpts] = useState<ImportOptions>({ overwriteExisting: false, importSettings: false, importLaunchers: true });

  const doExport = async () => {
    const d = new Date();
    const name = `projects-${d.getFullYear()}${String(d.getMonth() + 1).padStart(2, "0")}${String(d.getDate()).padStart(2, "0")}.json`;
    const path = await saveDialog({ defaultPath: name, filters: [{ name: "JSON", extensions: ["json"] }] });
    if (!path) return;
    try {
      const n = await api.exportJson(path);
      message.success(`已导出 ${n} 个项目到 ${path}`);
    } catch (e) {
      message.error(errText(e));
    }
  };

  const doImport = async () => {
    const path = await openDialog({ filters: [{ name: "JSON", extensions: ["json"] }] });
    if (typeof path !== "string") return;
    try {
      setImp({ path, preview: await api.importPreview(path) });
    } catch (e) {
      message.error(errText(e));
    }
  };

  const apply = async () => {
    if (!imp) return;
    try {
      const r = await api.importApply(imp.path, opts);
      setImp(null);
      await Promise.all([store.reloadProjects(), store.reloadLaunchers()]);
      if (opts.importSettings) location.reload();
      message.success(`导入完成：新增 ${r.added}，更新 ${r.updated}，跳过 ${r.skipped}`);
      store.refreshGit();
    } catch (e) {
      message.error(errText(e));
    }
  };

  const info = store.info;
  return (
    <Section title="数据">
      <Descriptions size="small" column={1} bordered style={{ marginBottom: 12 }}>
        <Descriptions.Item label="数据库">
          <Typography.Text copyable>{info?.dbPath}</Typography.Text>
        </Descriptions.Item>
        <Descriptions.Item label="Git">{info?.gitVersion ?? <Typography.Text type="danger">未检测到 Git，Git 信息不可用</Typography.Text>}</Descriptions.Item>
        <Descriptions.Item label="版本">
          {info?.version}（数据库结构 v{info?.schemaVersion}）
        </Descriptions.Item>
      </Descriptions>
      <Space>
        <Button onClick={doExport}>导出 JSON…</Button>
        <Button onClick={doImport}>导入 JSON…</Button>
      </Space>
      <Modal open={!!imp} title="导入预览" width={640} onCancel={() => setImp(null)} onOk={apply} okText="导入" cancelText="取消">
        {imp && (
          <Space orientation="vertical" style={{ width: "100%" }}>
            <Typography.Text type="secondary">文件导出于 {imp.preview.exportedAt}</Typography.Text>
            <div>
              新项目 <b>{imp.preview.newProjects.length}</b> 个，与现有记录不同 <b>{imp.preview.conflicts.length}</b> 个，完全相同{" "}
              <b>{imp.preview.unchanged}</b> 个。
            </div>
            {imp.preview.conflicts.length > 0 && (
              <Table
                size="small"
                rowKey="path"
                pagination={false}
                scroll={{ y: 220 }}
                dataSource={imp.preview.conflicts}
                columns={[
                  { title: "项目", dataIndex: "name", width: 140 },
                  {
                    title: "差异（现有 → 文件中）",
                    key: "c",
                    render: (_, c) =>
                      c.changes.map((x) => (
                        <div key={x.field} style={{ fontSize: 12 }}>
                          {x.field}：{x.old || "（空）"} → {x.new || "（空）"}
                        </div>
                      )),
                  },
                ]}
              />
            )}
            <Checkbox checked={opts.overwriteExisting} onChange={(e) => setOpts({ ...opts, overwriteExisting: e.target.checked })}>
              用文件中的内容覆盖已存在的项目（不勾选则保留现有记录）
            </Checkbox>
            <Checkbox
              checked={opts.importLaunchers}
              disabled={!imp.preview.customLaunchers}
              onChange={(e) => setOpts({ ...opts, importLaunchers: e.target.checked })}
            >
              导入自定义打开方式（{imp.preview.customLaunchers} 个）
            </Checkbox>
            <Checkbox
              checked={opts.importSettings}
              disabled={!imp.preview.hasSettings}
              onChange={(e) => setOpts({ ...opts, importSettings: e.target.checked })}
            >
              导入设置和扫描目录（会覆盖当前设置）
            </Checkbox>
          </Space>
        )}
      </Modal>
    </Section>
  );
}

export function SettingsPage() {
  const store = useStore();
  const { message } = App.useApp();
  const s = store.settings;
  const [shortcut, setShortcut] = useState(s?.globalShortcut ?? "");
  useEffect(() => setShortcut(s?.globalShortcut ?? ""), [s?.globalShortcut]);
  const { mica } = useThemeInfo();
  if (!s) return null;

  const save = async (patch: Partial<Settings>) => {
    try {
      await store.saveSettings(patch);
      return true;
    } catch (e) {
      message.error(errText(e));
      return false;
    }
  };

  return (
    <div className="page-scroll settings-page">
      <Section title="外观">
        <Form layout="horizontal" labelCol={{ flex: "100px" }}>
          <Form.Item label="主题">
            <Radio.Group
              value={s.theme}
              onChange={(e) => save({ theme: e.target.value })}
              options={[
                { value: "light", label: "亮色" },
                { value: "dark", label: "暗色" },
                { value: "system", label: "跟随系统" },
              ]}
              optionType="button"
            />
          </Form.Item>
          <Form.Item
            label="主题色"
            extra={
              (s.accent === "system" ? "跟随 Windows 设置 → 个性化 → 颜色 里的强调色，系统里改了这里会跟着变。" : "") +
              "主题色用在侧栏当前项、链接、勾选框、选中行和进度条上；主按钮固定用深色，底色和标签颜色固定不变。选“自定义”的暖橘 #E8611A 和这套配色最协调。"
            }
          >
            <Space wrap>
              <Radio.Group
                value={s.accent === "system" ? "system" : "custom"}
                onChange={(e) => save({ accent: e.target.value === "system" ? "system" : DEFAULT_ACCENT })}
                options={[
                  { value: "system", label: "跟随系统" },
                  { value: "custom", label: "自定义" },
                ]}
                optionType="button"
              />
              {s.accent !== "system" && (
                <ColorPicker
                  value={s.accent}
                  disabledAlpha
                  presets={[{ label: "推荐", colors: ["#e8611a", "#d9822b", "#c2410c", "#4a6fa5", "#0078d4", "#2e9d6b", "#7c4dff", "#d03b6a", "#595959"] }]}
                  onChangeComplete={(c) => save({ accent: c.toHexString() })}
                  showText
                />
              )}
            </Space>
          </Form.Item>
          <Form.Item
            label="半透明"
            extra={
              mica
                ? "窗口底色和侧栏透出 Windows 的 Mica 材质，弹窗、菜单是磨砂纸；表格、卡片、编辑器保持不透明。窗口不在前台时 Mica 会变成纯色。"
                : "需要 Windows 11 的 Mica 材质，当前系统不支持，打开也不会生效。"
            }
          >
            <Switch checked={s.glass} onChange={(v) => save({ glass: v })} />
          </Form.Item>
          <Form.Item label="列表样式">
            <Radio.Group
              value={s.viewMode}
              onChange={(e) => save({ viewMode: e.target.value })}
              options={[
                { value: "table", label: "表格" },
                { value: "card", label: "卡片" },
              ]}
              optionType="button"
            />
          </Form.Item>
        </Form>
      </Section>

      <Section title="托盘与快捷键">
        <Form layout="horizontal" labelCol={{ flex: "160px" }}>
          <Form.Item label="关闭窗口时">
            <Radio.Group
              value={s.closeToTray}
              onChange={(e) => save({ closeToTray: e.target.value })}
              options={[
                { value: true, label: "最小化到托盘" },
                { value: false, label: "直接退出" },
              ]}
            />
          </Form.Item>
          <Form.Item label="快速搜索快捷键" extra="点击输入框后按下组合键（需要包含 Ctrl / Alt / Shift 之一）。留空表示不使用。不建议用 Alt+Space，它是 Windows 窗口菜单的快捷键。">
            <Space>
              <Input
                style={{ width: 200 }}
                value={shortcut}
                placeholder="按下组合键"
                onKeyDown={(e) => {
                  if (e.key === "Tab") return;
                  e.preventDefault();
                  if (e.key === "Backspace" || e.key === "Delete") return setShortcut("");
                  const sc = shortcutFromEvent(e);
                  if (sc) setShortcut(sc);
                }}
                readOnly
              />
              <Button
                type="primary"
                disabled={shortcut === s.globalShortcut}
                onClick={async () => {
                  if (await save({ globalShortcut: shortcut })) {
                    message.success(shortcut ? `已设置为 ${shortcut}` : "已取消全局快捷键");
                    store.reloadInfo();
                  }
                }}
              >
                应用
              </Button>
            </Space>
          </Form.Item>
          {store.info?.shortcutError && <Alert type="warning" showIcon title={store.info.shortcutError} />}
        </Form>
      </Section>

      <LaunchersSection />

      <Section
        title="扫描规则"
        extra={
          <Button size="small" onClick={() => save({ markers: DEFAULT_MARKERS, excludes: DEFAULT_EXCLUDES })}>
            恢复默认
          </Button>
        }
      >
        <Form layout="vertical">
          <Form.Item label="项目标志文件" extra="文件夹里有其中任意一个，就识别为项目。支持 * 通配符，例如 *.sln。">
            <Select mode="tags" value={s.markers} onChange={(v) => save({ markers: v })} tokenSeparators={[","]} />
          </Form.Item>
          <Form.Item label="排除目录" extra="扫描时跳过这些名字的目录（不区分大小写，支持 *）。">
            <Select mode="tags" value={s.excludes} onChange={(v) => save({ excludes: v })} tokenSeparators={[","]} />
          </Form.Item>
        </Form>
      </Section>

      <ProjectsRootSection s={s} />

      <MigrationSection s={s} />

      <DataSection />
    </div>
  );
}
