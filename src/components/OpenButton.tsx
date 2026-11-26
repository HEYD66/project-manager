// 分裂按钮：主按钮用默认程序打开，下拉选择其他打开方式。
import { Button, Dropdown, Space } from "antd";
import { AimOutlined, DownOutlined } from "@ant-design/icons";
import type { Project } from "../api";
import { useStore } from "../store";
import type { ProjectActions } from "./actions";

export function OpenButton({ p, actions, size = "small" }: { p: Project; actions: ProjectActions; size?: "small" | "middle" }) {
  const { launchers } = useStore();
  if (!p.exists) {
    return (
      <Button size={size} icon={<AimOutlined />} onClick={() => actions.relocate(p)}>
        重新定位
      </Button>
    );
  }
  const def = actions.defaultLauncherId(p);
  return (
    <Space.Compact size={size}>
      <Button onClick={() => actions.open(p)} onDoubleClick={(e) => e.stopPropagation()}>
        {actions.launcherName(def)}
      </Button>
      <Dropdown
        trigger={["click"]}
        menu={{
          items: launchers.map((l) => ({ key: l.id, label: l.program === "explorer" ? "资源管理器" : l.name })),
          onClick: ({ key }) => actions.open(p, key),
        }}
      >
        <Button icon={<DownOutlined />} onDoubleClick={(e) => e.stopPropagation()} />
      </Dropdown>
    </Space.Compact>
  );
}
