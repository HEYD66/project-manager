import { Tooltip, Typography } from "antd";
import { BranchesOutlined } from "@ant-design/icons";
import type { GitInfo } from "../api";
import { fullTime, gitSummary } from "../lib/format";

export function GitBadge({ info }: { info: GitInfo | undefined }) {
  const s = gitSummary(info);
  if (!info) return <Typography.Text type="secondary">…</Typography.Text>;
  if (!s) return <Typography.Text type="secondary">—</Typography.Text>;
  const tip = (
    <div>
      <div>分支：{s.branch}</div>
      {info.upstream && <div>上游：{info.upstream}</div>}
      <div>
        未提交改动：{info.changes}（其中未跟踪 {info.untracked}）
      </div>
      <div>
        领先 {info.ahead} / 落后 {info.behind}
      </div>
      {info.lastCommit && (
        <div>
          最近提交：{info.lastCommit.subject}（{fullTime(info.lastCommit.date)}）
        </div>
      )}
    </div>
  );
  return (
    <Tooltip title={tip}>
      <span className="git-badge">
        <BranchesOutlined /> <span className="git-branch">{s.branch}</span>{" "}
        <Typography.Text type={s.clean ? "success" : "warning"}>{s.marks}</Typography.Text>
      </span>
    </Tooltip>
  );
}
