// 手动排序：项目、分类、标签、技术栈的顺序都是一串键（项目 id 或名称），存在设置里。
// 不在这串里的（新加的、还没拖过的）按各自原来的规则排在一起。

/**
 * 按 order 里的先后排 list。不在 order 里的按 fallback 排，unlistedFirst 时放最前，否则放最后。
 */
export function sortByOrder<T, K>(
  list: T[],
  key: (t: T) => K,
  order: K[],
  fallback: (a: T, b: T) => number,
  unlistedFirst = false,
): T[] {
  const pos = new Map<K, number>();
  order.forEach((k, i) => pos.set(k, i));
  const listed: T[] = [];
  const unlisted: T[] = [];
  for (const t of list) (pos.has(key(t)) ? listed : unlisted).push(t);
  listed.sort((a, b) => pos.get(key(a))! - pos.get(key(b))!);
  unlisted.sort(fallback);
  return unlistedFirst ? [...unlisted, ...listed] : [...listed, ...unlisted];
}

/**
 * 在筛选后的一部分里把 from 拖到 to 的位置，返回整体的新顺序。
 * 看得见的这些项目在整体里占的位置不变，只是按拖过之后的顺序重新填进去；看不见的项目原地不动。
 */
export function moveInSubset<K>(all: K[], visible: K[], from: K, to: K): K[] {
  const i = visible.indexOf(from);
  const j = visible.indexOf(to);
  if (i < 0 || j < 0 || i === j) return all;
  const moved = [...visible];
  moved.splice(j, 0, ...moved.splice(i, 1));
  const shown = new Set(visible);
  let n = 0;
  return all.map((k) => (shown.has(k) ? moved[n++] : k));
}

/**
 * 同一层的几项换了顺序（siblings 是拖完后的顺序）。只比较同层的先后，
 * 所以把它们从原顺序里拿掉、按新顺序接在最后就行；existing 之外的旧键顺便清掉。
 */
export function reorderGroup<K>(order: K[], siblings: K[], existing: Iterable<K>): K[] {
  const keep = new Set(existing);
  const group = new Set(siblings);
  return [...order.filter((k) => keep.has(k) && !group.has(k)), ...siblings];
}
