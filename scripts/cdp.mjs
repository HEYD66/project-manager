// Dev helper: evaluate JS inside the running WebView2 (needs --remote-debugging-port=9222).
// Usage: node scripts/cdp.mjs <main|quick> "<js expression, may await>"
import { readFileSync } from "node:fs";
let [, , which = "main", expr = "document.title"] = process.argv;
// 以 @ 开头表示从文件读取脚本，避免 shell 转义问题
if (expr.startsWith("@")) expr = readFileSync(expr.slice(1), "utf8");
const targets = await (await fetch("http://127.0.0.1:9222/json")).json();
const pages = targets.filter((t) => t.type === "page");
// 两个窗口 URL 相同，用 window label 区分
let chosen = null;
for (const t of pages) {
  const r = await evalIn(t, "window.__TAURI_INTERNALS__?.metadata?.currentWindow?.label");
  if (r === which) chosen = t;
}
if (!chosen) {
  console.error("target not found", pages.map((p) => p.url));
  process.exit(1);
}
const out = await evalIn(chosen, `(async () => { ${expr.includes("return") ? expr : "return " + expr} })()`);
console.log(typeof out === "string" ? out : JSON.stringify(out, null, 2));

async function evalIn(t, expression) {
  const ws = new WebSocket(t.webSocketDebuggerUrl);
  await new Promise((res, rej) => {
    ws.onopen = res;
    ws.onerror = rej;
  });
  const msg = await new Promise((res) => {
    ws.onmessage = (m) => res(JSON.parse(m.data));
    ws.send(JSON.stringify({ id: 1, method: "Runtime.evaluate", params: { expression, awaitPromise: true, returnByValue: true } }));
  });
  ws.close();
  if (msg.result?.exceptionDetails) return "EXCEPTION: " + JSON.stringify(msg.result.exceptionDetails.exception?.description ?? msg.result.exceptionDetails);
  return msg.result?.result?.value;
}
