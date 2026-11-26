// 新建项目：在母文件夹下创建同名文件夹，可选 git init 和 README.md，然后登记到列表。
import { App, AutoComplete, Checkbox, Form, Input, Modal, Select, Space, Typography } from "antd";
import { FolderOpenOutlined } from "@ant-design/icons";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { useEffect, useMemo, useState } from "react";
import { api, errText } from "../api";
import { joinPath } from "../lib/format";
import { useStore } from "../store";

interface Values {
  name: string;
  parent: string;
  category: string;
  tags: string[];
  notes: string;
  gitInit: boolean;
  readme: boolean;
  openAfter: boolean;
}

const BAD = /[<>:"/\\|?*\x00-\x1f]/;

export function NewProjectModal({ open, onClose, defaultCategory }: { open: boolean; onClose: () => void; defaultCategory?: string }) {
  const store = useStore();
  const { message } = App.useApp();
  const [form] = Form.useForm<Values>();
  const [saving, setSaving] = useState(false);
  const name = Form.useWatch("name", form) ?? "";
  const parent = Form.useWatch("parent", form) ?? "";
  const hasGit = !!store.info?.gitVersion;

  useEffect(() => {
    if (!open) return;
    api.newProjectRoot().then((root) =>
      form.setFieldsValue({
        name: "",
        parent: root.path,
        category: defaultCategory ?? "",
        tags: [],
        notes: "",
        gitInit: hasGit,
        readme: true,
        openAfter: true,
      }),
    );
  }, [open, defaultCategory, hasGit, form]);

  const categories = useMemo(
    () => [...new Set(store.projects.map((p) => p.category).filter(Boolean))].sort().map((c) => ({ value: c })),
    [store.projects],
  );
  const tags = useMemo(() => [...new Set(store.projects.flatMap((p) => p.tags))].sort().map((t) => ({ value: t, label: t })), [store.projects]);

  const submit = async () => {
    const v = await form.validateFields();
    setSaving(true);
    try {
      const p = await api.createProject({
        name: v.name.trim(),
        parent: v.parent.trim(),
        category: v.category ?? "",
        tags: v.tags ?? [],
        notes: v.notes ?? "",
        gitInit: v.gitInit,
        readme: v.readme,
      });
      await store.reloadProjects();
      store.refreshGit([p.id]);
      message.success(`已创建 ${p.path}`);
      onClose();
      if (v.openAfter) api.openWith(p.id).catch((e) => message.error(errText(e)));
    } catch (e) {
      message.error(errText(e));
    } finally {
      setSaving(false);
    }
  };

  return (
    <Modal open={open} title="新建项目" onCancel={onClose} onOk={submit} okText="创建" cancelText="取消" confirmLoading={saving} width={560} destroyOnHidden>
      <Form form={form} layout="vertical" requiredMark={false}>
        <Form.Item
          name="name"
          label="名称（也是文件夹名）"
          rules={[
            { required: true, whitespace: true, message: "请填写名称" },
            {
              validator: (_, v: string) =>
                v && BAD.test(v) ? Promise.reject(new Error('不能包含 < > : " / \\ | ? *')) : v && /[. ]$/.test(v) ? Promise.reject(new Error("不能以点或空格结尾")) : Promise.resolve(),
            },
          ]}
        >
          <Input autoFocus placeholder="例如 shop-admin" onPressEnter={submit} />
        </Form.Item>
        <Form.Item name="parent" label="放在哪个文件夹下" rules={[{ required: true, message: "请选择母文件夹" }]} style={{ marginBottom: 4 }}>
          <Input
            placeholder="例如 D:\Projects"
            addonAfter={
              <FolderOpenOutlined
                onClick={async () => {
                  const d = await openDialog({ directory: true, title: "选择母文件夹" });
                  if (typeof d === "string") form.setFieldValue("parent", d);
                }}
              />
            }
          />
        </Form.Item>
        <Typography.Paragraph type="secondary" style={{ fontSize: 12 }}>
          将创建：{name.trim() && parent.trim() ? <Typography.Text code>{joinPath(parent.trim(), name.trim())}</Typography.Text> : "—"}
        </Typography.Paragraph>
        <Space style={{ width: "100%" }} styles={{ item: { flex: 1 } }}>
          <Form.Item name="category" label="分类">
            <AutoComplete options={categories} placeholder="例如 工作/客户A" allowClear />
          </Form.Item>
          <Form.Item name="tags" label="标签">
            <Select mode="tags" options={tags} placeholder="输入后回车" />
          </Form.Item>
        </Space>
        <Form.Item name="notes" label="备注（会写进 README.md）">
          <Input.TextArea autoSize={{ minRows: 2, maxRows: 5 }} />
        </Form.Item>
        <Space wrap>
          <Form.Item name="gitInit" valuePropName="checked" noStyle>
            <Checkbox disabled={!hasGit}>初始化 Git 仓库{hasGit ? "" : "（未检测到 Git）"}</Checkbox>
          </Form.Item>
          <Form.Item name="readme" valuePropName="checked" noStyle>
            <Checkbox>生成 README.md</Checkbox>
          </Form.Item>
          <Form.Item name="openAfter" valuePropName="checked" noStyle>
            <Checkbox>创建后用默认程序打开</Checkbox>
          </Form.Item>
        </Space>
      </Form>
    </Modal>
  );
}
