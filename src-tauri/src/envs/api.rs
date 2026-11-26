//! 运行环境页的 Tauri 命令。前端只传 id；路径、卸载途径、删除目标都用后端扫描时记下的。

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use tauri::ipc::Channel;
use tauri::{AppHandle, State};
use tauri_plugin_opener::OpenerExt;

use super::backup::{self, Registry};
use super::cleanup::{self, GlobalCtx, Target};
use super::pathenv::{self, Resolved, Sys, PY_VARS};
use super::sizes::{self, Job};
use super::{clean, fixes, inventory, projects, rules, testdirs, uninstall};
use super::{EnvBackup, EnvCleanResult, EnvFixPreview, EnvInstall, EnvProjectClean, EnvProjectUse, EnvScan, EnvSize, Inst};
use crate::commands::{blocking, AppState};
use crate::db;
use crate::util::{display_path, now};

type R<T> = Result<T, String>;

const SIZE_THREADS: usize = 4;

/// 算项目用哪个版本时要的：已安装清单和各命令现在指向谁
pub struct Base {
    pub inv: Vec<Inst>,
    pub defaults: HashMap<&'static str, String>,
}

impl Base {
    fn fresh() -> Base {
        let sys = Sys::read();
        let inv = inventory::collect(&sys);
        let defaults = projects::defaults_from(&fixes::Ctx::new(&sys, &inv, &pathenv::run_version).before());
        Base { inv, defaults }
    }
}

#[derive(Default)]
pub struct EnvState {
    base: Mutex<Option<Arc<Base>>>,
    /// 清理项 id → 删除目标。扫描和“项目清理”都往里加；删除前会重新核对，旧的留着也不会误删。
    targets: Mutex<HashMap<String, Target>>,
    /// 上次扫描后要在后台算大小的条目
    jobs: Mutex<Vec<Job>>,
    /// 每次扫描加一，后台算大小时发现变了就停
    generation: Arc<AtomicU64>,
}

impl EnvState {
    fn base(&self) -> Option<Arc<Base>> {
        self.base.lock().ok().and_then(|b| b.clone())
    }

    /// 还没扫描过（例如先打开了项目详情）时现读一份，存起来
    async fn base_or_fresh(&self) -> R<Arc<Base>> {
        if let Some(b) = self.base() {
            return Ok(b);
        }
        let b = blocking(|| Ok(Arc::new(Base::fresh()))).await?;
        Ok(match self.base.lock() {
            Ok(mut g) => g.get_or_insert(b).clone(),
            Err(_) => b,
        })
    }

    fn inst(&self, id: &str) -> R<Inst> {
        let base = self.base().ok_or("请先扫描")?;
        base.inv.iter().find(|i| i.id == id).cloned().ok_or_else(|| "找不到这一项，请重新扫描".into())
    }

    fn add_targets(&self, list: impl IntoIterator<Item = Target>) {
        if let Ok(mut m) = self.targets.lock() {
            m.extend(list.into_iter().map(|t| (t.id.clone(), t)));
        }
    }
}

pub struct Scanned {
    pub scan: EnvScan,
    pub base: Base,
    pub targets: Vec<Target>,
    pub jobs: Vec<Job>,
}

/// 完整扫描：已安装、命令、问题、PATH、项目关联、清理清单。只读。
pub fn scan_all(rows: &[(i64, String, PathBuf)], running: Option<&Path>) -> Scanned {
    let sys = Sys::read();
    let inv = inventory::collect(&sys);
    let fx = fixes::Ctx::new(&sys, &inv, &pathenv::run_version);
    let before = fx.before();
    let issues = fixes::diagnose(&fx);
    let path = fx.index(&sys).entries();
    let commands = before.iter().map(Resolved::to_command).collect();
    let defaults = projects::defaults_from(&before);

    // 敲哪些命令时运行的是它（py 指向启动器，启动器又选中某个 Python，两个都算）
    let mut default_for: HashMap<String, Vec<String>> = HashMap::new();
    for r in &before {
        let mut ids: Vec<&String> = r.inst.iter().chain(r.runtime.iter()).collect();
        ids.dedup();
        for id in ids {
            default_for.entry(id.clone()).or_default().push(r.name.to_string());
        }
    }

    let java_home = inventory::env_var("JAVA_HOME").map(PathBuf::from);
    let pcx = projects::Ctx::new(&inv, defaults.clone(), java_home);
    let roots: Vec<(i64, PathBuf)> = rows.iter().map(|(id, _, p)| (*id, p.clone())).collect();
    let mut used = projects::collect(&roots, &pcx);

    let ps = cleanup::projects_from(rows);
    let mut pscan = cleanup::scan_projects(&ps, running);
    let history = testdirs::scan_projects(&ps);
    pscan.stale.extend(history.stale);
    pscan.targets.extend(history.targets);
    let var = |n: &str| inventory::env_var(n);
    let gcx = GlobalCtx {
        local: var("LOCALAPPDATA").map(PathBuf::from).unwrap_or_default(),
        home: var("USERPROFILE").map(PathBuf::from).unwrap_or_default(),
        var: &var,
        android_sdk: var("ANDROID_HOME").or_else(|| var("ANDROID_SDK_ROOT")).map(PathBuf::from),
        tools: before.iter().filter_map(|r| Some((r.name, r.file.clone()?))).collect(),
        projects: rows.iter().map(|(_, n, p)| (n.clone(), p.clone())).collect(),
    };
    let (caches, cache_targets) = cleanup::caches(&gcx);
    let (global, global_targets) = cleanup::global_stale(&gcx, &pscan.in_use);

    let installs: Vec<EnvInstall> = inv
        .iter()
        .map(|i| rules::to_install(i, used.remove(&i.id).unwrap_or_default(), default_for.remove(&i.id).unwrap_or_default(), fixes::default_fix(&fx, i), &inv))
        .collect();
    let mut jobs: Vec<Job> = inv
        .iter()
        .filter(|i| i.bytes.is_none())
        .map(|i| Job { id: i.id.clone(), paths: if i.sizes.is_empty() { vec![i.path.clone()] } else { i.sizes.clone() }, skip: i.size_skip.clone() })
        .collect();
    let targets: Vec<Target> = pscan.targets.into_iter().chain(cache_targets).chain(global_targets).collect();
    jobs.extend(targets.iter().map(|t| Job { id: t.id.clone(), paths: t.paths.clone(), skip: vec![] }));

    let scan = EnvScan {
        scanned_at: now(),
        installs,
        commands,
        issues,
        path,
        caches,
        artifacts: pscan.artifacts,
        stale: pscan.stale.into_iter().chain(global).collect(),
        test_dirs: history.dirs,
    };
    drop((fx, pcx));
    Scanned { scan, base: Base { inv, defaults }, targets, jobs }
}

/// 本程序自己的环境变量跟着注册表更新，从这里打开的终端、编辑器才会拿到新值
fn refresh_own_env() {
    let sys = Sys::read();
    let dirs: Vec<String> = sys.machine.iter().chain(&sys.user).map(|e| e.dir.display().to_string()).collect();
    std::env::set_var("Path", dirs.join(";"));
    for n in PY_VARS {
        match sys.var(n) {
            Some(v) => std::env::set_var(n, v),
            None => std::env::remove_var(n),
        }
    }
}

fn project_rows(state: &AppState) -> R<Vec<(i64, String, PathBuf)>> {
    Ok(db::list_projects(&*state.conn()?)?.into_iter().map(|p| (p.id, p.name, PathBuf::from(p.path))).collect())
}

fn running_exe() -> Option<PathBuf> {
    std::env::current_exe().ok()
}

// ---------------------------------------------------------------- 命令

#[tauri::command]
pub async fn env_scan(state: State<'_, AppState>, env: State<'_, EnvState>) -> R<EnvScan> {
    env.generation.fetch_add(1, Ordering::SeqCst);
    let rows = project_rows(&state)?;
    let s = blocking(move || Ok(scan_all(&rows, running_exe().as_deref()))).await?;
    if let Ok(mut b) = env.base.lock() {
        *b = Some(Arc::new(s.base));
    }
    env.add_targets(s.targets);
    if let Ok(mut j) = env.jobs.lock() {
        *j = s.jobs;
    }
    Ok(s.scan)
}

/// 后台算上次扫描里没有大小的条目，算好一项推送一项；重新扫描后停下
#[tauri::command]
pub async fn env_sizes(env: State<'_, EnvState>, on_size: Channel<EnvSize>) -> R<()> {
    let jobs = env.jobs.lock().map(|j| j.clone()).unwrap_or_default();
    let generation = env.generation.clone();
    let mine = generation.load(Ordering::SeqCst);
    blocking(move || {
        sizes::run(jobs, SIZE_THREADS, &|| generation.load(Ordering::SeqCst) == mine, &|s| {
            let _ = on_size.send(s);
        });
        Ok(())
    })
    .await
}

fn with_plan<T: Send + 'static>(base: Arc<Base>, fix_id: String, f: impl FnOnce(&fixes::Ctx, fixes::Plan) -> R<T> + Send + 'static) -> impl FnOnce() -> R<T> + Send + 'static {
    move || {
        let sys = Sys::read();
        let fx = fixes::Ctx::new(&sys, &base.inv, &pathenv::run_version);
        let plan = fixes::plan(&fx, &fix_id).ok_or("现在不需要这样改了，请重新扫描")?;
        f(&fx, plan)
    }
}

#[tauri::command]
pub async fn env_fix_preview(env: State<'_, EnvState>, fix_id: String) -> R<EnvFixPreview> {
    let base = env.base_or_fresh().await?;
    blocking(with_plan(base, fix_id, |fx, plan| Ok(fixes::preview(fx, &plan)))).await
}

/// 按修复方案改用户环境变量，改之前自动备份；返回备份 id
#[tauri::command]
pub async fn env_fix_apply(state: State<'_, AppState>, env: State<'_, EnvState>, fix_id: String) -> R<i64> {
    let base = env.base_or_fresh().await?;
    let db = state.db.clone();
    blocking(with_plan(base, fix_id, move |_, plan| {
        let conn = db.lock().map_err(|_| "数据库锁异常".to_string())?;
        let id = backup::apply(&conn, &mut Registry, &plan)?;
        refresh_own_env();
        Ok(id)
    }))
    .await
}

#[tauri::command]
pub fn env_backups(state: State<'_, AppState>) -> R<Vec<EnvBackup>> {
    backup::list(&*state.conn()?)
}

#[tauri::command]
pub async fn env_restore(state: State<'_, AppState>, id: i64) -> R<()> {
    let db = state.db.clone();
    blocking(move || {
        let conn = db.lock().map_err(|_| "数据库锁异常".to_string())?;
        backup::restore(&conn, &mut Registry, id)?;
        refresh_own_env();
        Ok(())
    })
    .await
}

/// 运行组件自己的卸载途径，等它结束；返回组件是不是已经没了
#[tauri::command]
pub async fn env_uninstall(env: State<'_, EnvState>, install_id: String) -> R<bool> {
    let inst = env.inst(&install_id)?;
    blocking(move || uninstall::uninstall(&inst)).await
}

#[tauri::command]
pub async fn env_clean(state: State<'_, AppState>, env: State<'_, EnvState>, ids: Vec<String>) -> R<Vec<EnvCleanResult>> {
    let busy: HashSet<i64> = db::pending_migrations(&*state.conn()?)?.into_iter().filter_map(|m| m.project_id).collect();
    let keep = vec![state.data_dir.clone()];
    let rows = project_rows(&state)?;
    let targets: Vec<(String, Option<Target>)> = {
        let m = env.targets.lock().map_err(|_| "清理清单锁异常".to_string())?;
        ids.into_iter().map(|id| (id.clone(), m.get(&id).cloned())).collect()
    };
    blocking(move || {
        let usage = targets.iter().any(|(_, t)| t.as_ref().is_some_and(|t| matches!(t.rule, cleanup::Rule::TestDir | cleanup::Rule::TestCache))).then(testdirs::Usage::read);
        Ok(targets
            .into_iter()
            .map(|(id, t)| match t {
                Some(t) => {
                    let history = matches!(t.rule, cleanup::Rule::TestDir | cleanup::Rule::TestCache);
                    let current = rows.iter().any(|(id, _, path)| Some(*id) == t.project && crate::util::is_within(path, &t.root) && crate::util::is_within(&t.root, path));
                    let nested = history && rows.iter().any(|(id, _, path)| Some(*id) != t.project && t.paths.iter().any(|p| {
                        let scope = if t.rule == cleanup::Rule::TestCache { p.parent().unwrap_or(p) } else { p };
                        crate::util::is_within(path, scope)
                    }));
                    if history && !current {
                        EnvCleanResult { id, ok: false, freed: 0, error: Some("项目登记或路径已改变，没有删，请重新扫描".into()) }
                    } else if nested {
                        EnvCleanResult { id, ok: false, freed: 0, error: Some("目录中包含另一个已登记项目，没有删，请重新扫描".into()) }
                    } else {
                        match usage.as_ref() {
                            Some(u) => clean::clean_with_usage(&t, &|p| busy.contains(&p), &keep, Some(u)),
                            None => clean::clean(&t, &|p| busy.contains(&p), &keep),
                        }
                    }
                },
                None => EnvCleanResult { id, ok: false, freed: 0, error: Some("找不到这一项，请重新扫描".into()) },
            })
            .collect())
    })
    .await
}

/// 在资源管理器里打开组件的安装位置，或者清理项所在的位置
#[tauri::command]
pub fn env_reveal(app: AppHandle, env: State<'_, EnvState>, id: String) -> R<()> {
    let opener = app.opener();
    if let Some(i) = env.base().and_then(|b| b.inv.iter().find(|i| i.id == id).cloned()) {
        return if i.path.is_dir() {
            opener.open_path(display_path(&i.path), None::<&str>).map_err(|e| e.to_string())
        } else {
            opener.reveal_item_in_dir(display_path(&i.path)).map_err(|e| e.to_string())
        };
    }
    let t = env.targets.lock().ok().and_then(|m| m.get(&id).cloned()).ok_or("找不到这一项，请重新扫描")?;
    match t.paths.as_slice() {
        [one] if one.exists() => opener.reveal_item_in_dir(display_path(one)).map_err(|e| e.to_string()),
        _ => opener.open_path(display_path(&t.root), None::<&str>).map_err(|e| e.to_string()),
    }
}

/// 某个项目用到电脑上的哪些运行环境
#[tauri::command]
pub async fn env_project(state: State<'_, AppState>, env: State<'_, EnvState>, project_id: i64) -> R<Vec<EnvProjectUse>> {
    let root = PathBuf::from(db::get_project(&*state.conn()?, project_id)?.path);
    let base = env.base_or_fresh().await?;
    blocking(move || {
        let cx = projects::Ctx::new(&base.inv, base.defaults.clone(), inventory::env_var("JAVA_HOME").map(PathBuf::from));
        Ok(projects::uses(&root, &cx)
            .into_iter()
            .filter_map(|(id, via)| {
                let name = base.inv.iter().find(|i| i.id == id)?.name.clone();
                Some(EnvProjectUse { install_id: id, name, via })
            })
            .collect())
    })
    .await
}

/// 文件浏览里的“清理”：这个项目的旧产物和能整个删掉的文件夹，大小当场算好
#[tauri::command]
pub async fn env_project_clean(state: State<'_, AppState>, env: State<'_, EnvState>, project_id: i64) -> R<EnvProjectClean> {
    let rows = project_rows(&state)?;
    let (out, targets) = blocking(move || {
        let ps = cleanup::projects_from(&rows);
        let p = ps.iter().find(|p| p.id == project_id).ok_or_else(|| format!("项目不存在（id={project_id}）"))?;
        let mut scan = cleanup::scan_project(p, running_exe().as_deref());
        let history = testdirs::scan_projects(std::slice::from_ref(p));
        scan.stale.extend(history.stale);
        scan.targets.extend(history.targets);
        let jobs = scan.targets.iter().map(|t| Job { id: t.id.clone(), paths: t.paths.clone(), skip: vec![] }).collect();
        let got = Mutex::new(HashMap::new());
        sizes::run(jobs, SIZE_THREADS, &|| true, &|s| {
            if let Ok(mut g) = got.lock() {
                g.insert(s.id, s.bytes);
            }
        });
        let got = got.into_inner().unwrap_or_default();
        let mut out = EnvProjectClean { stale: scan.stale, artifacts: scan.artifacts, test_dirs: history.dirs };
        for s in &mut out.stale {
            s.bytes = got.get(&s.id).copied();
        }
        for d in &mut out.test_dirs {
            d.bytes = got.get(&d.id).copied();
        }
        for a in &mut out.artifacts {
            a.bytes = got.get(&a.id).copied();
        }
        Ok((out, scan.targets))
    })
    .await?;
    env.add_targets(targets);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 读本机数据的完整扫描，只读。手动运行：
    /// $env:PM_DB='…\projects.db'; cargo test --lib real_scan -- --ignored --nocapture
    #[test]
    #[ignore = "读本机注册表、文件和项目数据库"]
    fn real_scan() {
        let db = std::env::var("PM_DB").expect("设置 PM_DB");
        let conn = rusqlite::Connection::open_with_flags(&db, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        let mut st = conn.prepare("SELECT id, name, path FROM projects ORDER BY id").unwrap();
        let rows: Vec<(i64, String, PathBuf)> = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, PathBuf::from(r.get::<_, String>(2)?)))).unwrap().flatten().collect();
        let t = std::time::Instant::now();
        let s = scan_all(&rows, running_exe().as_deref());
        println!("扫描 {:?}", t.elapsed());
        let json = serde_json::to_string(&s.scan).unwrap();
        println!("JSON {} 字节；已安装 {}，命令 {}，问题 {}，PATH {}，缓存 {}，依赖文件夹 {}，旧产物 {}，待算大小 {}", json.len(), s.scan.installs.len(), s.scan.commands.len(), s.scan.issues.len(), s.scan.path.len(), s.scan.caches.len(), s.scan.artifacts.len(), s.scan.stale.len(), s.jobs.len());
        for i in &s.scan.installs {
            println!("{:<24} {:?} | 默认 {:?} | 设为默认 {:?} | 项目 {} | {:?}", i.id, i.version, i.default_for, i.set_default_fix, i.used_by.len(), i.advice);
        }
        for i in &s.scan.issues {
            println!("问题 [{:?}] {} | 修复 {:?}", i.level, i.title, i.fixes.iter().map(|f| &f.id).collect::<Vec<_>>());
        }
        // 每个前端拿到的清理 id 都要有删除目标，每个没有大小的条目都要有计算任务
        let ids: HashSet<&str> = s.targets.iter().map(|t| t.id.as_str()).collect();
        for id in s.scan.caches.iter().map(|c| &c.id).chain(s.scan.artifacts.iter().map(|a| &a.id)).chain(s.scan.stale.iter().map(|x| &x.id)) {
            assert!(ids.contains(id.as_str()), "{id} 没有删除目标");
        }
        let jobs: HashSet<&str> = s.jobs.iter().map(|j| j.id.as_str()).collect();
        for i in s.scan.installs.iter().filter(|i| i.bytes.is_none()) {
            assert!(jobs.contains(i.id.as_str()), "{} 没有计算任务", i.id);
        }
    }
}
