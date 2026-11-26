// 运行环境 → 已安装：一张表，每项一行；点开一行看它是什么、装在哪、为什么这样建议、哪些项目在用。
import { Button, Card, Descriptions, Empty, Segmented, Table, Tooltip, Typography } from "antd";
import { useMemo } from "react";
import { api, type EnvInstall, type EnvKind } from "../../api";
import { AdviceChip, KIND_LABEL, KIND_ORDER, ProjectCount, ProjectLinks, SizeText, SumText, useEnv } from "./shared";

function InstallDetail({ it }: { it: EnvInstall }) {
  return (
    <Descriptions
      className="env-detail"
      size="small"
      column={1}
      bordered
      items={[
        { key: "what", label: "是什么", children: it.description },
        { key: "advice", label: "建议", children: it.adviceText },
        {
          key: "path",
          label: "装在哪",
          children: (
            <>
              <Typography.Link className="mono" onClick={() => api.envReveal(it.id)} title="在资源管理器里打开">
                {it.path}
              </Typography.Link>
              <span className="muted-small">（{it.source}）</span>
            </>
          ),
        },
        {
          key: "projects",
          label: "用到它的项目",
          children: it.usedBy.length ? (
            <>
              <ProjectLinks ids={it.usedBy.map((u) => u.projectId)} max={10} />
              <span className="muted-small">（{[...new Set(it.usedBy.map((u) => u.via))].join("；")}）</span>
            </>
          ) : (
            <span className="muted-small">没有已登记的项目用到</span>
          ),
        },
      ]}
    />
  );
}

export function EnvInstalls({ kind, onKind }: { kind: EnvKind | "all"; onKind: (k: EnvKind | "all") => void }) {
  const { scan, openFix, askUninstall } = useEnv();
  const groups = useMemo(
    () => KIND_ORDER.map((k) => ({ kind: k, items: scan.installs.filter((i) => i.kind === k) })).filter((g) => g.items.length),
    [scan.installs],
  );
  const rows = kind === "all" ? groups.flatMap((g) => g.items) : (groups.find((g) => g.kind === kind)?.items ?? []);

  if (!groups.length) return <Empty description="没有找到已安装的运行环境" />;

  return (
    <>
      <Segmented
        className="env-kind-filter"
        value={kind}
        onChange={(v) => onKind(v as EnvKind | "all")}
        options={[
          { value: "all", label: `全部 ${scan.installs.length}` },
          ...groups.map((g) => ({ value: g.kind, label: `${KIND_LABEL[g.kind]} ${g.items.length}` })),
        ]}
      />
      <Card
        size="small"
        title={kind === "all" ? "全部" : KIND_LABEL[kind]}
        extra={
          <span className="muted-small">
            {rows.length} 项，共 <SumText items={rows} />
          </span>
        }
      >
        <Table<EnvInstall>
          rowKey="id"
          size="small"
          pagination={false}
          dataSource={rows}
          rowClassName="env-row-link"
          expandable={{ expandedRowRender: (it) => <InstallDetail it={it} />, expandRowByClick: true }}
          columns={[
            {
              title: "名称",
              key: "name",
              ellipsis: true,
              render: (_, it) => (
                <>
                  <span className="env-name">{it.name}</span>
                  {it.count !== null && <span className="muted-small env-count">{it.count} 项</span>}
                </>
              ),
            },
            ...(kind === "all"
              ? [
                  {
                    title: "类别",
                    key: "kind",
                    width: 130,
                    responsive: ["xl" as const],
                    render: (_: unknown, it: EnvInstall) => <span className="muted-small">{KIND_LABEL[it.kind]}</span>,
                  },
                ]
              : []),
            {
              title: "终端命令",
              key: "cmds",
              width: 190,
              responsive: ["xl"],
              ellipsis: { showTitle: false },
              render: (_, it) =>
                it.defaultFor.length ? (
                  <Tooltip title={`在终端里敲 ${it.defaultFor.join("、")} 时运行的是它`}>
                    <span className="mono env-cmds">{it.defaultFor.join("  ")}</span>
                  </Tooltip>
                ) : (
                  <span className="muted-small">—</span>
                ),
            },
            { title: "项目", key: "projects", width: 70, align: "right", render: (_, it) => <ProjectCount ids={it.usedBy.map((u) => u.projectId)} /> },
            {
              title: "大小",
              key: "size",
              width: 96,
              align: "right",
              // 组件不会真的是 0 字节：0 表示读不到（应用商店目录受系统保护，或目录已经不在了）
              render: (_, it) =>
                it.bytes === 0 ? (
                  <Tooltip title="算不了大小，例如装在系统保护的应用商店目录里">
                    <span className="muted-small">—</span>
                  </Tooltip>
                ) : (
                  <SizeText bytes={it.bytes} />
                ),
            },
            { title: "建议", key: "advice", width: 96, render: (_, it) => <AdviceChip advice={it.advice} text={it.adviceText} /> },
            {
              title: "操作",
              key: "ops",
              width: 150,
              render: (_, it) => (
                <span className="env-ops" onClick={(e) => e.stopPropagation()}>
                  <span className="env-op-default">
                    {it.setDefaultFix && (
                      <Button type="link" size="small" onClick={() => openFix(it.setDefaultFix!)}>
                        设为默认
                      </Button>
                    )}
                  </span>
                  {it.uninstall && (
                    <Button type="link" size="small" danger={it.advice === "safe"} onClick={() => askUninstall(it)}>
                      卸载
                    </Button>
                  )}
                </span>
              ),
            },
          ]}
        />
      </Card>
    </>
  );
}
