// 运行环境 → 概览：三个数字、需要处理的问题、按类别的汇总。
import { Button, Card, Dropdown, Space, Table, Tooltip } from "antd";
import { DownOutlined, RightOutlined } from "@ant-design/icons";
import type { EnvInstall, EnvIssue, EnvKind } from "../../api";
import { Dot, type Tone } from "../Chips";
import { KIND_HINT, KIND_LABEL, KIND_MAIN_COMMAND, KIND_ORDER, SumText, reclaimable, useEnv } from "./shared";

const LEVEL_TONE: Record<EnvIssue["level"], Tone> = { error: "err", warn: "warn", info: "accent" };

/** 处理按钮：推荐的做法放主按钮，其余收进下拉；说明在悬停提示里 */
function IssueActions({ issue }: { issue: EnvIssue }) {
  const { scan, openFix, askUninstall } = useEnv();
  const target = issue.installId ? scan.installs.find((i) => i.id === issue.installId) : undefined;
  const [main, ...rest] = [...issue.fixes].sort((a, b) => Number(b.recommended) - Number(a.recommended));
  return (
    <Space size={6}>
      {main && (
        <Tooltip title={main.hint}>
          <Button size="small" type="primary" onClick={() => openFix(main.id)}>
            {main.label}
          </Button>
        </Tooltip>
      )}
      {rest.length > 0 && (
        <Dropdown
          trigger={["click"]}
          menu={{
            items: rest.map((f) => ({
              key: f.id,
              label: (
                <div className="env-menu-item">
                  <div>{f.label}</div>
                  <div className="muted-small">{f.hint}</div>
                </div>
              ),
            })),
            onClick: ({ key }) => openFix(key),
          }}
        >
          <Button size="small">
            其他做法 <DownOutlined />
          </Button>
        </Dropdown>
      )}
      {target?.uninstall && (
        <Tooltip title={`${target.uninstall.label}：${target.name}`}>
          <Button size="small" type={main ? "default" : "primary"} onClick={() => askUninstall(target)}>
            卸载它…
          </Button>
        </Tooltip>
      )}
    </Space>
  );
}

interface KindRow {
  kind: EnvKind;
  items: EnvInstall[];
}

export function EnvOverview() {
  const { scan, goTab } = useEnv();
  const issues = scan.issues;
  const kinds: KindRow[] = KIND_ORDER.map((kind) => ({ kind, items: scan.installs.filter((i) => i.kind === kind) }));

  return (
    <>
      <div className="env-summary">
        <div className="env-summary-cell">
          <div className="env-summary-label">
            <Dot tone={issues.length ? "warn" : "ok"} /> 需要处理的问题
          </div>
          <div className="env-summary-value">{issues.length ? `${issues.length} 个` : "没有"}</div>
        </div>
        <button type="button" className="env-summary-cell" onClick={() => goTab("installs")}>
          <div className="env-summary-label">
            已安装 <RightOutlined />
          </div>
          <div className="env-summary-value">
            {scan.installs.length} 项 · <SumText items={scan.installs} />
          </div>
        </button>
        <button type="button" className="env-summary-cell" onClick={() => goTab("cleanup")}>
          <div className="env-summary-label">
            可以腾出 <RightOutlined />
          </div>
          <div className="env-summary-value">
            <SumText sum={reclaimable(scan)} />
          </div>
        </button>
      </div>

      <Card size="small" title="需要处理的问题">
        <Table<EnvIssue>
          rowKey="id"
          size="small"
          pagination={false}
          dataSource={issues}
          locale={{
            emptyText: (
              <div className="env-empty-ok">
                <Dot tone="ok" /> 没发现问题：同一种语言的命令都指向同一个版本，装了的工具在终端里都能找到，PATH 里没有失效的目录。
              </div>
            ),
          }}
          columns={[
            { key: "level", width: 32, render: (_, i) => <Dot tone={LEVEL_TONE[i.level]} /> },
            {
              title: "问题",
              key: "issue",
              render: (_, i) => (
                <>
                  <div className="env-name">{i.title}</div>
                  <div className="env-sub" title={i.detail}>
                    {i.detail}
                  </div>
                </>
              ),
            },
            { title: "处理", key: "fix", width: 330, align: "right", render: (_, i) => <IssueActions issue={i} /> },
          ]}
        />
      </Card>

      <Card size="small" title="按类别">
        <Table<KindRow>
          rowKey="kind"
          size="small"
          pagination={false}
          dataSource={kinds}
          rowClassName={(r) => (r.items.length ? "env-row-link" : "env-row-empty")}
          onRow={(r) => ({ onClick: () => r.items.length && goTab("installs", r.kind) })}
          columns={[
            {
              title: "类别",
              key: "kind",
              width: 170,
              render: (_, r) => (
                <Tooltip title={KIND_HINT[r.kind]} placement="right">
                  <span className="env-name">{KIND_LABEL[r.kind]}</span>
                </Tooltip>
              ),
            },
            {
              title: "数量",
              key: "n",
              width: 80,
              align: "right",
              render: (_, r) => (r.items.length ? <span className="num">{r.items.length} 项</span> : <span className="muted-small">没装</span>),
            },
            { title: "占用", key: "size", width: 120, align: "right", render: (_, r) => (r.items.length ? <SumText items={r.items} /> : <span className="muted-small">—</span>) },
            {
              title: "终端里用的",
              key: "main",
              ellipsis: true,
              render: (_, r) => {
                const cmd = KIND_MAIN_COMMAND[r.kind];
                const main = r.items.find((i) => cmd !== null && i.defaultFor.includes(cmd)) ?? r.items.find((i) => i.defaultFor.length > 0);
                if (main) return main.name;
                if (!r.items.length) return <span className="muted-small">—</span>;
                return <span className="muted-small">{r.kind === "system" ? "给别的软件用，没有命令" : "终端里找不到"}</span>;
              },
            },
            {
              title: "可以删",
              key: "safe",
              width: 90,
              align: "right",
              render: (_, r) => {
                const n = r.items.filter((i) => i.advice === "safe").length;
                return n ? <span className="env-safe">{n} 项</span> : <span className="muted-small">—</span>;
              },
            },
            { key: "go", width: 36, align: "right", render: (_, r) => r.items.length > 0 && <RightOutlined className="env-row-arrow" /> },
          ]}
        />
      </Card>
    </>
  );
}
