import { App, Button, Table, Tooltip } from "antd";
import type { Key } from "react";
import { api, errText, type EnvTestDir } from "../../api";
import { fullTime, relativeTime } from "../../lib/format";
import { Chip } from "../Chips";
import { SizeText } from "./shared";

const STATUS: Record<EnvTestDir["status"], string> = {
  inUse: "正在使用",
  referenced: "脚本有引用",
  latest: "保留最新一份",
  candidate: "待确认",
  unknown: "使用情况未知",
};

/** 两处清理入口共用；整份用户数据始终手动选择，保护项不可勾选。 */
export function TestDirs({ rows, picked, onSelect, projectName }: {
  rows: EnvTestDir[];
  picked: string[];
  onSelect: (keys: string[]) => void;
  projectName?: (id: number) => string;
}) {
  const { message } = App.useApp();
  return (
    <Table<EnvTestDir>
      rowKey="id"
      size="small"
      pagination={false}
      dataSource={rows}
      scroll={{ x: 680 }}
      rowSelection={{
        selectedRowKeys: picked.filter((id) => rows.some((r) => r.id === id)),
        onChange: (keys: Key[]) => onSelect(keys as string[]),
        getCheckboxProps: (r) => ({ disabled: r.status !== "candidate" }),
      }}
      columns={[
        ...(projectName ? [{ title: "项目", key: "project", width: 130, ellipsis: true, render: (_: unknown, r: EnvTestDir) => projectName(r.projectId) }] : []),
        { title: "测试目录", key: "name", width: 240, ellipsis: true, render: (_, r) => <Tooltip title={<><div className="mono">{r.path}</div><div>同组：{r.group}</div></>}><span className="env-name">{r.name}</span></Tooltip> },
        { title: "内容 / 使用情况", key: "status", width: 220, render: (_, r) => <Tooltip title={r.reason}><span><Chip dot={r.status === "candidate" ? "warn" : "neutral"}>{STATUS[r.status]}</Chip><div className="muted-small">{r.kind === "profile" ? "缓存、设置，可能含账号和业务数据" : "测试工具脚本"}</div></span></Tooltip> },
        { title: "目录修改时间", key: "modified", width: 110, render: (_, r) => <Tooltip title={`${fullTime(r.modifiedAt)}（目录时间，不代表最后使用时间）`}><span className="time-cell">{relativeTime(r.modifiedAt)}</span></Tooltip> },
        { title: "大小", key: "size", width: 90, align: "right", render: (_, r) => <SizeText bytes={r.bytes} /> },
        { title: "", key: "reveal", width: 60, render: (_, r) => <Button type="link" size="small" onClick={() => api.envReveal(r.id).catch((e) => message.error(errText(e)))}>定位</Button> },
      ]}
    />
  );
}

export const TEST_DIR_HINT = "默认不选。仅按名称和结构发现测试副本，并未比较文件是否相同。检查运行进程和本项目内的脚本引用，保留同组最新一份；其他项目、动态拼接的路径可能查不到，请确认旧测试数据不再需要。";

export function TestDirWarning() {
  return <div>你选中了整份历史测试目录：账号登录、设置、邮箱或其他测试数据也会一起永久删除，无法自动重建。请确认这些数据已经不需要。</div>;
}
