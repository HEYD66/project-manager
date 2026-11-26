// 全局快捷键呼出的快速搜索小窗。Enter 用默认程序打开，Shift+Enter 在主窗口浏览文件，Esc 隐藏。
import { Empty, Input, Typography } from "antd";
import type { InputRef } from "antd";
import { SearchOutlined } from "@ant-design/icons";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { useEffect, useMemo, useRef, useState } from "react";
import { api, errText, type Project } from "../api";
import { matchesQuery } from "../lib/search";
import { Kbd } from "../components/Chips";

export function rankQuick(list: Project[], q: string, limit = 8): Project[] {
  return list
    .filter((p) => p.exists && matchesQuery(p, q))
    .sort((a, b) => (b.lastOpenedAt ?? "").localeCompare(a.lastOpenedAt ?? "") || a.name.localeCompare(b.name, "zh-CN"))
    .slice(0, limit);
}

export function QuickSearch() {
  const [projects, setProjects] = useState<Project[]>([]);
  const [q, setQ] = useState("");
  const [idx, setIdx] = useState(0);
  const [err, setErr] = useState<string | null>(null);
  const input = useRef<InputRef>(null);

  const reload = async () => {
    try {
      setProjects(await api.listProjectsQuick());
    } catch (e) {
      setErr(errText(e));
    }
  };

  useEffect(() => {
    reload();
    const un1 = listen("quick-shown", () => {
      setQ("");
      setIdx(0);
      setErr(null);
      reload();
      setTimeout(() => input.current?.focus(), 30);
    });
    // 失去焦点时自动隐藏
    const un2 = getCurrentWindow().onFocusChanged(({ payload }) => {
      if (!payload) api.hideQuick();
    });
    // 窗口是第一次呼出时按隐藏状态创建的，渲染完再显示，避免闪白底。
    // sessionStorage 防止开发时页面热重载把隐藏着的小窗又弹出来。
    if (!sessionStorage.getItem("quick-shown")) {
      sessionStorage.setItem("quick-shown", "1");
      requestAnimationFrame(async () => {
        const w = getCurrentWindow();
        await w.show();
        await w.setFocus();
        input.current?.focus();
      });
    }
    return () => {
      un1.then((f) => f());
      un2.then((f) => f());
    };
  }, []);

  const results = useMemo(() => rankQuick(projects, q), [projects, q]);
  useEffect(() => setIdx(0), [q]);

  const choose = async (p: Project | undefined, shift: boolean) => {
    if (!p) return;
    try {
      if (shift) await api.showMain(p.id);
      else {
        await api.openWith(p.id);
        await api.hideQuick();
      }
    } catch (e) {
      setErr(errText(e));
    }
  };

  return (
    <div
      className="quick-root"
      onKeyDown={(e) => {
        if (e.key === "Escape") api.hideQuick();
        else if (e.key === "ArrowDown") {
          e.preventDefault();
          setIdx((i) => Math.min(i + 1, results.length - 1));
        } else if (e.key === "ArrowUp") {
          e.preventDefault();
          setIdx((i) => Math.max(i - 1, 0));
        } else if (e.key === "Enter") {
          e.preventDefault();
          choose(results[idx], e.shiftKey);
        }
      }}
    >
      <Input
        ref={input}
        autoFocus
        size="large"
        prefix={<SearchOutlined />}
        placeholder="输入项目名，支持拼音首字母"
        value={q}
        onChange={(e) => setQ(e.target.value)}
        variant="borderless"
        className="quick-input"
      />
      <div className="quick-list">
        {results.length === 0 ? (
          <Empty image={Empty.PRESENTED_IMAGE_SIMPLE} description="没有匹配的项目" />
        ) : (
          results.map((p, i) => (
            <div
              key={p.id}
              className={`quick-item${i === idx ? " on" : ""}`}
              onMouseEnter={() => setIdx(i)}
              onClick={(e) => choose(p, e.shiftKey)}
            >
              <div className="quick-name">
                <Typography.Text strong>{p.name}</Typography.Text>
                {p.category && <Typography.Text type="secondary"> · {p.category}</Typography.Text>}
              </div>
              <Typography.Text type="secondary" ellipsis className="quick-path">
                {p.path}
              </Typography.Text>
            </div>
          ))
        )}
      </div>
      <div className="quick-foot">
        {err ? (
          <Typography.Text type="danger">{err}</Typography.Text>
        ) : (
          <>
            <span>
              <Kbd>↑</Kbd>
              <Kbd>↓</Kbd>选择
            </span>
            <span>
              <Kbd>Enter</Kbd>用默认程序打开
            </span>
            <span>
              <Kbd>Shift</Kbd>
              <Kbd>Enter</Kbd>浏览文件
            </span>
            <span>
              <Kbd>Esc</Kbd>关闭
            </span>
          </>
        )}
      </div>
    </div>
  );
}
