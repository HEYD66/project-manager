// 运行环境 → 命令与 PATH：敲命令时实际运行哪个文件、PATH 的顺序、修改记录和恢复。
import { App, Button, Card, Empty, Table, Tooltip } from "antd";
import { useCallback, useEffect, useState } from "react";
import { api, errText, type EnvBackup, type EnvCommand, type EnvPathEntry } from "../../api";
import { fullTime, relativeTime } from "../../lib/format";
import { Chip } from "../Chips";
import { useEnv } from "./shared";

function PathTable({ rows, start }: { rows: EnvPathEntry[]; start: number }) {
  return (
    <Table<EnvPathEntry & { n: number }>
      rowKey="n"
      size="small"
      pagination={false}
      dataSource={rows.map((e, i) => ({ ...e, n: start + i }))}
      rowClassName={(e) => (e.exists ? "" : "env-row-dead")}
      columns={[
        { title: "顺序", dataIndex: "n", width: 56, align: "right", render: (n: number) => <span className="num muted-small">{n}</span> },
        { title: "目录", dataIndex: "path", ellipsis: true, render: (p: string) => <span className="mono env-path-text">{p}</span> },
        {
          title: "里面的命令",
          dataIndex: "provides",
          width: 260,
          ellipsis: true,
          render: (cmds: string[]) => (cmds.length ? <span className="mono env-cmds">{cmds.join("  ")}</span> : <span className="muted-small">—</span>),
        },
        {
          title: "状态",
          key: "state",
          width: 96,
          render: (_, e) =>
            !e.exists ? <Chip dot="err">不存在</Chip> : e.duplicate ? <Chip dot="warn">重复</Chip> : <span className="muted-small">正常</span>,
        },
      ]}
    />
  );
}

function Backups() {
  const { scan, reload } = useEnv();
  const { message, modal } = App.useApp();
  const [list, setList] = useState<EnvBackup[] | null>(null);
  const load = useCallback(() => api.envBackups().then(setList).catch((e) => message.error(errText(e))), [message]);
  // 每次扫描结果变化（改过、恢复过）都重新读一次
  useEffect(() => {
    load();
  }, [load, scan.scannedAt]);

  const restore = (b: EnvBackup) =>
    modal.confirm({
      title: "恢复到这次修改之前？",
      content: `你账户的 PATH 和相关环境变量会恢复成 ${fullTime(b.at)} 改之前的样子。恢复前会再备份一次当前状态，恢复错了还能改回来。新开的终端才生效。`,
      okText: "恢复",
      cancelText: "取消",
      onOk: async () => {
        try {
          await api.envRestore(b.id);
          message.success("已恢复，新开的终端窗口才会生效");
          await reload();
        } catch (e) {
          message.error(errText(e));
        }
      },
    });

  return (
    <Card size="small" title="修改记录">
      <Table<EnvBackup>
        rowKey="id"
        size="small"
        pagination={false}
        loading={!list}
        dataSource={list ?? []}
        locale={{ emptyText: <Empty image={Empty.PRESENTED_IMAGE_SIMPLE} description="还没有改过。每次修改前都会自动备份到这里，随时可以恢复。" /> }}
        columns={[
          {
            title: "时间",
            dataIndex: "at",
            width: 140,
            render: (at: string) => (
              <Tooltip title={fullTime(at)}>
                <span className="time-cell">{relativeTime(at)}</span>
              </Tooltip>
            ),
          },
          { title: "内容", dataIndex: "reason", ellipsis: true },
          {
            title: "操作",
            key: "ops",
            width: 120,
            render: (_, b) => (
              <Button type="link" size="small" onClick={() => restore(b)}>
                恢复到改之前
              </Button>
            ),
          },
        ]}
      />
    </Card>
  );
}

export function EnvCommands() {
  const { scan } = useEnv();
  const machine = scan.path.filter((e) => e.scope === "machine");
  const user = scan.path.filter((e) => e.scope === "user");

  return (
    <>
      <Card size="small" title="敲命令时用的是哪个">
        <Table<EnvCommand>
          rowKey="command"
          size="small"
          pagination={false}
          dataSource={scan.commands}
          columns={[
            { title: "命令", dataIndex: "command", width: 110, render: (c: string) => <span className="mono env-name">{c}</span> },
            {
              title: "实际运行的文件",
              key: "resolved",
              ellipsis: true,
              render: (_, c) =>
                c.resolved ? <span className="mono env-path-text">{c.resolved}</span> : <Chip dot="warn">找不到这个命令</Chip>,
            },
            { title: "版本", dataIndex: "version", width: 200, ellipsis: true, render: (v: string | null, c) => (c.resolved ? v ?? "未知" : <span className="muted-small">—</span>) },
            {
              title: "来自",
              dataIndex: "scope",
              width: 92,
              render: (s: EnvCommand["scope"]) => (s === "machine" ? "系统 PATH" : s === "user" ? "你的 PATH" : <span className="muted-small">—</span>),
            },
            {
              title: "被挡住的",
              key: "shadowed",
              width: 84,
              render: (_, c) =>
                c.shadowed.length ? (
                  <Tooltip
                    title={
                      <div>
                        PATH 里排在后面、用不到的同名文件：
                        {c.shadowed.map((s) => (
                          <div key={s} className="mono">
                            {s}
                          </div>
                        ))}
                      </div>
                    }
                  >
                    <Chip>{c.shadowed.length} 个</Chip>
                  </Tooltip>
                ) : (
                  <span className="muted-small">—</span>
                ),
            },
          ]}
        />
      </Card>

      <Card size="small" title="系统 PATH" extra={<span className="muted-small">{machine.length} 项 · 所有账户共用，改它需要管理员，本程序只看不改</span>}>
        <div className="env-card-intro">Windows 找命令时，先按顺序找系统 PATH，再找你的 PATH，用最先找到的那个。所以系统 PATH 里的永远优先。</div>
        <PathTable rows={machine} start={1} />
      </Card>

      <Card size="small" title="你的 PATH" extra={<span className="muted-small">{user.length} 项 · 只影响你这个账户</span>}>
        <PathTable rows={user} start={machine.length + 1} />
      </Card>

      <Backups />
    </>
  );
}
