// 只读的 Git 历史：左侧带分支线的提交列表，右侧是选中提交（或工作区改动）的详情。
import { Alert, App, Button, Descriptions, Empty, Spin, Tooltip, Typography, theme } from "antd";
import { ReloadOutlined, TagOutlined } from "@ant-design/icons";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { api, errText, type CommitDetail, type FileChange, type GitRef, type LogCommit, type Project } from "../api";
import { fullTime, relativeTime } from "../lib/format";
import { layoutGraph, type GraphRow } from "../lib/graph";
import { useThemeInfo } from "../theme";
import { LANE_COLORS } from "../tokens";
import { Chip, FILE_TONE } from "./Chips";

const PAGE = 300;
const ROW_H = 30;
const LANE_W = 14;
const PAD = 10;
const WORKTREE = "__worktree__";

const STATUS_TEXT: Record<FileChange["status"], string> = {
  A: "新增",
  M: "修改",
  D: "删除",
  R: "重命名",
  C: "复制",
  T: "类型",
  "?": "未跟踪",
  U: "冲突",
};

function GraphCell({ row, width, isHead, isMerge, lanes }: { row: GraphRow; width: number; isHead: boolean; isMerge: boolean; lanes: string[] }) {
  const { token } = theme.useToken();
  const color = (lane: number) => lanes[lane % lanes.length];
  const x = (k: number) => PAD + k * LANE_W;
  const mid = ROW_H / 2;
  const curve = (x1: number, y1: number, x2: number, y2: number) =>
    x1 === x2 ? `M${x1} ${y1}L${x2} ${y2}` : `M${x1} ${y1}C${x1} ${(y1 + y2) / 2},${x2} ${(y1 + y2) / 2},${x2} ${y2}`;
  return (
    <svg width={width} height={ROW_H} style={{ flex: "none", display: "block" }}>
      {row.up.map((s, i) => (
        <path key={"u" + i} d={curve(x(s.from), 0, x(s.to), mid)} stroke={color(s.lane)} strokeWidth={2} fill="none" />
      ))}
      {row.down.map((s, i) => (
        <path key={"d" + i} d={curve(x(s.from), mid, x(s.to), ROW_H)} stroke={color(s.lane)} strokeWidth={2} fill="none" />
      ))}
      {isHead && <circle cx={x(row.col)} cy={mid} r={7} fill="none" stroke={color(row.col)} strokeWidth={2} />}
      <circle
        cx={x(row.col)}
        cy={mid}
        r={isMerge ? 3.5 : 4.5}
        fill={isMerge ? token.colorBgContainer : color(row.col)}
        stroke={color(row.col)}
        strokeWidth={2}
      />
    </svg>
  );
}

function RefTag({ r }: { r: GitRef }) {
  return (
    <Chip
      accent={r.kind === "head"}
      face={r.kind === "branch" ? "teal" : r.kind === "tag" ? "yellow" : undefined}
      dot={r.kind === "branch" ? "ok" : undefined}
      icon={r.kind === "tag" ? <TagOutlined /> : undefined}
      className="ref-tag"
    >
      {r.kind === "head" && r.name !== "HEAD" ? `HEAD → ${r.name}` : r.name}
    </Chip>
  );
}

function FileList({ files }: { files: FileChange[] }) {
  if (!files.length) return <Typography.Text type="secondary">没有文件改动</Typography.Text>;
  return (
    <div className="git-files">
      {files.map((f) => {
        const label = STATUS_TEXT[f.status] ?? f.status;
        return (
          <div key={f.path + (f.oldPath ?? "")} className="git-file">
            <Chip dot={FILE_TONE[f.status] ?? "neutral"} className="git-file-status">
              {label}
            </Chip>
            <Typography.Text className="git-file-path" ellipsis={{ tooltip: f.oldPath ? `${f.oldPath} → ${f.path}` : f.path }}>
              {f.oldPath ? `${f.oldPath} → ${f.path}` : f.path}
            </Typography.Text>
            <span className="git-file-num">
              {f.additions === null && f.deletions === null && f.status !== "?" && f.status !== "U" ? (
                <Typography.Text type="secondary">二进制</Typography.Text>
              ) : (
                <>
                  {f.additions ? <Typography.Text type="success">+{f.additions} </Typography.Text> : null}
                  {f.deletions ? <Typography.Text type="danger">-{f.deletions}</Typography.Text> : null}
                </>
              )}
            </span>
          </div>
        );
      })}
    </div>
  );
}

export function GitHistory({ project }: { project: Project }) {
  const { message } = App.useApp();
  const { token } = theme.useToken();
  const { accent } = useThemeInfo();
  // 第一条分支线用主题色，其余用低饱和的固定色
  const lanes = useMemo(() => [accent, ...LANE_COLORS], [accent]);
  const [commits, setCommits] = useState<LogCommit[]>([]);
  const [head, setHead] = useState<string | null>(null);
  const [hasMore, setHasMore] = useState(false);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [work, setWork] = useState<FileChange[]>([]);
  const [selected, setSelected] = useState<string | null>(null);
  const [detail, setDetail] = useState<CommitDetail | null>(null);
  const [detailLoading, setDetailLoading] = useState(false);
  const listRef = useRef<HTMLDivElement>(null);

  const load = useCallback(async () => {
    setLoading(true);
    setError(null);
    try {
      const [log, wc] = await Promise.all([api.gitLog(project.id, 0, PAGE), api.gitWorkingChanges(project.id)]);
      setCommits(log.commits);
      setHead(log.head);
      setHasMore(log.hasMore);
      setWork(wc);
      setSelected((s) => s ?? (wc.length ? WORKTREE : log.commits[0]?.hash ?? null));
    } catch (e) {
      setError(errText(e));
    } finally {
      setLoading(false);
    }
  }, [project.id]);

  useEffect(() => {
    setSelected(null);
    setCommits([]);
    load();
  }, [load]);

  const loadMore = async () => {
    setLoading(true);
    try {
      const log = await api.gitLog(project.id, commits.length, PAGE);
      setCommits((c) => [...c, ...log.commits]);
      setHasMore(log.hasMore);
    } catch (e) {
      message.error(errText(e));
    } finally {
      setLoading(false);
    }
  };

  // 选中提交时读取详情
  useEffect(() => {
    if (!selected || selected === WORKTREE) {
      setDetail(null);
      return;
    }
    let alive = true;
    setDetailLoading(true);
    api
      .gitCommitDetail(project.id, selected)
      .then((d) => alive && setDetail(d))
      .catch((e) => alive && message.error(errText(e)))
      .finally(() => alive && setDetailLoading(false));
    return () => {
      alive = false;
    };
  }, [selected, project.id, message]);

  const rows = useMemo(() => layoutGraph(commits), [commits]);
  const graphW = useMemo(() => PAD * 2 + (Math.max(1, ...rows.map((r) => r.width)) - 1) * LANE_W, [rows]);
  const byHash = useMemo(() => new Map(commits.map((c) => [c.hash, c])), [commits]);

  // ↑↓ 切换选中的提交
  const order = useMemo(() => [...(work.length ? [WORKTREE] : []), ...commits.map((c) => c.hash)], [work, commits]);
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const t = e.target as HTMLElement;
      if (t.tagName === "INPUT" || t.tagName === "TEXTAREA") return;
      if (e.key !== "ArrowDown" && e.key !== "ArrowUp") return;
      e.preventDefault();
      const i = selected ? order.indexOf(selected) : -1;
      const n = e.key === "ArrowDown" ? Math.min(i + 1, order.length - 1) : Math.max(i - 1, 0);
      if (order[n]) setSelected(order[n]);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [order, selected]);
  useEffect(() => {
    if (selected) listRef.current?.querySelector(`[data-hash="${selected}"]`)?.scrollIntoView({ block: "nearest" });
  }, [selected]);

  if (error) {
    return (
      <Alert
        type={error.includes("not a git repository") ? "info" : "error"}
        showIcon
        style={{ margin: 12 }}
        title={error.includes("not a git repository") ? "这个项目不是 Git 仓库" : error}
      />
    );
  }
  if (!loading && !commits.length && !work.length) {
    return <Empty style={{ marginTop: 60 }} description="还没有提交记录" />;
  }

  const sel = selected && selected !== WORKTREE ? byHash.get(selected) : undefined;

  return (
    <div className="git-history">
      <div className="git-list" ref={listRef}>
        <div className="git-list-head">
          <Typography.Text type="secondary">
            {commits.length}
            {hasMore ? "+" : ""} 个提交（所有分支）
          </Typography.Text>
          <Button size="small" icon={<ReloadOutlined />} onClick={load} loading={loading}>
            刷新
          </Button>
        </div>
        {work.length > 0 && (
          <div
            data-hash={WORKTREE}
            className={`git-row ${selected === WORKTREE ? "git-row-active" : ""}`}
            onClick={() => setSelected(WORKTREE)}
          >
            <svg width={graphW} height={ROW_H} style={{ flex: "none" }}>
              <circle cx={PAD} cy={ROW_H / 2} r={4.5} fill="none" stroke={token.colorTextTertiary} strokeWidth={2} strokeDasharray="2 2" />
              {commits.length > 0 && (
                <path d={`M${PAD} ${ROW_H / 2 + 5}L${PAD} ${ROW_H}`} stroke={token.colorTextTertiary} strokeWidth={2} strokeDasharray="3 3" />
              )}
            </svg>
            <Typography.Text type="warning" className="git-subject">
              工作区未提交的改动（{work.length} 个文件）
            </Typography.Text>
          </div>
        )}
        {commits.map((c, i) => (
          <div
            key={c.hash}
            data-hash={c.hash}
            className={`git-row ${selected === c.hash ? "git-row-active" : ""}`}
            onClick={() => setSelected(c.hash)}
          >
            <GraphCell row={rows[i]} width={graphW} isHead={c.hash === head} isMerge={c.parents.length > 1} lanes={lanes} />
            <span className="git-subject">
              {c.refs.map((r) => (
                <RefTag key={r.kind + r.name} r={r} />
              ))}
              <Typography.Text type={c.parents.length > 1 ? "secondary" : undefined}>{c.subject}</Typography.Text>
            </span>
            <Typography.Text type="secondary" className="git-author" ellipsis>
              {c.author}
            </Typography.Text>
            <Tooltip title={fullTime(c.date)}>
              <Typography.Text type="secondary" className="git-date">
                {relativeTime(c.date)}
              </Typography.Text>
            </Tooltip>
            <Typography.Text type="secondary" className="git-hash" code>
              {c.hash.slice(0, 7)}
            </Typography.Text>
          </div>
        ))}
        {hasMore && (
          <div style={{ padding: 12, textAlign: "center" }}>
            <Button onClick={loadMore} loading={loading}>
              加载更多
            </Button>
          </div>
        )}
        {loading && !commits.length && <Spin style={{ display: "block", margin: 40 }} />}
      </div>

      <div className="git-detail">
        {selected === WORKTREE ? (
          <>
            <Typography.Title level={5} style={{ marginTop: 0 }}>
              工作区未提交的改动
            </Typography.Title>
            <FileList files={work} />
          </>
        ) : sel ? (
          <>
            <Typography.Paragraph strong style={{ whiteSpace: "pre-wrap", marginBottom: 12 }}>
              {detail?.hash === sel.hash ? detail.message : sel.subject}
            </Typography.Paragraph>
            <Descriptions size="small" column={1} style={{ marginBottom: 12 }}>
              <Descriptions.Item label="提交">
                <Typography.Text copyable code>
                  {sel.hash}
                </Typography.Text>
              </Descriptions.Item>
              <Descriptions.Item label="作者">
                {sel.author} &lt;{sel.email}&gt;
              </Descriptions.Item>
              <Descriptions.Item label="时间">{fullTime(sel.date)}</Descriptions.Item>
              <Descriptions.Item label="父提交">
                {sel.parents.length === 0
                  ? "（根提交）"
                  : sel.parents.map((p) => (
                      <Typography.Link key={p} code onClick={() => byHash.has(p) && setSelected(p)} style={{ marginRight: 8 }}>
                        {p.slice(0, 7)}
                      </Typography.Link>
                    ))}
              </Descriptions.Item>
              {sel.refs.length > 0 && (
                <Descriptions.Item label="引用">
                  {sel.refs.map((r) => (
                    <RefTag key={r.kind + r.name} r={r} />
                  ))}
                </Descriptions.Item>
              )}
            </Descriptions>
            <Typography.Text strong>
              改动的文件{detail?.hash === sel.hash ? `（${detail.files.length}${detail.truncated ? "+" : ""}）` : ""}
              {sel.parents.length > 1 && <Typography.Text type="secondary">，与第一个父提交比较</Typography.Text>}
            </Typography.Text>
            <div style={{ marginTop: 8 }}>
              {detailLoading || detail?.hash !== sel.hash ? <Spin size="small" /> : <FileList files={detail.files} />}
            </div>
          </>
        ) : (
          <Empty description="选择一个提交查看详情" />
        )}
      </div>
    </div>
  );
}
