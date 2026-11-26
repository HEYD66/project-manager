// 演示模式下替代 @tauri-apps/plugin-dialog：不弹系统对话框，直接返回一个示例路径。
interface OpenOptions {
  directory?: boolean;
  multiple?: boolean;
  title?: string;
  filters?: { name: string; extensions: string[] }[];
}

export async function open(o: OpenOptions = {}): Promise<string | string[] | null> {
  const ext = o.filters?.[0]?.extensions[0];
  const path = o.directory ? "D:\\work\\new-folder" : ext === "json" ? "D:\\backup\\projects.json" : ext === "exe" ? "C:\\Program Files\\Sublime Text\\sublime_text.exe" : "D:\\work\\release\\app-setup.exe";
  return o.multiple ? [path] : path;
}

export async function save(o: { defaultPath?: string } = {}): Promise<string | null> {
  return `D:\\backup\\${o.defaultPath ?? "projects.json"}`;
}
