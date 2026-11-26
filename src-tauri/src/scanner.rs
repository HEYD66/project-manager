//! 项目识别与目录扫描。

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use serde::Serialize;
use walkdir::WalkDir;

use crate::util::{display_path, wildcard_match};

/// 在目录的直接子项里查找标志文件，返回命中的标志（按设置中的顺序）。
pub fn detect_markers(dir: &Path, markers: &[String]) -> Vec<String> {
    let mut names: Option<Vec<String>> = None;
    let mut hits = vec![];
    for m in markers {
        let m = m.trim();
        if m.is_empty() {
            continue;
        }
        if m.contains('*') {
            let list = names.get_or_insert_with(|| {
                std::fs::read_dir(dir)
                    .map(|rd| rd.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect())
                    .unwrap_or_default()
            });
            if list.iter().any(|n| wildcard_match(m, n)) {
                hits.push(m.to_string());
            }
        } else if dir.join(m).symlink_metadata().is_ok() {
            hits.push(m.to_string());
        }
    }
    hits
}

/// 根据命中的标志推断技术栈。
pub fn stacks_from_markers(markers: &[String]) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for m in markers {
        let s = match m.to_lowercase().as_str() {
            "package.json" => "Node",
            "pyproject.toml" | "requirements.txt" | "setup.py" => "Python",
            "cargo.toml" => "Rust",
            "*.sln" | "*.csproj" => ".NET",
            "pom.xml" | "build.gradle" | "build.gradle.kts" => "Java",
            "go.mod" => "Go",
            _ => continue,
        };
        if !out.iter().any(|x| x == s) {
            out.push(s.to_string());
        }
    }
    out
}

/// 检测一个目录的技术栈，供手动添加时使用（总是检查内置标志 + 用户自定义标志）。
pub fn detect_stacks(dir: &Path, markers: &[String]) -> Vec<String> {
    stacks_from_markers(&detect_markers(dir, markers))
}

pub fn is_excluded(name: &str, excludes: &[String]) -> bool {
    excludes.iter().any(|p| {
        let p = p.trim();
        !p.is_empty() && wildcard_match(p, name)
    })
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Candidate {
    pub path: String,
    pub name: String,
    pub markers: Vec<String>,
    pub stacks: Vec<String>,
    /// 是否已经登记（由调用方填写）。
    pub registered: bool,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ScanProgress {
    pub dirs_scanned: u64,
    pub found: u64,
    pub errors: u64,
    pub current: String,
}

#[derive(Serialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct ScanResult {
    pub candidates: Vec<Candidate>,
    pub dirs_scanned: u64,
    /// 无权限等原因跳过的目录数量。
    pub errors: u64,
    pub cancelled: bool,
}

/// 扫描多个根目录。找到项目后不再进入其子目录；不跟随符号链接和 junction。
pub fn scan(
    roots: &[PathBuf],
    markers: &[String],
    excludes: &[String],
    cancel: &AtomicBool,
    mut progress: impl FnMut(&ScanProgress),
) -> ScanResult {
    let mut res = ScanResult::default();
    let mut last_report = std::time::Instant::now();
    'roots: for root in roots {
        let mut it = WalkDir::new(root).follow_links(false).into_iter();
        loop {
            if cancel.load(Ordering::Relaxed) {
                res.cancelled = true;
                break 'roots;
            }
            let entry = match it.next() {
                None => break,
                Some(Err(_)) => {
                    res.errors += 1;
                    continue;
                }
                Some(Ok(e)) => e,
            };
            // 符号链接和 junction 的 file_type 是 symlink，不是 dir，会在这里被跳过
            if !entry.file_type().is_dir() {
                continue;
            }
            let name = entry.file_name().to_string_lossy();
            if entry.depth() > 0 && is_excluded(&name, excludes) {
                it.skip_current_dir();
                continue;
            }
            res.dirs_scanned += 1;
            let hits = detect_markers(entry.path(), markers);
            if !hits.is_empty() {
                let path = display_path(entry.path());
                let name = entry
                    .path()
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| path.clone());
                res.candidates.push(Candidate {
                    stacks: stacks_from_markers(&hits),
                    markers: hits,
                    path,
                    name,
                    registered: false,
                });
                it.skip_current_dir();
            }
            if last_report.elapsed().as_millis() >= 120 {
                last_report = std::time::Instant::now();
                progress(&ScanProgress {
                    dirs_scanned: res.dirs_scanned,
                    found: res.candidates.len() as u64,
                    errors: res.errors,
                    current: display_path(entry.path()),
                });
            }
        }
    }
    progress(&ScanProgress {
        dirs_scanned: res.dirs_scanned,
        found: res.candidates.len() as u64,
        errors: res.errors,
        current: String::new(),
    });
    res
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{DEFAULT_EXCLUDES, DEFAULT_MARKERS};
    use std::fs;

    fn defaults() -> (Vec<String>, Vec<String>) {
        (
            DEFAULT_MARKERS.iter().map(|s| s.to_string()).collect(),
            DEFAULT_EXCLUDES.iter().map(|s| s.to_string()).collect(),
        )
    }

    fn touch(p: &Path) {
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, "x").unwrap();
    }

    #[test]
    fn stacks_detection() {
        let t = tempfile::tempdir().unwrap();
        touch(&t.path().join("package.json"));
        touch(&t.path().join("Cargo.toml"));
        touch(&t.path().join("App.sln"));
        let (m, _) = defaults();
        assert_eq!(detect_stacks(t.path(), &m), vec!["Node", "Rust", ".NET"]);
    }

    #[test]
    fn scan_tree() {
        let t = tempfile::tempdir().unwrap();
        let r = t.path();
        touch(&r.join("a/package.json"));
        touch(&r.join("a/packages/sub/package.json")); // 项目内部，不应重复识别
        touch(&r.join("b/deep/x/go.mod"));
        touch(&r.join("node_modules/lib/package.json")); // 排除目录
        touch(&r.join("c/readme.txt")); // 不是项目
        touch(&r.join("d/MARK.me")); // 自定义标志
        fs::create_dir_all(r.join("e/.git")).unwrap();

        let (mut m, ex) = defaults();
        let cancel = AtomicBool::new(false);
        let res = scan(&[r.to_path_buf()], &m, &ex, &cancel, |_| {});
        let mut names: Vec<_> = res.candidates.iter().map(|c| c.name.clone()).collect();
        names.sort();
        assert_eq!(names, vec!["a", "e", "x"]);

        m.push("MARK.me".into());
        let res = scan(&[r.to_path_buf()], &m, &ex, &cancel, |_| {});
        assert!(res.candidates.iter().any(|c| c.name == "d"));
        assert!(!res.cancelled);
    }

    #[test]
    fn scan_skips_junction() {
        let t = tempfile::tempdir().unwrap();
        let r = t.path();
        touch(&r.join("real/proj/package.json"));
        junction::create(r.join("real"), r.join("link")).unwrap();
        let (m, ex) = defaults();
        let res = scan(&[r.to_path_buf()], &m, &ex, &AtomicBool::new(false), |_| {});
        assert_eq!(res.candidates.len(), 1);
        assert!(res.candidates[0].path.contains("real"));
    }

    #[test]
    fn scan_cancel() {
        let t = tempfile::tempdir().unwrap();
        touch(&t.path().join("a/package.json"));
        let (m, ex) = defaults();
        let res = scan(&[t.path().to_path_buf()], &m, &ex, &AtomicBool::new(true), |_| {});
        assert!(res.cancelled);
        assert!(res.candidates.is_empty());
    }

    #[test]
    fn missing_root_counts_error() {
        let (m, ex) = defaults();
        let res = scan(&[PathBuf::from(r"Z:\definitely\missing\dir")], &m, &ex, &AtomicBool::new(false), |_| {});
        assert_eq!(res.errors, 1);
    }
}
