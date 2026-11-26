//! 程序内文件浏览：只允许访问项目根目录以下的路径。

use std::os::windows::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};

use serde::Serialize;

use crate::util::{is_within, mtime_string};

pub const MAX_ENTRIES: usize = 2000;
const FILE_ATTRIBUTE_HIDDEN: u32 = 0x2;

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub name: String,
    /// 相对项目根目录的路径，用 `/` 分隔。
    pub rel_path: String,
    pub is_dir: bool,
    pub is_link: bool,
    pub size: u64,
    pub modified: Option<String>,
    pub hidden: bool,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Listing {
    pub rel_path: String,
    pub entries: Vec<Entry>,
    pub total: usize,
    /// 因数量上限没有返回的条目数。
    pub omitted: usize,
    pub hidden_count: usize,
}

/// 把相对路径解析到项目根目录下，并确认结果没有跳出根目录。
pub fn resolve(root: &Path, rel: &str) -> Result<PathBuf, String> {
    let rel = rel.trim().replace('/', "\\");
    let rel_path = Path::new(&rel);
    for c in rel_path.components() {
        match c {
            Component::Normal(_) | Component::CurDir => {}
            _ => return Err("不允许访问项目目录以外的路径".into()),
        }
    }
    let joined = root.join(rel_path);
    let canon_root = dunce::canonicalize(root).map_err(|e| format!("项目目录无法访问：{e}"))?;
    let canon = dunce::canonicalize(&joined).map_err(|e| format!("路径不存在：{e}"))?;
    if !is_within(&canon, &canon_root) {
        return Err("不允许访问项目目录以外的路径".into());
    }
    Ok(joined)
}

fn is_hidden(name: &str, meta: &std::fs::Metadata) -> bool {
    name.starts_with('.') || meta.file_attributes() & FILE_ATTRIBUTE_HIDDEN != 0
}

pub fn list_dir(root: &Path, rel: &str, show_hidden: bool, limit: usize) -> Result<Listing, String> {
    let dir = resolve(root, rel)?;
    if !dir.is_dir() {
        return Err("不是文件夹".into());
    }
    let rel_norm = rel.trim().trim_matches(['/', '\\']).replace('\\', "/");
    let mut entries = vec![];
    let mut hidden_count = 0;
    let rd = std::fs::read_dir(&dir).map_err(|e| format!("无法读取文件夹：{e}"))?;
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let Ok(meta) = e.metadata() else { continue };
        let hidden = is_hidden(&name, &meta);
        if hidden {
            hidden_count += 1;
            if !show_hidden {
                continue;
            }
        }
        let ft = meta.file_type();
        let is_link = ft.is_symlink();
        // 链接（包括 junction）指向目录时也当作目录显示
        let is_dir = ft.is_dir() || (is_link && e.path().is_dir());
        entries.push(Entry {
            rel_path: if rel_norm.is_empty() { name.clone() } else { format!("{rel_norm}/{name}") },
            name,
            is_dir,
            is_link,
            size: if is_dir { 0 } else { meta.len() },
            modified: mtime_string(&meta),
            hidden,
        });
    }
    entries.sort_by(|a, b| b.is_dir.cmp(&a.is_dir).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    let total = entries.len();
    let omitted = total.saturating_sub(limit);
    entries.truncate(limit);
    Ok(Listing { rel_path: rel_norm, entries, total, omitted, hidden_count })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn rejects_escape() {
        let t = tempfile::tempdir().unwrap();
        let root = t.path().join("proj");
        fs::create_dir_all(root.join("src")).unwrap();
        fs::create_dir_all(t.path().join("secret")).unwrap();
        assert!(resolve(&root, "src").is_ok());
        assert!(resolve(&root, "..").is_err());
        assert!(resolve(&root, "src/../../secret").is_err());
        assert!(resolve(&root, r"C:\Windows").is_err());
        assert!(resolve(&root, r"\Windows").is_err());
        // 指向外部的 junction 也不能进入
        junction::create(t.path().join("secret"), root.join("link")).unwrap();
        assert!(resolve(&root, "link").is_err());
    }

    #[test]
    fn sorts_and_truncates() {
        let t = tempfile::tempdir().unwrap();
        let r = t.path();
        fs::write(r.join("b.txt"), "1").unwrap();
        fs::write(r.join("A.txt"), "22").unwrap();
        fs::write(r.join(".env"), "").unwrap();
        fs::create_dir(r.join("zdir")).unwrap();
        let l = list_dir(r, "", false, 2000).unwrap();
        let names: Vec<_> = l.entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, vec!["zdir", "A.txt", "b.txt"]);
        assert_eq!(l.hidden_count, 1);
        assert_eq!(l.entries[1].size, 2);
        let l2 = list_dir(r, "", true, 2).unwrap();
        assert_eq!(l2.total, 4);
        assert_eq!(l2.omitted, 2);
        assert_eq!(l2.entries.len(), 2);
    }

    #[test]
    fn nested_rel_path() {
        let t = tempfile::tempdir().unwrap();
        fs::create_dir_all(t.path().join("src/sub")).unwrap();
        fs::write(t.path().join("src/sub/x.md"), "").unwrap();
        let l = list_dir(t.path(), "src/sub", false, 10).unwrap();
        assert_eq!(l.entries[0].rel_path, "src/sub/x.md");
    }
}
