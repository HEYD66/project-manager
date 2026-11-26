// Dev helper: send real mouse/keyboard input to the main WebView via CDP.
// Usage: node scripts/cdp-input.mjs "<css selector to click>" "<text to type>" [ctrl+s]
const [, , selector, text = "", combo = ""] = process.argv;
const targets = (await (await fetch("http://127.0.0.1:9222/json")).json()).filter((t) => t.type === "page");

function connect(t) {
  const ws = new WebSocket(t.webSocketDebuggerUrl);
  let id = 0;
  const pending = new Map();
  ws.onmessage = (m) => {
    const d = JSON.parse(m.data);
    pending.get(d.id)?.(d);
    pending.delete(d.id);
  };
  const ready = new Promise((r) => (ws.onopen = r));
  const send = (method, params = {}) =>
    new Promise((res) => {
      const i = ++id;
      pending.set(i, res);
      ws.send(JSON.stringify({ id: i, method, params }));
    });
  return { ws, ready, send };
}
const evalv = async (c, expression) => (await c.send("Runtime.evaluate", { expression, returnByValue: true })).result?.result?.value;

let c = null;
for (const t of targets) {
  const x = connect(t);
  await x.ready;
  if ((await evalv(x, "window.__TAURI_INTERNALS__?.metadata?.currentWindow?.label")) === "main") {
    c = x;
    break;
  }
  x.ws.close();
}
if (!c) throw new Error("main window not found");

if (selector) {
  const rect = await evalv(c, `(() => { const el = document.querySelector(${JSON.stringify(selector)}); if (!el) return null; const r = el.getBoundingClientRect(); return { x: r.left + 40, y: r.top + 10 }; })()`);
  console.log("click:", rect);
  if (rect) {
    for (const type of ["mousePressed", "mouseReleased"]) await c.send("Input.dispatchMouseEvent", { type, x: rect.x, y: rect.y, button: "left", clickCount: 1 });
  }
}
if (text) await c.send("Input.insertText", { text });
if (combo === "ctrl+s") {
  const base = { modifiers: 2, key: "s", code: "KeyS", windowsVirtualKeyCode: 83, nativeVirtualKeyCode: 83 };
  await c.send("Input.dispatchKeyEvent", { type: "keyDown", ...base });
  await c.send("Input.dispatchKeyEvent", { type: "keyUp", ...base });
}
await new Promise((r) => setTimeout(r, 300));
c.ws.close();
