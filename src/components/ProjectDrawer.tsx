// 右侧详情抽屉：编辑名称、分类、状态、标签、备注、默认打开方式；查看 Git 和磁盘信息。
import { App, AutoComplete, Button, Descriptions, Drawer, Form, Input, Select, Space, Spin, Switch, Tag, Typography } from "antd";
import { CheckCircleOutlined, ExclamationCircleOutlined, LoadingOutlined } from "@ant-design/icons";
import { useCallback, useEffect, useRef, useState } from "react";
import { api, errText, STATUS_LABEL, type EnvProjectUse, type Project, type ProjectDetails, type Status } from "../api";
import { fullTime, humanSize } from "../lib/format";
import { useNav } from "../nav";
import { useStore } from "../store";
import type { ProjectActions } from "./actions";
import { GitBadge } from "./GitBadge";
import { OpenButton } from "./OpenButton";

interface FormValues {
  name: string;
  category: string;
  status: Status;
  tags: string[];
  notes: string;
  favorite: boolean;
  defaultLauncher: string;
}

/** 这个项目用到电脑上的哪些运行环境（按项目里的版本锁定文件、虚拟环境等判断） */
function EnvUses({ projectId }: { projectId: number }) {
  const nav = useNav();
  const [uses, setUses] = useState<EnvProjectUse[] | null>(null);

  useEffect(() => {
    setUses(null);
    api.envProject(projectId).then(setUses, () => setUses([]));
  }, [projectId]);

  if (!uses) return <Spin size="small" />;
  if (!uses.length) return <>—</>;
  return (
    <>
      {uses.map((u) => (
        <div key={u.installId}>
          {u.name} <span className="muted-small">· {u.via}</span>
        </div>
      ))}
      <a
        onClick={() => {
          nav.edit(null);
          nav.setPage("env");
        }}
      >
        去运行环境页查看
      </a>
    </>
  );
}

/** 底栏的保存状态：改动会自动保存，这里告诉用户进行到哪一步 */
function SaveHint({ state }: { state: "idle" | "saving" | "saved" | "error" }) {
  if (state === "saving")
    return (
      <Typography.Text type="secondary">
        <LoadingOutlined /> 正在保存…
      </Typography.Text>
    );
  if (state === "saved")
    return (
      <Typography.Text type="success">
        <CheckCircleOutlined /> 已自动保存
      </Typography.Text>
    );
  if (state === "error")
    return (
      <Typography.Text type="danger">
        <ExclamationCircleOutlined /> 保存失败
      </Typography.Text>
    );
  return <Typography.Text type="secondary">改动会自动保存</Typography.Text>;
}

export function ProjectDrawer({ actions }: { actions: ProjectActions }) {
  const nav = useNav();
  const store = useStore();
  const { message } = App.useApp();
  const p: Project | undefined = store.projects.find((x) => x.id === nav.editId);
  const [form] = Form.useForm<FormValues>();
  const [details, setDetails] = useState<ProjectDetails | null>(null);
  const [loadingDetails, setLoadingDetails] = useState(false);

  // 自动保存：输入停顿 600ms 后保存；切换项目、关闭抽屉时立即保存，不会丢改动。
  // pending 记的是“哪个项目、改成什么”，切换项目后表单被换掉也不影响上一个项目的保存。
  const [saveState, setSaveState] = useState<"idle" | "saving" | "saved" | "error">("idle");
  const pending = useRef<{ id: number; values: Partial<FormValues> } | null>(null);
  const timer = useRef<ReturnType<typeof setTimeout> | null>(null);
  const chain = useRef<Promise<void>>(Promise.resolve());
  const lastName = useRef("");

  const reload = store.reloadProjects;
  const flush = useCallback(() => {
    if (timer.current) clearTimeout(timer.current);
    timer.current = null;
    const job = pending.current;
    pending.current = null;
    if (!job) return chain.current;
    // 依次保存，后一次总在前一次完成之后，顺序不会乱
    chain.current = chain.current.then(async () => {
      setSaveState("saving");
      try {
        await api.updateProject(job.id, job.values);
        await reload();
        setSaveState((s) => (pending.current ? s : "saved"));
      } catch (e) {
        // 项目刚被移除时不用再提示
        if (errText(e).includes("项目不存在")) return setSaveState("idle");
        setSaveState("error");
        message.error(`保存失败：${errText(e)}`);
      }
    });
    return chain.current;
  }, [reload, message]);

  /** 当前项目在抽屉里被用户改过的字段 */
  const touched = useRef<Set<string>>(new Set());

  const onValuesChange = (changed: Partial<FormValues>, all: FormValues) => {
    if (!p) return;
    for (const k of Object.keys(changed)) touched.current.add(k);
    // 只保存改过的字段，别处同时改了其他字段也不会被抽屉里的旧值盖掉
    const values: Partial<FormValues> = {};
    for (const k of touched.current) (values as Record<string, unknown>)[k] = all[k as keyof FormValues];
    if (values.defaultLauncher !== undefined) values.defaultLauncher = values.defaultLauncher ?? "";
    // 名称清空时先不保存名称（名称不能为空），其他字段照常保存
    if ("name" in values) {
      if (all.name?.trim()) lastName.current = all.name;
      else values.name = lastName.current;
    }
    pending.current = { id: p.id, values };
    if (timer.current) clearTimeout(timer.current);
    timer.current = setTimeout(flush, 600);
  };

  // 切换项目或关闭抽屉时（以及组件卸载时）把没保存的改动立即保存
  useEffect(() => () => void flush(), [p?.id, flush]);

  // 抽屉开着时在别处改了这个项目（右键“编辑备注”、点星标收藏、改状态），表单跟着更新，
  // 否则下次自动保存会把旧值写回去。
  // 用户在抽屉里动过的字段不跟着更新：保存后后端会规范化（如去掉分类末尾的 /），不能覆盖正在输入的内容。
  useEffect(() => {
    if (!p) return;
    const t = touched.current;
    const patch: Partial<FormValues> = {};
    if (!t.has("notes")) patch.notes = p.notes;
    if (!t.has("favorite")) patch.favorite = p.favorite;
    if (!t.has("status")) patch.status = p.status;
    if (!t.has("category")) patch.category = p.category;
    if (!t.has("tags")) patch.tags = p.tags;
    form.setFieldsValue(patch);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [p?.notes, p?.favorite, p?.status, p?.category, p?.tags.join("\n")]);

  useEffect(() => {
    if (!p) return;
    lastName.current = p.name;
    touched.current = new Set();
    setSaveState("idle");
    form.setFieldsValue({
      name: p.name,
      category: p.category,
      status: p.status,
      tags: p.tags,
      notes: p.notes,
      favorite: p.favorite,
      defaultLauncher: p.defaultLauncher ?? "",
    });
    setDetails(null);
    // 只在切换项目时重置表单
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [p?.id]);

  const loadDetails = async () => {
    if (!p) return;
    setLoadingDetails(true);
    try {
      setDetails(await api.projectDetails(p.id));
    } catch (e) {
      message.error(errText(e));
    } finally {
      setLoadingDetails(false);
    }
  };

  const g = p ? store.git[p.id] : undefined;

  return (
    <Drawer
      open={!!p}
      onClose={() => nav.edit(null)}
      size={460}
      title={p?.name}
      mask={false}
      extra={
        p && (
          <Space>
            <OpenButton p={p} actions={actions} size="middle" />
          </Space>
        )
      }
      footer={
        <Space style={{ display: "flex", justifyContent: "space-between" }}>
          <Button danger onClick={() => p && flush().then(() => actions.remove([p]))}>
            从列表移除
          </Button>
          <Space>
            <SaveHint state={saveState} />
            <Button onClick={() => nav.edit(null)}>关闭</Button>
          </Space>
        </Space>
      }
    >
      {p && (
        <>
          <Form form={form} layout="vertical" requiredMark={false} onValuesChange={onValuesChange}>
            <Form.Item name="name" label="名称" rules={[{ required: true, whitespace: true, message: "名称不能为空" }]}>
              <Input />
            </Form.Item>
            <Form.Item name="category" label="分类" tooltip="用 / 分隔多级，例如 工作/客户A">
              <AutoComplete
                options={actions.categories}
                allowClear
                placeholder="未分类"
                filterOption={(input, opt) => (opt?.value ?? "").toLowerCase().includes(input.toLowerCase())}
              />
            </Form.Item>
            <Space style={{ width: "100%" }} styles={{ item: { flex: 1 } }}>
              <Form.Item name="status" label="状态">
                <Select options={(Object.keys(STATUS_LABEL) as Status[]).map((s) => ({ value: s, label: STATUS_LABEL[s] }))} />
              </Form.Item>
              <Form.Item name="defaultLauncher" label="默认打开方式">
                <Select
                  options={[
                    { value: "", label: `跟随全局（${actions.launcherName(store.settings?.defaultLauncher ?? "")}）` },
                    ...store.launchers.map((l) => ({ value: l.id, label: l.name })),
                  ]}
                />
              </Form.Item>
              <Form.Item name="favorite" label="收藏" valuePropName="checked">
                <Switch />
              </Form.Item>
            </Space>
            <Form.Item name="tags" label="标签">
              <Select mode="tags" options={actions.allTags} placeholder="输入后回车" />
            </Form.Item>
            <Form.Item name="notes" label="备注">
              <Input.TextArea autoSize={{ minRows: 3, maxRows: 8 }} />
            </Form.Item>
          </Form>

          <Descriptions column={1} size="small" bordered title="信息">
            <Descriptions.Item label="路径">
              <Typography.Text copyable={{ text: p.path }} style={{ wordBreak: "break-all" }}>
                {p.path}
              </Typography.Text>
            </Descriptions.Item>
            <Descriptions.Item label="技术栈">{p.stacks.join("、") || "—"}</Descriptions.Item>
            <Descriptions.Item label="运行环境">{p.exists ? <EnvUses projectId={p.id} /> : "—"}</Descriptions.Item>
            <Descriptions.Item label="添加时间">{fullTime(p.addedAt)}</Descriptions.Item>
            <Descriptions.Item label="最近打开">{fullTime(p.lastOpenedAt)}</Descriptions.Item>
            <Descriptions.Item label="最近修改">{fullTime(p.modifiedAt)}</Descriptions.Item>
            <Descriptions.Item label="Git">
              {p.exists ? <GitBadge info={g} /> : "—"}
              {g?.lastCommit && (
                <div className="muted-small">
                  {g.lastCommit.subject} · {fullTime(g.lastCommit.date)} · {g.lastCommit.hash.slice(0, 8)}
                </div>
              )}
            </Descriptions.Item>
            <Descriptions.Item label="远程地址">
              {g?.remote ?? p.gitRemote ?? "—"}
            </Descriptions.Item>
            <Descriptions.Item label="磁盘占用">
              {loadingDetails ? (
                <Spin size="small" />
              ) : details ? (
                `${humanSize(details.bytes)}（${details.files} 个文件）`
              ) : (
                <Button size="small" onClick={loadDetails} disabled={!p.exists}>
                  计算
                </Button>
              )}
            </Descriptions.Item>
            <Descriptions.Item label="标志文件">
              {details ? details.markers.map((m) => <Tag key={m}>{m}</Tag>) : "—"}
            </Descriptions.Item>
          </Descriptions>
        </>
      )}
    </Drawer>
  );
}
