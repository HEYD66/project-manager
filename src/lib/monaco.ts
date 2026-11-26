// Monaco 编辑器：从本地打包加载（不走 CDN），按语言分配 worker。
import * as monaco from "monaco-editor";
// 包的 exports 把 "monaco-editor/*" 映射到 esm/vs/*.js
import EditorWorker from "monaco-editor/editor/editor.worker?worker";
import JsonWorker from "monaco-editor/language/json/json.worker?worker";
import CssWorker from "monaco-editor/language/css/css.worker?worker";
import HtmlWorker from "monaco-editor/language/html/html.worker?worker";
import TsWorker from "monaco-editor/language/typescript/ts.worker?worker";

self.MonacoEnvironment = {
  getWorker(_id: string, label: string) {
    if (label === "json") return new JsonWorker();
    if (label === "css" || label === "scss" || label === "less") return new CssWorker();
    if (label === "html" || label === "handlebars" || label === "razor") return new HtmlWorker();
    if (label === "typescript" || label === "javascript") return new TsWorker();
    return new EditorWorker();
  },
};

// 打开的是单个文件，不是完整工程：关掉跨文件的类型报错，只保留语法错误
monaco.typescript.typescriptDefaults.setDiagnosticsOptions({ noSemanticValidation: true, noSyntaxValidation: false });
monaco.typescript.javascriptDefaults.setDiagnosticsOptions({ noSemanticValidation: true, noSyntaxValidation: false });

export { monaco };

/** 项目内文件对应的模型地址：file:///p{项目id}/{相对路径}，扩展名决定语言 */
export function fileUri(projectId: number, rel: string): monaco.Uri {
  return monaco.Uri.from({ scheme: "file", path: `/p${projectId}/${rel}` });
}

/** 没有扩展名的常见文件 */
const BY_NAME: Record<string, string> = {
  dockerfile: "dockerfile",
  makefile: "plaintext",
  ".gitignore": "plaintext",
  ".env": "ini",
  ".editorconfig": "ini",
  ".npmrc": "ini",
};

export function guessLanguage(rel: string): string | undefined {
  const name = rel.split("/").pop()!.toLowerCase();
  if (BY_NAME[name]) return BY_NAME[name];
  if (name.startsWith(".env")) return "ini";
  return undefined; // 交给 Monaco 按扩展名判断
}
