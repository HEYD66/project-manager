// 修复动作的预览和确认：改完后各命令的变化、PATH 改前改后、环境变量。确认后才真正修改。
import { Alert, App, Modal, Skeleton, Table } from "antd";
import { useEffect, useState } from "react";
import { api, errText, type EnvFixPreview } from "../../api";
import { Chip } from "../Chips";

type DiffRow = { path: string; mark: "same" | "added" | "moved" | "removed" };

/** PATH 改前改后的对比：最长公共子序列里的是没动的，其余是新增、挪动或删掉的 */
function pathDiff(before: string[], after: string[]): DiffRow[] {
  const n = before.length;
  const m = after.length;
  const dp = Array.from({ length: n + 1 }, () => new Array<number>(m + 1).fill(0));
  for (let i = n - 1; i >= 0; i--)
    for (let j = m - 1; j >= 0; j--) dp[i][j] = before[i] === after[j] ? dp[i + 1][j + 1] + 1 : Math.max(dp[i + 1][j], dp[i][j + 1]);
  const kept = new Set<number>();
  for (let i = 0, j = 0; i < n && j < m; ) {
    if (before[i] === after[j]) {
      kept.add(j);
      i++;
      j++;
    } else if (dp[i + 1][j] >= dp[i][j + 1]) i++;
    else j++;
  }
  const rows: DiffRow[] = after.map((path, j) => ({ path, mark: kept.has(j) ? "same" : before.includes(path) ? "moved" : "added" }));
  for (const path of before) if (!after.includes(path)) rows.push({ path, mark: "removed" });
  return rows;
}

const MARK: Record<Exclude<DiffRow["mark"], "same">, { label: string; face: "blue" | "teal" | "orange" }> = {
  added: { label: "新增", face: "teal" },
  moved: { label: "挪到这里", face: "blue" },
  removed: { label: "删掉", face: "orange" },
};

export function FixModal({ fixId, onClose, onDone }: { fixId: string | null; onClose: () => void; onDone: () => void }) {
  const { message } = App.useApp();
  const [pv, setPv] = useState<EnvFixPreview | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    setPv(null);
    setError(null);
    if (fixId) api.envFixPreview(fixId).then(setPv, (e) => setError(errText(e)));
  }, [fixId]);

  const apply = async () => {
    if (!fixId) return;
    setBusy(true);
    try {
      await api.envFixApply(fixId);
      message.success("已修改，新开的终端窗口才会生效");
      onClose();
      onDone();
    } catch (e) {
      message.error(errText(e));
    } finally {
      setBusy(false);
    }
  };

  const same = pv && pv.pathBefore.length === pv.pathAfter.length && pv.pathBefore.every((p, i) => p === pv.pathAfter[i]);
  const diff = pv && !same ? pathDiff(pv.pathBefore, pv.pathAfter) : [];

  return (
    <Modal
      open={!!fixId}
      title={pv ? `${pv.title}：确认修改` : "确认修改"}
      okText="修改"
      cancelText="取消"
      okButtonProps={{ disabled: !pv }}
      confirmLoading={busy}
      onOk={apply}
      onCancel={() => !busy && onClose()}
      width={760}
    >
      {error && <Alert type="error" showIcon title={error} />}
      {!pv && !error && <Skeleton active paragraph={{ rows: 6 }} />}
      {pv && (
        <div className="env-fix-preview">
          <div className="env-path-group">改完以后</div>
          {pv.effects.length ? (
            <Table
              size="small"
              pagination={false}
              rowKey="command"
              dataSource={pv.effects}
              columns={[
                { title: "命令", dataIndex: "command", width: 170, render: (c: string) => <span className="mono">{c}</span> },
                { title: "现在", dataIndex: "before" },
                { title: "改完", dataIndex: "after", render: (a: string, r) => (a === r.before || a.endsWith("（不变）") ? <span className="muted-small">{a}</span> : <b>{a}</b>) },
              ]}
            />
          ) : (
            <span className="muted-small">不影响任何命令。</span>
          )}

          <div className="env-path-group">你账户的 PATH</div>
          {same ? (
            <span className="muted-small">不变。</span>
          ) : (
            <div className="env-path-list">
              {diff.map((r, i) => (
                <div key={`${r.mark}-${r.path}`} className={`env-path-row env-diff-${r.mark}`}>
                  <span className="num">{r.mark === "removed" ? "" : i + 1}</span>
                  <span className="mono">{r.path}</span>
                  <span className="env-path-tags">{r.mark !== "same" && <Chip face={MARK[r.mark].face}>{MARK[r.mark].label}</Chip>}</span>
                </div>
              ))}
            </div>
          )}

          {pv.vars.length > 0 && (
            <>
              <div className="env-path-group">你账户的环境变量</div>
              <div className="env-path-list">
                {pv.vars.map((v) => (
                  <div key={v.name} className="env-path-row env-diff-added">
                    <span />
                    <span className="mono">
                      {v.name} = {v.after ?? "（删除）"}
                    </span>
                    <span className="muted-small">现在：{v.before ?? "没有设置"}</span>
                  </div>
                ))}
              </div>
            </>
          )}

          <ul className="env-notes">
            {pv.notes.map((n) => (
              <li key={n}>{n}</li>
            ))}
          </ul>
        </div>
      )}
    </Modal>
  );
}
