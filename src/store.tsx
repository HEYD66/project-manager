// 全局数据：项目、Git 状态、设置、打开方式。
import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { listen } from "@tauri-apps/api/event";
import { api, errText, type AppInfo, type BgTask, type GitHubAccount, type GitInfo, type Launcher, type Project, type ScanResult, type Settings } from "./api";

interface ScanState {
  result: ScanResult | null;
}

interface Store {
  info: AppInfo | null;
  settings: Settings | null;
  launchers: Launcher[];
  projects: Project[];
  loading: boolean;
  git: Record<number, GitInfo>;
  gitLoading: boolean;
  scan: ScanState;
  setScan: (s: ScanState) => void;
  reloadProjects: () => Promise<void>;
  refreshGit: (ids?: number[]) => Promise<void>;
  saveSettings: (patch: Partial<Settings>) => Promise<Settings>;
  reloadLaunchers: () => Promise<void>;
  reloadInfo: () => Promise<void>;
  error: string | null;
  github: GitHubAccount | null;
  reloadGithub: () => Promise<GitHubAccount | null>;
  /** 后台任务（上传 Release 等），按 id 倒序 */
  tasks: BgTask[];
  dismissTask: (id: number) => Promise<void>;
}

const Ctx = createContext<Store | null>(null);

/** 早期试验版把半透明开关存在 localStorage 的 pm.glass 里；读到就搬进设置，然后删掉 */
async function adoptLocalGlass(s: Settings): Promise<Settings> {
  try {
    const old = localStorage.getItem("pm.glass");
    if (old === null) return s;
    const on = old !== "0";
    const next = on === s.glass ? s : await api.saveSettings({ ...s, glass: on });
    localStorage.removeItem("pm.glass");
    return next;
  } catch {
    return s;
  }
}

export function StoreProvider({ children, withGit = true }: { children: ReactNode; withGit?: boolean }) {
  const [info, setInfo] = useState<AppInfo | null>(null);
  const [settings, setSettings] = useState<Settings | null>(null);
  const [launchers, setLaunchers] = useState<Launcher[]>([]);
  const [projects, setProjects] = useState<Project[]>([]);
  const [loading, setLoading] = useState(true);
  const [git, setGit] = useState<Record<number, GitInfo>>({});
  const [gitLoading, setGitLoading] = useState(false);
  const [scan, setScan] = useState<ScanState>({ result: null });
  const [error, setError] = useState<string | null>(null);
  const [github, setGithub] = useState<GitHubAccount | null>(null);
  const [tasks, setTasks] = useState<BgTask[]>([]);
  useEffect(() => {
    if (!withGit) return;
    api.listTasks().then(setTasks).catch(() => {});
    const un = listen<BgTask>("task-update", (e) => {
      setTasks((old) => {
        const rest = old.filter((t) => t.id !== e.payload.id);
        return [e.payload, ...rest].sort((a, b) => b.id - a.id);
      });
    });
    return () => {
      un.then((f) => f());
    };
  }, [withGit]);
  const dismissTask = useCallback(async (id: number) => {
    await api.dismissTask(id);
    setTasks((old) => old.filter((t) => t.id !== id || t.status === "running"));
  }, []);
  const reloadGithub = useCallback(async () => {
    try {
      const a = await api.githubAccount();
      setGithub(a);
      return a;
    } catch {
      return null;
    }
  }, []);
  const settingsRef = useRef<Settings | null>(null);
  settingsRef.current = settings;

  const reloadProjects = useCallback(async () => {
    try {
      setProjects(await api.listProjects());
    } catch (e) {
      setError(errText(e));
    } finally {
      setLoading(false);
    }
  }, []);

  const refreshGit = useCallback(async (ids?: number[]) => {
    setGitLoading(true);
    try {
      const list = await api.refreshGit(ids);
      setGit((old) => {
        const next = ids ? { ...old } : {};
        for (const e of list) next[e.id] = e.info;
        return next;
      });
    } finally {
      setGitLoading(false);
    }
  }, []);

  // 先在界面上生效再写盘：拖动排序松手时列表要立刻是新顺序，不然会先弹回原位再跳过去
  const saveSettings = useCallback(async (patch: Partial<Settings>) => {
    const cur = settingsRef.current;
    if (!cur) throw new Error("设置尚未加载");
    const next = { ...cur, ...patch };
    settingsRef.current = next;
    setSettings(next);
    try {
      const saved = await api.saveSettings(next);
      setSettings(saved);
      return saved;
    } catch (e) {
      settingsRef.current = cur;
      setSettings(cur);
      throw e;
    }
  }, []);

  const reloadLaunchers = useCallback(async () => setLaunchers(await api.listLaunchers()), []);
  const reloadInfo = useCallback(async () => setInfo(await api.appInfo()), []);

  useEffect(() => {
    (async () => {
      try {
        const [i, s, l] = await Promise.all([api.appInfo(), api.getSettings(), api.listLaunchers()]);
        setInfo(i);
        setSettings(await adoptLocalGlass(s));
        setLaunchers(l);
      } catch (e) {
        setError(errText(e));
      }
      await reloadProjects();
      if (withGit) {
        refreshGit().catch(() => {});
        reloadGithub();
      }
    })();
  }, [reloadProjects, refreshGit, withGit, reloadGithub]);

  const value = useMemo<Store>(
    () => ({
      info,
      settings,
      launchers,
      projects,
      loading,
      git,
      gitLoading,
      scan,
      setScan,
      reloadProjects,
      refreshGit,
      saveSettings,
      reloadLaunchers,
      reloadInfo,
      error,
      github,
      reloadGithub,
      tasks,
      dismissTask,
    }),
    [info, settings, launchers, projects, loading, git, gitLoading, scan, reloadProjects, refreshGit, saveSettings, reloadLaunchers, reloadInfo, error, github, reloadGithub, tasks, dismissTask],
  );
  return <Ctx.Provider value={value}>{children}</Ctx.Provider>;
}

export function useStore(): Store {
  const s = useContext(Ctx);
  if (!s) throw new Error("useStore 必须在 StoreProvider 内使用");
  return s;
}

/** 系统是否处于深色模式（随系统设置实时变化） */
export function useSystemDark(): boolean {
  const q = "(prefers-color-scheme: dark)";
  const [dark, setDark] = useState(() => window.matchMedia(q).matches);
  useEffect(() => {
    const m = window.matchMedia(q);
    const on = (e: MediaQueryListEvent) => setDark(e.matches);
    m.addEventListener("change", on);
    return () => m.removeEventListener("change", on);
  }, []);
  return dark;
}
