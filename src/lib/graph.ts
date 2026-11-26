// 提交图的车道布局。输入按拓扑顺序排列（子提交在父提交之前）。
// 每一行输出：节点所在的列，以及这一行上半段（从行顶到中心）和下半段（从中心到行底）的连线。

export interface GraphCommit {
  hash: string;
  parents: string[];
}

/** 一条线段：上半段从行顶的 from 列连到中心的 to 列；下半段从中心的 from 列连到行底的 to 列 */
export interface Seg {
  from: number;
  to: number;
  /** 颜色按车道编号取 */
  lane: number;
}

export interface GraphRow {
  col: number;
  up: Seg[];
  down: Seg[];
  /** 这一行用到的最大列数（用于计算图的宽度） */
  width: number;
}

export function layoutGraph(commits: GraphCommit[]): GraphRow[] {
  let lanes: (string | null)[] = [];
  const rows: GraphRow[] = [];
  for (const c of commits) {
    const before = lanes;
    let col = before.indexOf(c.hash);
    if (col < 0) {
      // 新的分支头：占用第一个空车道
      col = before.indexOf(null);
      if (col < 0) col = before.length;
    }
    const up: Seg[] = [];
    before.forEach((h, k) => {
      if (h === null) return;
      if (h === c.hash) up.push({ from: k, to: col, lane: k });
      else up.push({ from: k, to: k, lane: k });
    });

    const after = before.map((h) => (h === c.hash ? null : h));
    while (after.length <= col) after.push(null);
    const down: Seg[] = [];
    const assigned = new Set<number>();

    c.parents.forEach((p, i) => {
      const existing = after.indexOf(p);
      if (existing >= 0) {
        if (i === 0 && existing > col) {
          // 第一个父提交在右边的车道里等着：把那条线收回到当前列，主线保持靠左
          after[existing] = null;
          after[col] = p;
          assigned.add(col);
          down.push({ from: col, to: col, lane: col });
          down.push({ from: existing, to: col, lane: existing });
        } else {
          // 父提交已经有车道在等它：直接连过去
          down.push({ from: col, to: existing, lane: existing });
        }
        return;
      }
      let target: number;
      if (i === 0) {
        target = col;
      } else {
        target = after.findIndex((h, k) => h === null && k !== col);
        if (target < 0) target = after.length;
      }
      while (after.length <= target) after.push(null);
      after[target] = p;
      assigned.add(target);
      down.push({ from: col, to: target, lane: target });
    });

    after.forEach((h, k) => {
      if (h !== null && !assigned.has(k) && before[k] === h) down.push({ from: k, to: k, lane: k });
    });

    while (after.length && after[after.length - 1] === null) after.pop();
    const width = Math.max(before.length, after.length, col + 1);
    rows.push({ col, up, down, width });
    lanes = after;
  }
  return rows;
}
