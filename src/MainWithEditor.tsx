// 主窗口入口：在最外层提供编辑器状态，切换页面时打开的文件不会丢。
import MainApp from "./App";
import { EditorProvider } from "./components/editor/EditorStore";

export default function MainWithEditor() {
  return (
    <EditorProvider>
      <MainApp />
    </EditorProvider>
  );
}
