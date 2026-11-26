//! 后台算大小。不跟随符号链接和目录联接：pnpm 的 node_modules 里全是联接，跟进去会重复算，甚至算到项目外面。

use std::fs;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::thread;

use super::EnvSize;
use crate::util::is_within;

const REPARSE: u32 = 0x400;

/// 一个文件或文件夹占的字节数（文件的实际长度之和）；`skip` 里的子目录不算。`stop()` 为真时提前结束。
pub fn size_of(path: &Path, skip: &[PathBuf], stop: &dyn Fn() -> bool) -> u64 {
    let Ok(meta) = fs::symlink_metadata(path) else { return 0 };
    if meta.file_attributes() & REPARSE != 0 {
        return 0;
    }
    if !meta.is_dir() {
        return meta.len();
    }
    let mut total = 0;
    let mut stack = vec![path.to_path_buf()];
    while let Some(dir) = stack.pop() {
        if stop() {
            break;
        }
        let Ok(rd) = fs::read_dir(&dir) else { continue };
        for e in rd.flatten() {
            // DirEntry::metadata 在 Windows 上不跟随链接，也不用再访问磁盘
            let Ok(m) = e.metadata() else { continue };
            if m.file_attributes() & REPARSE != 0 {
                continue;
            }
            if m.is_dir() {
                let p = e.path();
                if !skip.iter().any(|s| is_within(&p, s)) {
                    stack.push(p);
                }
            } else {
                total += m.len();
            }
        }
    }
    total
}

#[derive(Clone, Debug)]
pub struct Job {
    pub id: String,
    pub paths: Vec<PathBuf>,
    pub skip: Vec<PathBuf>,
}

/// 用 `threads` 个线程依次算完 `jobs`，每算好一项调用一次 `emit`。`alive()` 变假（重新扫描了）就停下，不再推送。
pub fn run(jobs: Vec<Job>, threads: usize, alive: &(dyn Fn() -> bool + Sync), emit: &(dyn Fn(EnvSize) + Sync)) {
    let queue = Mutex::new(jobs.into_iter());
    let stop = || !alive();
    thread::scope(|s| {
        for _ in 0..threads.max(1) {
            s.spawn(|| loop {
                if !alive() {
                    return;
                }
                let Some(job) = queue.lock().ok().and_then(|mut q| q.next()) else { return };
                let bytes = job.paths.iter().map(|p| size_of(p, &job.skip, &stop)).sum();
                if alive() {
                    emit(EnvSize { id: job.id, bytes });
                }
            });
        }
    });
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::process::Command;
    use std::sync::atomic::{AtomicBool, Ordering};

    pub(crate) fn put(p: &Path, bytes: usize) {
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, vec![b'x'; bytes]).unwrap();
    }

    /// 建一个目录联接（不需要管理员）
    pub(crate) fn junction(link: &Path, target: &Path) {
        let ok = Command::new("cmd").arg("/c").arg("mklink").arg("/J").arg(link).arg(target).output().unwrap().status.success();
        assert!(ok, "mklink /J 失败");
    }

    #[test]
    fn counts_files_but_not_links_or_skipped() {
        let t = tempfile::tempdir().unwrap();
        let (root, outside) = (t.path().join("root"), t.path().join("outside"));
        put(&root.join("a.bin"), 100);
        put(&root.join("sub").join("b.bin"), 20);
        put(&root.join("jbr").join("big.bin"), 5000);
        put(&outside.join("huge.bin"), 100_000);
        junction(&root.join("link"), &outside);
        let never = || false;
        assert_eq!(size_of(&root, &[root.join("jbr")], &never), 120);
        assert_eq!(size_of(&root, &[], &never), 5120);
        assert_eq!(size_of(&root.join("a.bin"), &[], &never), 100);
        assert_eq!(size_of(&root.join("link"), &[], &never), 0);
        assert_eq!(size_of(&t.path().join("missing"), &[], &never), 0);
    }

    #[test]
    fn runs_jobs_and_stops_when_cancelled() {
        let t = tempfile::tempdir().unwrap();
        put(&t.path().join("a").join("x"), 10);
        put(&t.path().join("b").join("y"), 7);
        let jobs = || {
            vec![
                Job { id: "a".into(), paths: vec![t.path().join("a")], skip: vec![] },
                Job { id: "ab".into(), paths: vec![t.path().join("a"), t.path().join("b")], skip: vec![] },
            ]
        };
        let got = Mutex::new(Vec::new());
        run(jobs(), 2, &|| true, &|s| got.lock().unwrap().push(s));
        let mut got = got.into_inner().unwrap();
        got.sort_by(|a, b| a.id.cmp(&b.id));
        assert_eq!(got, [EnvSize { id: "a".into(), bytes: 10 }, EnvSize { id: "ab".into(), bytes: 17 }]);

        let alive = AtomicBool::new(false);
        let none = Mutex::new(Vec::new());
        run(jobs(), 2, &|| alive.load(Ordering::SeqCst), &|s| none.lock().unwrap().push(s));
        assert!(none.into_inner().unwrap().is_empty());
    }
}
