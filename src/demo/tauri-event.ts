// 演示模式下替代 @tauri-apps/api/event：页面内的简单事件总线。
type Handler<T> = (e: { event: string; id: number; payload: T }) => void;

const handlers = new Map<string, Set<Handler<unknown>>>();
let seq = 0;

export async function listen<T>(event: string, handler: Handler<T>): Promise<() => void> {
  const set = handlers.get(event) ?? new Set();
  set.add(handler as Handler<unknown>);
  handlers.set(event, set);
  return () => set.delete(handler as Handler<unknown>);
}

export async function emit(event: string, payload?: unknown): Promise<void> {
  const id = ++seq;
  for (const h of handlers.get(event) ?? []) h({ event, id, payload });
}
