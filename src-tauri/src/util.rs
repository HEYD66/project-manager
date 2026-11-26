//! 通用工具：时间、路径规范化、长路径、子进程标志。

use std::path::{Component, Path, PathBuf};

/// 创建子进程时不弹出控制台窗口。
pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;
/// 为控制台程序（终端）创建新的控制台窗口。
pub const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;

pub fn now() -> String {
    chrono::Local::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, false)
}

/// 把用户输入的路径规范化为磁盘上真实存在的绝对路径（去掉末尾斜杠、统一大小写、去掉 `\\?\` 前缀）。
pub fn normalize_existing_dir(input: &str) -> Result<PathBuf, String> {
    let trimmed = input.trim().trim_matches('"');
    if trimmed.is_empty() {
        return Err("路径为空".into());
    }
    let p = Path::new(trimmed);
    if !p.is_absolute() {
        return Err(format!("必须是绝对路径：{trimmed}"));
    }
    let canon = dunce::canonicalize(p).map_err(|e| format!("路径不存在或无法访问：{trimmed}（{e}）"))?;
    if !canon.is_dir() {
        return Err(format!("不是文件夹：{}", canon.display()));
    }
    Ok(canon)
}

/// 规范化一个“可能还不存在”的绝对路径：只做词法处理（去掉 `.`、处理 `..`、去掉末尾分隔符）。
pub fn normalize_lexical(input: &str) -> Result<PathBuf, String> {
    let trimmed = input.trim().trim_matches('"');
    let p = Path::new(trimmed);
    if !p.is_absolute() {
        return Err(format!("必须是绝对路径：{trimmed}"));
    }
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    return Err("路径非法".into());
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    Ok(dunce::simplified(&out).to_path_buf())
}

/// 给绝对路径加上 `\\?\` 前缀，以支持超过 260 个字符的路径。
pub fn long_path(p: &Path) -> PathBuf {
    let s = p.to_string_lossy();
    if s.starts_with(r"\\?\") || !p.is_absolute() {
        return p.to_path_buf();
    }
    if let Some(rest) = s.strip_prefix(r"\\") {
        PathBuf::from(format!(r"\\?\UNC\{rest}"))
    } else {
        PathBuf::from(format!(r"\\?\{s}"))
    }
}

/// 去掉 `\\?\` 前缀，用于显示和存储。
pub fn display_path(p: &Path) -> String {
    dunce::simplified(p).to_string_lossy().into_owned()
}

/// 不区分大小写地判断 `child` 是否等于或位于 `parent` 之下（按路径组件比较）。
pub fn is_within(child: &Path, parent: &Path) -> bool {
    let c: Vec<String> = dunce::simplified(child)
        .components()
        .map(|x| x.as_os_str().to_string_lossy().to_lowercase())
        .collect();
    let p: Vec<String> = dunce::simplified(parent)
        .components()
        .map(|x| x.as_os_str().to_string_lossy().to_lowercase())
        .collect();
    c.len() >= p.len() && c[..p.len()] == p[..]
}

/// 简单通配符匹配（只支持 `*`），不区分大小写。
pub fn wildcard_match(pattern: &str, name: &str) -> bool {
    let p: Vec<char> = pattern.to_lowercase().chars().collect();
    let n: Vec<char> = name.to_lowercase().chars().collect();
    let (mut pi, mut ni) = (0usize, 0usize);
    let (mut star, mut mark) = (None::<usize>, 0usize);
    while ni < n.len() {
        if pi < p.len() && (p[pi] == n[ni]) {
            pi += 1;
            ni += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            pi += 1;
            mark = ni;
        } else if let Some(s) = star {
            pi = s + 1;
            mark += 1;
            ni = mark;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

/// 文件或目录的修改时间（RFC3339）。
pub fn mtime_string(meta: &std::fs::Metadata) -> Option<String> {
    let t = meta.modified().ok()?;
    let dt: chrono::DateTime<chrono::Local> = t.into();
    Some(dt.to_rfc3339_opts(chrono::SecondsFormat::Secs, false))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wildcard() {
        assert!(wildcard_match("*.sln", "App.SLN"));
        assert!(wildcard_match("Program Files*", "Program Files (x86)"));
        assert!(!wildcard_match("*.sln", "app.slnx"));
        assert!(wildcard_match("node_modules", "Node_Modules"));
    }

    #[test]
    fn within() {
        assert!(is_within(Path::new(r"D:\A\b\c"), Path::new(r"d:\a\B")));
        assert!(!is_within(Path::new(r"D:\A\bc"), Path::new(r"D:\A\b")));
        assert!(is_within(Path::new(r"D:\A"), Path::new(r"D:\A")));
    }

    #[test]
    fn lexical() {
        assert_eq!(normalize_lexical(r"D:\a\.\b\..\c\").unwrap(), PathBuf::from(r"D:\a\c"));
        assert!(normalize_lexical("relative").is_err());
    }

    #[test]
    fn long_prefix() {
        assert_eq!(long_path(Path::new(r"D:\x")), PathBuf::from(r"\\?\D:\x"));
        assert_eq!(long_path(Path::new(r"\\srv\share\x")), PathBuf::from(r"\\?\UNC\srv\share\x"));
        assert_eq!(display_path(Path::new(r"\\?\D:\x")), r"D:\x");
    }
}
