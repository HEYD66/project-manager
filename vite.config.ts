/// <reference types="vitest/config" />
import { appendFileSync, mkdirSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { defineConfig, type Plugin } from "vite";
import react from "@vitejs/plugin-react";

const host = process.env.TAURI_DEV_HOST;

/** 只在开发时：前端把运行时错误 POST 到 /__dev-error-log，追加写进 scripts/tmp/frontend-errors.log（已被 .gitignore 排除） */
function devErrorLog(): Plugin {
  return {
    name: "dev-error-log",
    apply: "serve",
    configureServer(server) {
      server.middlewares.use("/__dev-error-log", (req, res) => {
        let body = "";
        req.setEncoding("utf8");
        req.on("data", (c: string) => (body += c.slice(0, 20000)));
        req.on("end", () => {
          try {
            const dir = new URL("./scripts/tmp/", import.meta.url);
            mkdirSync(dir, { recursive: true });
            appendFileSync(new URL("frontend-errors.log", dir), `${new Date().toISOString()}\n${body}\n\n`);
          } catch {
            // 写日志失败不影响程序
          }
          res.statusCode = 204;
          res.end();
        });
      });
    },
  };
}

/** 演示模式（npm run demo）：把前端用到的 Tauri 模块换成 src/demo/ 下的模拟实现，不连后端，在普通浏览器里就能看界面 */
const demo = (file: string) => fileURLToPath(new URL(`./src/demo/${file}`, import.meta.url));
const DEMO_ALIAS = [
  { find: /^@tauri-apps\/api\/core$/, replacement: demo("tauri-core.ts") },
  { find: /^@tauri-apps\/api\/event$/, replacement: demo("tauri-event.ts") },
  { find: /^@tauri-apps\/api\/window$/, replacement: demo("tauri-window.ts") },
  { find: /^@tauri-apps\/plugin-dialog$/, replacement: demo("plugin-dialog.ts") },
];

// https://v2.tauri.app/start/frontend/vite/
export default defineConfig(({ mode }) => {
  const isDemo = mode === "demo";
  return {
    plugins: [react(), devErrorLog()],
    clearScreen: false,
    resolve: isDemo ? { alias: DEMO_ALIAS } : undefined,
    server: {
      // 演示用 1430，避开 tauri dev 的 1420
      port: isDemo ? 1430 : 1420,
      strictPort: true,
      host: host || false,
      hmr: host ? { protocol: "ws", host, port: 1421 } : undefined,
      // projects/ 里放的是用户自己的项目，不属于本程序的源码
      watch: { ignored: ["**/src-tauri/**", "**/projects/**", "**/scripts/tmp/**"] },
    },
    test: {
      environment: "jsdom",
      include: ["src/**/*.test.{ts,tsx}"],
    },
  };
});
