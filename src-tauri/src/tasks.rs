//! 后台任务：在独立线程里运行（目前用于上传 Release），通过全局事件 `task-update` 把进度推给界面。
//! 关闭弹窗不影响任务；任务可以取消。

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use serde::Serialize;

use crate::util::now;

/// 任务更新的通知回调（由调用方把它转成窗口事件）。这里不直接依赖 Tauri，便于单元测试。
pub type Notify = Arc<dyn Fn(Task) + Send + Sync>;

#[derive(Serialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct Task {
    pub id: u64,
    pub kind: String,
    pub title: String,
    pub project_id: Option<i64>,
    /// running / done / failed / cancelled
    pub status: String,
    /// 当前阶段：preparing / zipping / creating / uploading / publishing / cleaning
    pub stage: String,
    /// 当前处理的文件名等
    pub detail: String,
    pub file_index: usize,
    pub file_count: usize,
    /// 当前阶段的进度
    pub bytes_done: u64,
    pub bytes_total: u64,
    /// 所有附件合计（用于总进度）
    pub all_done: u64,
    pub all_total: u64,
    /// 字节/秒
    pub speed: f64,
    pub url: Option<String>,
    pub error: Option<String>,
    pub started_at: String,
    pub finished_at: Option<String>,
    /// 用于判断重复任务，例如 owner/repo@tag
    pub key: String,
}

struct Entry {
    task: Task,
    cancel: Arc<AtomicBool>,
}

#[derive(Default)]
pub struct Tasks {
    map: Mutex<HashMap<u64, Entry>>,
    next: AtomicU64,
}

impl Tasks {
    pub fn list(&self) -> Vec<Task> {
        let mut v: Vec<Task> = self.map.lock().map(|m| m.values().map(|e| e.task.clone()).collect()).unwrap_or_default();
        v.sort_by(|a, b| b.id.cmp(&a.id));
        v
    }

    pub fn running_count(&self) -> usize {
        self.map.lock().map(|m| m.values().filter(|e| e.task.status == "running").count()).unwrap_or(0)
    }

    pub fn cancel(&self, id: u64) -> bool {
        match self.map.lock().ok().and_then(|m| m.get(&id).map(|e| e.cancel.clone())) {
            Some(c) => {
                c.store(true, Ordering::SeqCst);
                true
            }
            None => false,
        }
    }

    /// 移除已结束的任务；运行中的不移除。
    pub fn dismiss(&self, id: u64) {
        if let Ok(mut m) = self.map.lock() {
            if m.get(&id).is_some_and(|e| e.task.status != "running") {
                m.remove(&id);
            }
        }
    }

    /// 登记一个新任务。`key` 相同且仍在运行的任务已存在时返回错误。
    pub fn start(self: &Arc<Self>, app: Option<Notify>, kind: &str, title: &str, project_id: Option<i64>, key: &str) -> Result<TaskHandle, String> {
        let mut m = self.map.lock().map_err(|_| "任务列表锁异常")?;
        if m.values().any(|e| e.task.status == "running" && e.task.key == key) {
            return Err("同一个版本正在上传中，请等它完成".into());
        }
        let id = self.next.fetch_add(1, Ordering::SeqCst) + 1;
        let cancel = Arc::new(AtomicBool::new(false));
        let task = Task {
            id,
            kind: kind.into(),
            title: title.into(),
            project_id,
            status: "running".into(),
            stage: "preparing".into(),
            started_at: now(),
            key: key.into(),
            ..Default::default()
        };
        m.insert(id, Entry { task: task.clone(), cancel: cancel.clone() });
        drop(m);
        let h = TaskHandle {
            id,
            tasks: self.clone(),
            app,
            cancel,
            meter: Mutex::new(Meter { last_emit: Instant::now(), last_bytes: 0, last_t: Instant::now(), speed: 0.0 }),
        };
        h.emit(task);
        Ok(h)
    }
}

struct Meter {
    last_emit: Instant,
    last_bytes: u64,
    last_t: Instant,
    speed: f64,
}

/// 任务执行方用来报告进度。
pub struct TaskHandle {
    pub id: u64,
    tasks: Arc<Tasks>,
    app: Option<Notify>,
    cancel: Arc<AtomicBool>,
    meter: Mutex<Meter>,
}

impl TaskHandle {
    fn emit(&self, t: Task) {
        if let Some(n) = &self.app {
            n(t);
        }
    }

    fn update(&self, force: bool, f: impl FnOnce(&mut Task)) {
        let snapshot = {
            let Ok(mut m) = self.tasks.map.lock() else { return };
            let Some(e) = m.get_mut(&self.id) else { return };
            f(&mut e.task);
            e.task.clone()
        };
        let mut meter = self.meter.lock().unwrap();
        // 进度事件最多每 150 毫秒发一次，阶段变化立即发
        if force || meter.last_emit.elapsed().as_millis() >= 150 {
            meter.last_emit = Instant::now();
            drop(meter);
            self.emit(snapshot);
        }
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancel.load(Ordering::SeqCst)
    }

    pub fn stage(&self, stage: &str, detail: &str) {
        if let Ok(mut m) = self.meter.lock() {
            m.last_bytes = 0;
            m.last_t = Instant::now();
            m.speed = 0.0;
        }
        self.update(true, |t| {
            t.stage = stage.into();
            t.detail = detail.into();
            t.bytes_done = 0;
            t.bytes_total = 0;
            t.speed = 0.0;
        });
    }

    pub fn totals(&self, file_count: usize, all_total: u64) {
        self.update(true, |t| {
            t.file_count = file_count;
            t.all_total = all_total;
        });
    }

    pub fn file(&self, index: usize, name: &str) {
        self.update(true, |t| {
            t.file_index = index;
            t.detail = name.into();
        });
    }

    /// 当前阶段的字节进度；`all_done` 是全部附件累计已完成的字节数。
    pub fn bytes(&self, done: u64, total: u64, all_done: u64) {
        let speed = {
            let mut m = self.meter.lock().unwrap();
            let dt = m.last_t.elapsed().as_secs_f64();
            if dt >= 0.5 {
                let inst = done.saturating_sub(m.last_bytes) as f64 / dt;
                // 指数平滑，避免速度数字跳动
                m.speed = if m.speed == 0.0 { inst } else { m.speed * 0.7 + inst * 0.3 };
                m.last_bytes = done;
                m.last_t = Instant::now();
            }
            m.speed
        };
        self.update(done >= total, |t| {
            t.bytes_done = done;
            t.bytes_total = total;
            t.all_done = all_done;
            t.speed = speed;
        });
    }

    pub fn finish(&self, result: Result<String, String>) {
        let cancelled = self.is_cancelled();
        self.update(true, |t| {
            t.finished_at = Some(now());
            t.speed = 0.0;
            match result {
                Ok(url) => {
                    t.status = "done".into();
                    t.url = Some(url);
                    t.all_done = t.all_total;
                }
                Err(_) if cancelled => {
                    t.status = "cancelled".into();
                    t.error = Some("已取消".into());
                }
                Err(e) => {
                    t.status = "failed".into();
                    t.error = Some(e);
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lifecycle() {
        let tasks = Arc::new(Tasks::default());
        let h = tasks.start(None, "release", "上传 v1", Some(1), "o/r@v1").unwrap();
        assert!(tasks.start(None, "release", "again", Some(1), "o/r@v1").is_err(), "同一个版本不能同时上传两次");
        h.totals(2, 300);
        h.stage("uploading", "a.exe");
        h.bytes(100, 200, 100);
        let t = tasks.list().remove(0);
        assert_eq!((t.status.as_str(), t.stage.as_str(), t.bytes_done, t.all_total), ("running", "uploading", 100, 300));
        assert_eq!(tasks.running_count(), 1);
        tasks.dismiss(h.id);
        assert_eq!(tasks.list().len(), 1, "运行中的任务不能移除");
        assert!(tasks.cancel(h.id));
        assert!(h.is_cancelled());
        h.finish(Err("x".into()));
        assert_eq!(tasks.list()[0].status, "cancelled");
        tasks.dismiss(h.id);
        assert!(tasks.list().is_empty());

        let h2 = tasks.start(None, "release", "上传 v1", Some(1), "o/r@v1").unwrap();
        h2.finish(Ok("https://x".into()));
        let t = tasks.list().remove(0);
        assert_eq!((t.status.as_str(), t.url.as_deref()), ("done", Some("https://x")));
    }
}
