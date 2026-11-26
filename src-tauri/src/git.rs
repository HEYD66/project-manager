//! 调用系统 `git` 命令获取仓库状态。

use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};

use serde::Serialize;

use crate::util::CREATE_NO_WINDOW;

#[derive(Serialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CommitInfo {
    pub hash: String,
    pub subject: String,
    pub date: String,
}

#[derive(Serialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct GitInfo {
    pub is_repo: bool,
    pub branch: Option<String>,
    pub detached: bool,
    pub upstream: Option<String>,
    pub ahead: u32,
    pub behind: u32,
    pub changes: u32,
    pub untracked: u32,
    pub last_commit: Option<CommitInfo>,
    /// 去掉了用户名和密码的远程地址。
    pub remote: Option<String>,
    pub host: Option<String>,
    pub owner: Option<String>,
    pub error: Option<String>,
}

fn git(dir: &Path, args: &[&str]) -> Result<std::process::Output, String> {
    Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .stdin(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("无法运行 git：{e}"))
}

/// 在已存在的空目录里初始化仓库。
pub fn init_repo(dir: &Path) -> Result<(), String> {
    let o = git(dir, &["init", "-q"])?;
    if !o.status.success() {
        return Err(format!("git init 失败：{}", String::from_utf8_lossy(&o.stderr).trim()));
    }
    Ok(())
}

pub fn git_version() -> Option<String> {
    let out = Command::new("git")
        .arg("--version")
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

#[derive(Debug, Default, PartialEq)]
pub struct StatusSummary {
    pub branch: Option<String>,
    pub detached: bool,
    pub upstream: Option<String>,
    pub ahead: u32,
    pub behind: u32,
    pub changes: u32,
    pub untracked: u32,
}

/// 解析 `git status --porcelain=v2 --branch` 的输出。
pub fn parse_status_v2(out: &str) -> StatusSummary {
    let mut s = StatusSummary::default();
    for line in out.lines() {
        if let Some(rest) = line.strip_prefix("# branch.head ") {
            if rest == "(detached)" {
                s.detached = true;
            } else {
                s.branch = Some(rest.to_string());
            }
        } else if let Some(rest) = line.strip_prefix("# branch.upstream ") {
            s.upstream = Some(rest.to_string());
        } else if let Some(rest) = line.strip_prefix("# branch.ab ") {
            for part in rest.split_whitespace() {
                if let Some(n) = part.strip_prefix('+') {
                    s.ahead = n.parse().unwrap_or(0);
                } else if let Some(n) = part.strip_prefix('-') {
                    s.behind = n.parse().unwrap_or(0);
                }
            }
        } else if line.starts_with("1 ") || line.starts_with("2 ") || line.starts_with("u ") {
            s.changes += 1;
        } else if line.starts_with("? ") {
            s.changes += 1;
            s.untracked += 1;
        }
    }
    s
}

/// 去掉 URL 中的用户名和密码（避免把 token 显示出来）。
pub fn sanitize_remote(url: &str) -> String {
    let url = url.trim();
    if let Some(idx) = url.find("://") {
        let (scheme, rest) = url.split_at(idx + 3);
        let (authority, path) = match rest.find('/') {
            Some(i) => rest.split_at(i),
            None => (rest, ""),
        };
        let host = match authority.rfind('@') {
            Some(i) if !scheme.starts_with("ssh") => &authority[i + 1..],
            _ => authority,
        };
        return format!("{scheme}{host}{path}");
    }
    url.to_string()
}

/// 从远程地址解析出 host 和 owner。支持 `https://host/owner/repo.git`、`git@host:owner/repo.git`、`ssh://git@host:22/owner/repo`。
pub fn parse_remote(url: &str) -> Option<(String, String)> {
    let url = url.trim();
    let (host, path) = if let Some(idx) = url.find("://") {
        let rest = &url[idx + 3..];
        let (authority, path) = rest.split_once('/')?;
        let authority = authority.rsplit('@').next()?;
        let host = authority.split(':').next()?;
        (host.to_string(), path.to_string())
    } else if let Some((left, path)) = url.split_once(':') {
        // scp 风格：git@host:owner/repo.git（排除 Windows 盘符路径 D:\...）
        if left.len() <= 1 || path.starts_with('\\') {
            return None;
        }
        let host = left.rsplit('@').next()?;
        (host.to_string(), path.to_string())
    } else {
        return None;
    };
    let segs: Vec<&str> = path.trim_matches('/').split('/').filter(|s| !s.is_empty()).collect();
    if host.is_empty() || segs.len() < 2 {
        return None;
    }
    let owner = segs[..segs.len() - 1].join("/");
    Some((host.to_lowercase(), owner))
}

pub fn parse_commit(out: &str) -> Option<CommitInfo> {
    let mut it = out.trim_end_matches(['\r', '\n']).split('\0');
    let hash = it.next()?.to_string();
    if hash.is_empty() {
        return None;
    }
    Some(CommitInfo {
        hash,
        subject: it.next().unwrap_or("").to_string(),
        date: it.next().unwrap_or("").to_string(),
    })
}

pub fn git_info(dir: &Path) -> GitInfo {
    let mut info = GitInfo::default();
    if !dir.exists() {
        info.error = Some("路径不存在".into());
        return info;
    }
    let out = match git(dir, &["status", "--porcelain=v2", "--branch"]) {
        Ok(o) => o,
        Err(e) => {
            info.error = Some(e);
            return info;
        }
    };
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        if !err.contains("not a git repository") {
            info.error = Some(err.trim().to_string());
        }
        return info;
    }
    info.is_repo = true;
    let s = parse_status_v2(&String::from_utf8_lossy(&out.stdout));
    info.branch = s.branch;
    info.detached = s.detached;
    info.upstream = s.upstream;
    info.ahead = s.ahead;
    info.behind = s.behind;
    info.changes = s.changes;
    info.untracked = s.untracked;
    if let Ok(o) = git(dir, &["log", "-1", "--format=%H%x00%s%x00%cI"]) {
        if o.status.success() {
            info.last_commit = parse_commit(&String::from_utf8_lossy(&o.stdout));
        }
    }
    if let Ok(o) = git(dir, &["remote", "get-url", "origin"]) {
        if o.status.success() {
            let raw = String::from_utf8_lossy(&o.stdout).trim().to_string();
            if !raw.is_empty() {
                if let Some((h, ow)) = parse_remote(&raw) {
                    info.host = Some(h);
                    info.owner = Some(ow);
                }
                info.remote = Some(sanitize_remote(&raw));
            }
        }
    }
    info
}

// ---------------------------------------------------------------- 提交历史（只读）

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct GitRef {
    pub name: String,
    /// head（HEAD 指向的分支或分离的 HEAD）/ branch / remote / tag / other
    pub kind: String,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LogCommit {
    pub hash: String,
    pub parents: Vec<String>,
    pub author: String,
    pub email: String,
    pub date: String,
    pub subject: String,
    pub refs: Vec<GitRef>,
}

#[derive(Serialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct GitLog {
    pub commits: Vec<LogCommit>,
    pub has_more: bool,
    pub head: Option<String>,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct FileChange {
    /// A 新增 / M 修改 / D 删除 / R 重命名 / C 复制 / T 类型变化 / ? 未跟踪 / U 冲突
    pub status: String,
    pub path: String,
    pub old_path: Option<String>,
    /// 二进制文件为 None
    pub additions: Option<u32>,
    pub deletions: Option<u32>,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct CommitDetail {
    pub hash: String,
    pub message: String,
    pub files: Vec<FileChange>,
    pub truncated: bool,
}

const REC: char = '\u{1e}';
const SEP: char = '\u{1f}';
const MAX_FILES: usize = 1000;

/// 提交号只允许十六进制，防止被当成命令行选项。
pub fn valid_rev(s: &str) -> bool {
    (4..=64).contains(&s.len()) && s.chars().all(|c| c.is_ascii_hexdigit())
}

/// 解析 `--decorate=full` 的 `%D`：`HEAD -> refs/heads/main, refs/remotes/origin/main, tag: refs/tags/v1`
pub fn parse_refs(d: &str) -> Vec<GitRef> {
    let mut out = vec![];
    for part in d.split(", ").map(str::trim).filter(|s| !s.is_empty()) {
        let (head, r) = match part.strip_prefix("HEAD -> ") {
            Some(r) => (true, r),
            None => (false, part),
        };
        let (kind, name) = if r == "HEAD" {
            ("head", "HEAD".to_string())
        } else if let Some(t) = r.strip_prefix("tag: ") {
            ("tag", t.trim_start_matches("refs/tags/").to_string())
        } else if let Some(b) = r.strip_prefix("refs/heads/") {
            (if head { "head" } else { "branch" }, b.to_string())
        } else if let Some(b) = r.strip_prefix("refs/remotes/") {
            if b.ends_with("/HEAD") {
                continue; // origin/HEAD 没什么信息量
            }
            ("remote", b.to_string())
        } else if let Some(t) = r.strip_prefix("refs/tags/") {
            ("tag", t.to_string())
        } else {
            ("other", r.trim_start_matches("refs/").to_string())
        };
        out.push(GitRef { name, kind: kind.into() });
    }
    out
}

pub fn parse_log(out: &str) -> Vec<LogCommit> {
    out.split(REC)
        .filter_map(|rec| {
            let rec = rec.trim_start_matches(['\r', '\n']);
            if rec.is_empty() {
                return None;
            }
            let f: Vec<&str> = rec.splitn(7, SEP).collect();
            if f.len() < 7 || f[0].is_empty() {
                return None;
            }
            Some(LogCommit {
                hash: f[0].to_string(),
                parents: f[1].split_whitespace().map(String::from).collect(),
                author: f[2].to_string(),
                email: f[3].to_string(),
                date: f[4].to_string(),
                refs: parse_refs(f[5]),
                subject: f[6].trim_end_matches(['\r', '\n']).to_string(),
            })
        })
        .collect()
}

/// 读取所有分支的提交历史，拓扑排序（子提交在父提交之前）。
pub fn git_log(dir: &Path, skip: usize, limit: usize) -> Result<GitLog, String> {
    let fmt = format!("--format={REC}%H{SEP}%P{SEP}%an{SEP}%ae{SEP}%cI{SEP}%D{SEP}%s");
    let skip_arg = format!("--skip={skip}");
    let n_arg = format!("-n{}", limit + 1);
    let out = git(dir, &["log", "--all", "--topo-order", "--decorate=full", &fmt, &skip_arg, &n_arg])?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        // 空仓库（还没有提交）
        if err.contains("does not have any commits") || err.contains("bad default revision") {
            return Ok(GitLog::default());
        }
        return Err(err.trim().to_string());
    }
    let mut commits = parse_log(&String::from_utf8_lossy(&out.stdout));
    let has_more = commits.len() > limit;
    commits.truncate(limit);
    let head = git(dir, &["rev-parse", "HEAD"])
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string());
    Ok(GitLog { commits, has_more, head })
}

fn split_z(s: &str) -> Vec<&str> {
    s.split('\0').collect()
}

/// `git diff-tree -z --name-status` 的输出。
pub fn parse_name_status_z(s: &str) -> Vec<FileChange> {
    let t = split_z(s);
    let mut out = vec![];
    let mut i = 0;
    while i < t.len() {
        let st = t[i].trim();
        i += 1;
        if st.is_empty() {
            continue;
        }
        let code = st.chars().next().unwrap().to_string();
        if code == "R" || code == "C" {
            let old = t.get(i).copied().unwrap_or("").to_string();
            let new = t.get(i + 1).copied().unwrap_or("").to_string();
            i += 2;
            out.push(FileChange { status: code, path: new, old_path: Some(old), additions: None, deletions: None });
        } else {
            let p = t.get(i).copied().unwrap_or("").to_string();
            i += 1;
            out.push(FileChange { status: code, path: p, old_path: None, additions: None, deletions: None });
        }
    }
    out
}

/// `git diff-tree -z --numstat` 的输出，返回 路径 → (增加, 删除)。二进制文件是 `-`。
pub fn parse_numstat_z(s: &str) -> Vec<(String, Option<u32>, Option<u32>)> {
    let t = split_z(s);
    let mut out = vec![];
    let mut i = 0;
    while i < t.len() {
        let tok = t[i];
        i += 1;
        if tok.is_empty() {
            continue;
        }
        let mut parts = tok.splitn(3, '\t');
        let a = parts.next().unwrap_or("").parse().ok();
        let d = parts.next().unwrap_or("").parse().ok();
        let rest = parts.next().unwrap_or("");
        let path = if rest.is_empty() {
            // 重命名：后面跟着 旧路径\0新路径\0
            let new = t.get(i + 1).copied().unwrap_or("").to_string();
            i += 2;
            new
        } else {
            rest.to_string()
        };
        out.push((path, a, d));
    }
    out
}

pub fn commit_detail(dir: &Path, hash: &str) -> Result<CommitDetail, String> {
    if !valid_rev(hash) {
        return Err("无效的提交号".into());
    }
    let run = |args: &[&str]| -> Result<String, String> {
        let o = git(dir, args)?;
        if !o.status.success() {
            return Err(String::from_utf8_lossy(&o.stderr).trim().to_string());
        }
        Ok(String::from_utf8_lossy(&o.stdout).into_owned())
    };
    let message = run(&["show", "-s", "--format=%B", hash])?.trim_end().to_string();
    let parents = run(&["show", "-s", "--format=%P", hash])?;
    let first_parent = parents.split_whitespace().next().map(String::from);
    // 合并提交和第一个父提交比较；根提交和空树比较
    let base: Vec<&str> = match &first_parent {
        Some(p) => vec![p.as_str(), hash],
        None => vec!["--root", hash],
    };
    let mut ns_args = vec!["diff-tree", "-r", "-M", "-z", "--no-commit-id", "--name-status"];
    ns_args.extend(&base);
    let mut num_args = vec!["diff-tree", "-r", "-M", "-z", "--no-commit-id", "--numstat"];
    num_args.extend(&base);
    let mut files = parse_name_status_z(&run(&ns_args)?);
    let nums = parse_numstat_z(&run(&num_args)?);
    for f in &mut files {
        if let Some((_, a, d)) = nums.iter().find(|(p, _, _)| p == &f.path) {
            f.additions = *a;
            f.deletions = *d;
        }
    }
    let truncated = files.len() > MAX_FILES;
    files.truncate(MAX_FILES);
    Ok(CommitDetail { hash: hash.to_string(), message, files, truncated })
}

/// `git status --porcelain=v1 -z` 的输出。
pub fn parse_porcelain_v1_z(s: &str) -> Vec<FileChange> {
    let t = split_z(s);
    let mut out = vec![];
    let mut i = 0;
    while i < t.len() {
        let tok = t[i];
        i += 1;
        if tok.len() < 4 {
            continue;
        }
        let (xy, path) = tok.split_at(3);
        let x = xy.chars().next().unwrap_or(' ');
        let y = xy.chars().nth(1).unwrap_or(' ');
        let old = if x == 'R' || x == 'C' {
            let o = t.get(i).map(|s| s.to_string());
            i += 1;
            o
        } else {
            None
        };
        let status = if xy.starts_with("??") {
            "?"
        } else if x == 'U' || y == 'U' || (x == 'A' && y == 'A') || (x == 'D' && y == 'D') {
            "U"
        } else {
            let c = if x != ' ' { x } else { y };
            match c {
                'A' => "A",
                'D' => "D",
                'R' => "R",
                'C' => "C",
                'T' => "T",
                _ => "M",
            }
        };
        out.push(FileChange { status: status.into(), path: path.to_string(), old_path: old, additions: None, deletions: None });
    }
    out
}

pub fn working_changes(dir: &Path) -> Result<Vec<FileChange>, String> {
    let o = git(dir, &["status", "--porcelain=v1", "-z"])?;
    if !o.status.success() {
        return Err(String::from_utf8_lossy(&o.stderr).trim().to_string());
    }
    let mut v = parse_porcelain_v1_z(&String::from_utf8_lossy(&o.stdout));
    v.truncate(MAX_FILES);
    Ok(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refs_parse() {
        let r = parse_refs("HEAD -> refs/heads/main, refs/remotes/origin/main, refs/remotes/origin/HEAD, tag: refs/tags/v1.0, refs/stash");
        let k: Vec<(&str, &str)> = r.iter().map(|x| (x.kind.as_str(), x.name.as_str())).collect();
        assert_eq!(k, vec![("head", "main"), ("remote", "origin/main"), ("tag", "v1.0"), ("other", "stash")]);
        assert_eq!(parse_refs("HEAD, refs/heads/dev")[0].kind, "head");
        assert!(parse_refs("").is_empty());
    }

    #[test]
    fn log_parse() {
        let s = format!("{REC}aaa{SEP}bbb ccc{SEP}张三{SEP}z@x{SEP}2026-01-01T00:00:00+08:00{SEP}refs/heads/dev{SEP}合并 a|b\n{REC}bbb{SEP}{SEP}李四{SEP}l@x{SEP}2026-01-01T00:00:00+08:00{SEP}{SEP}init\n");
        let v = parse_log(&s);
        assert_eq!(v.len(), 2);
        assert_eq!(v[0].parents, vec!["bbb", "ccc"]);
        assert_eq!(v[0].subject, "合并 a|b");
        assert_eq!(v[0].refs[0].name, "dev");
        assert!(v[1].parents.is_empty());
    }

    #[test]
    fn diff_parse() {
        let ns = "M\0src/a.rs\0R087\0old.txt\0new.txt\0A\0img.png\0";
        let v = parse_name_status_z(ns);
        assert_eq!(v.len(), 3);
        assert_eq!(v[1].status, "R");
        assert_eq!(v[1].old_path.as_deref(), Some("old.txt"));
        let num = "3\t1\tsrc/a.rs\x002\t0\t\0old.txt\0new.txt\0-\t-\timg.png\0";
        let n = parse_numstat_z(&num);
        assert_eq!(n[0], ("src/a.rs".into(), Some(3), Some(1)));
        assert_eq!(n[1], ("new.txt".into(), Some(2), Some(0)));
        assert_eq!(n[2], ("img.png".into(), None, None));
    }

    #[test]
    fn porcelain_parse() {
        let s = " M src/a.rs\0R  new.txt\0old.txt\0?? tmp/\0UU c.txt\0A  added.rs\0";
        let v = parse_porcelain_v1_z(s);
        let k: Vec<(&str, &str)> = v.iter().map(|f| (f.status.as_str(), f.path.as_str())).collect();
        assert_eq!(k, vec![("M", "src/a.rs"), ("R", "new.txt"), ("?", "tmp/"), ("U", "c.txt"), ("A", "added.rs")]);
        assert_eq!(v[1].old_path.as_deref(), Some("old.txt"));
    }

    #[test]
    fn rev_validation() {
        assert!(valid_rev("abc123"));
        assert!(!valid_rev("--all"));
        assert!(!valid_rev("HEAD"));
        assert!(!valid_rev("ab"));
    }

    #[test]
    fn history_integration() {
        if git_version().is_none() {
            return;
        }
        let t = tempfile::tempdir().unwrap();
        let d = t.path();
        let run = |args: &[&str]| {
            let o = git(d, args).unwrap();
            assert!(o.status.success(), "{:?}: {}", args, String::from_utf8_lossy(&o.stderr));
        };
        // 空仓库
        run(&["init", "-b", "main"]);
        assert!(git_log(d, 0, 10).unwrap().commits.is_empty());
        let commit = |msg: &str| run(&["-c", "user.email=t@e", "-c", "user.name=t", "commit", "-q", "-m", msg]);
        std::fs::write(d.join("a.txt"), "1\n").unwrap();
        run(&["add", "."]);
        commit("第一次");
        run(&["checkout", "-q", "-b", "dev"]);
        std::fs::write(d.join("b.txt"), "x\ny\n").unwrap();
        run(&["add", "."]);
        commit("dev 提交");
        run(&["checkout", "-q", "main"]);
        std::fs::write(d.join("a.txt"), "2\n").unwrap();
        run(&["add", "."]);
        commit("main 提交");
        run(&["-c", "user.email=t@e", "-c", "user.name=t", "merge", "-q", "--no-ff", "dev", "-m", "合并 dev"]);
        run(&["tag", "v1"]);
        std::fs::rename(d.join("b.txt"), d.join("c.txt")).unwrap();

        let log = git_log(d, 0, 10).unwrap();
        assert_eq!(log.commits.len(), 4);
        assert!(!log.has_more);
        let top = &log.commits[0];
        assert_eq!(top.subject, "合并 dev");
        assert_eq!(top.parents.len(), 2);
        assert!(top.refs.iter().any(|r| r.kind == "head" && r.name == "main"));
        assert!(top.refs.iter().any(|r| r.kind == "tag" && r.name == "v1"));
        assert_eq!(log.head.as_deref(), Some(top.hash.as_str()));
        // 拓扑顺序：根提交在最后
        assert!(log.commits[3].parents.is_empty());

        let page = git_log(d, 1, 2).unwrap();
        assert_eq!(page.commits.len(), 2);
        assert!(page.has_more);

        let dev = log.commits.iter().find(|c| c.subject == "dev 提交").unwrap();
        let det = commit_detail(d, &dev.hash).unwrap();
        assert_eq!(det.files, vec![FileChange { status: "A".into(), path: "b.txt".into(), old_path: None, additions: Some(2), deletions: Some(0) }]);
        let root = commit_detail(d, &log.commits[3].hash).unwrap();
        assert_eq!(root.files[0].path, "a.txt");
        assert!(commit_detail(d, "--help").is_err());

        let wc = working_changes(d).unwrap();
        assert!(wc.iter().any(|f| f.path == "b.txt" && f.status == "D"));
        assert!(wc.iter().any(|f| f.path == "c.txt" && f.status == "?"));
    }

    #[test]
    fn status_parse() {
        let out = "# branch.oid abc\n# branch.head main\n# branch.upstream origin/main\n# branch.ab +1 -2\n1 .M N... 100644 100644 100644 a b src/a.rs\n2 R. N... 100644 100644 100644 a b R100 new\told\nu UU N... 1 2 3 4 a b c x\n? new.txt\n";
        let s = parse_status_v2(out);
        assert_eq!(s.branch.as_deref(), Some("main"));
        assert_eq!(s.upstream.as_deref(), Some("origin/main"));
        assert_eq!((s.ahead, s.behind, s.changes, s.untracked), (1, 2, 4, 1));
        let d = parse_status_v2("# branch.oid abc\n# branch.head (detached)\n");
        assert!(d.detached);
        assert_eq!(d.branch, None);
    }

    #[test]
    fn remote_parse() {
        assert_eq!(parse_remote("https://github.com/owner/repo.git"), Some(("github.com".into(), "owner".into())));
        assert_eq!(parse_remote("git@github.com:owner/repo.git"), Some(("github.com".into(), "owner".into())));
        assert_eq!(
            parse_remote("ssh://git@gitlab.example.com:2222/group/sub/repo.git"),
            Some(("gitlab.example.com".into(), "group/sub".into()))
        );
        assert_eq!(parse_remote("https://user:tok@GitHub.com/o/r"), Some(("github.com".into(), "o".into())));
        assert_eq!(parse_remote(r"D:\repos\bare.git"), None);
        assert_eq!(parse_remote("https://github.com/onlyone"), None);
    }

    #[test]
    fn remote_sanitize() {
        assert_eq!(sanitize_remote("https://user:token@github.com/o/r.git"), "https://github.com/o/r.git");
        assert_eq!(sanitize_remote("git@github.com:o/r.git"), "git@github.com:o/r.git");
        assert_eq!(sanitize_remote("ssh://git@host/o/r"), "ssh://git@host/o/r");
    }

    #[test]
    fn commit_parse() {
        let c = parse_commit("abc\0修复问题\02026-01-01T00:00:00+08:00\n").unwrap();
        assert_eq!(c.subject, "修复问题");
        assert_eq!(parse_commit(""), None);
    }

    #[test]
    fn real_repo_integration() {
        if git_version().is_none() {
            return;
        }
        let t = tempfile::tempdir().unwrap();
        let d = t.path();
        let run = |args: &[&str]| {
            let o = git(d, args).unwrap();
            assert!(o.status.success(), "{:?}: {}", args, String::from_utf8_lossy(&o.stderr));
        };
        run(&["init", "-b", "main"]);
        run(&["config", "user.email", "t@example.com"]);
        run(&["config", "user.name", "t"]);
        std::fs::write(d.join("a.txt"), "1").unwrap();
        run(&["add", "."]);
        run(&["commit", "-m", "初始提交"]);
        run(&["remote", "add", "origin", "https://github.com/me/demo.git"]);
        std::fs::write(d.join("a.txt"), "2").unwrap();
        std::fs::write(d.join("b.txt"), "x").unwrap();
        let info = git_info(d);
        assert!(info.is_repo);
        assert_eq!(info.branch.as_deref(), Some("main"));
        assert_eq!(info.changes, 2);
        assert_eq!(info.last_commit.unwrap().subject, "初始提交");
        assert_eq!(info.owner.as_deref(), Some("me"));

        let plain = tempfile::tempdir().unwrap();
        let ni = git_info(plain.path());
        assert!(!ni.is_repo);
    }
}
