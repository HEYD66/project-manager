//! 内置编辑器的文件读写：只允许项目目录内的文件；识别 UTF-8（含 BOM）和 GBK；
//! 保存时保持原编码，写入采用“临时文件 + 替换”，并检查文件是否在外部被改过。

use std::io::Write;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::fsbrowse;
use crate::util::mtime_string;

/// 超过这个大小的文件不在编辑器里打开
pub const MAX_EDIT: u64 = 5 * 1024 * 1024;

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct OpenedFile {
    pub rel_path: String,
    pub content: String,
    /// utf-8 / utf-8-bom / gbk
    pub encoding: String,
    /// 文件主要使用的换行符：crlf / lf
    pub eol: String,
    pub size: u64,
    pub modified: Option<String>,
    pub readonly: bool,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct SaveResult {
    pub modified: Option<String>,
    pub size: u64,
    pub encoding: String,
}

#[derive(Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct SaveRequest {
    pub rel_path: String,
    pub content: String,
    pub encoding: String,
    /// 打开时的修改时间；和磁盘上的不一致说明文件被别的程序改过
    pub expected_modified: Option<String>,
    /// 用户确认覆盖外部修改
    #[serde(default)]
    pub force: bool,
}

fn looks_binary(bytes: &[u8]) -> bool {
    bytes.iter().take(8192).any(|b| *b == 0)
}

/// 识别编码并解码。返回 (文本, 编码名)。
pub fn decode(bytes: &[u8]) -> Result<(String, &'static str), String> {
    if looks_binary(bytes) {
        return Err("BINARY".into());
    }
    if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        return String::from_utf8(rest.to_vec()).map(|s| (s, "utf-8-bom")).map_err(|_| "BINARY".into());
    }
    if let Ok(s) = std::str::from_utf8(bytes) {
        return Ok((s.to_string(), "utf-8"));
    }
    let (s, _, had_errors) = encoding_rs::GBK.decode(bytes);
    if had_errors {
        return Err("BINARY".into());
    }
    Ok((s.into_owned(), "gbk"))
}

/// 按指定编码编码文本。GBK 里没有的字符会报错，而不是悄悄替换掉。
pub fn encode(text: &str, encoding: &str) -> Result<Vec<u8>, String> {
    match encoding {
        "utf-8" => Ok(text.as_bytes().to_vec()),
        "utf-8-bom" => {
            let mut v = vec![0xEF, 0xBB, 0xBF];
            v.extend_from_slice(text.as_bytes());
            Ok(v)
        }
        "gbk" => {
            let (b, _, had_errors) = encoding_rs::GBK.encode(text);
            if had_errors {
                let bad: String = text
                    .chars()
                    .filter(|c| {
                        let mut buf = [0u8; 4];
                        encoding_rs::GBK.encode(c.encode_utf8(&mut buf)).2
                    })
                    .take(5)
                    .collect();
                return Err(format!("GBK_UNMAPPABLE:{bad}"));
            }
            Ok(b.into_owned())
        }
        other => Err(format!("不支持的编码：{other}")),
    }
}

fn detect_eol(s: &str) -> &'static str {
    let crlf = s.matches("\r\n").count();
    let lf = s.matches('\n').count() - crlf;
    if crlf > 0 && crlf >= lf {
        "crlf"
    } else {
        "lf"
    }
}

pub fn read(root: &Path, rel: &str) -> Result<OpenedFile, String> {
    let p = fsbrowse::resolve(root, rel)?;
    let meta = std::fs::metadata(&p).map_err(|e| format!("无法读取：{e}"))?;
    if !meta.is_file() {
        return Err("不是文件".into());
    }
    if image_mime(rel).is_some() {
        return Err("IMAGE".into());
    }
    // 先看开头是不是二进制，再看大小：大的二进制文件应该提示“不是文本文件”，而不是“太大”
    if meta.len() > MAX_EDIT {
        let mut head = vec![0u8; 8192];
        let n = std::fs::File::open(&p).and_then(|mut f| std::io::Read::read(&mut f, &mut head)).unwrap_or(0);
        if looks_binary(&head[..n]) {
            return Err("BINARY".into());
        }
        return Err(format!("TOO_LARGE:{}", meta.len()));
    }
    let bytes = std::fs::read(&p).map_err(|e| format!("读取失败：{e}"))?;
    let (content, encoding) = decode(&bytes)?;
    Ok(OpenedFile {
        rel_path: rel.trim_matches(['/', '\\']).replace('\\', "/"),
        eol: detect_eol(&content).into(),
        content,
        encoding: encoding.into(),
        size: meta.len(),
        modified: mtime_string(&meta),
        readonly: meta.permissions().readonly(),
    })
}

pub fn save(root: &Path, req: &SaveRequest) -> Result<SaveResult, String> {
    let p = fsbrowse::resolve(root, &req.rel_path)?;
    let meta = std::fs::metadata(&p).map_err(|e| format!("文件已不存在：{e}"))?;
    if !req.force && req.expected_modified.is_some() && mtime_string(&meta) != req.expected_modified {
        return Err("CONFLICT".into());
    }
    if meta.permissions().readonly() {
        return Err("文件是只读的，无法保存".into());
    }
    let bytes = encode(&req.content, &req.encoding)?;
    // 先写到同目录的临时文件，再替换原文件，避免写到一半断电留下损坏的文件
    let dir = p.parent().ok_or("路径无效")?;
    let name = p.file_name().ok_or("路径无效")?.to_string_lossy();
    let tmp = dir.join(format!(".{name}.pm-save-{}", std::process::id()));
    {
        let mut f = std::fs::File::create(&tmp).map_err(|e| format!("保存失败：{e}"))?;
        f.write_all(&bytes).map_err(|e| format!("保存失败：{e}"))?;
        f.sync_all().map_err(|e| format!("保存失败：{e}"))?;
    }
    if let Err(e) = std::fs::rename(&tmp, &p) {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("保存失败（文件可能被其他程序占用）：{e}"));
    }
    let m = std::fs::metadata(&p).map_err(|e| e.to_string())?;
    Ok(SaveResult { modified: mtime_string(&m), size: m.len(), encoding: req.encoding.clone() })
}

// ---------------------------------------------------------------- 图片预览

/// 图片预览的大小上限
pub const MAX_IMAGE: u64 = 50 * 1024 * 1024;

/// 按扩展名判断能在 WebView 里直接显示的图片格式
pub fn image_mime(rel: &str) -> Option<&'static str> {
    let ext = rel.rsplit('.').next()?.to_lowercase();
    if !rel.contains('.') {
        return None;
    }
    Some(match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" | "jfif" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "bmp" => "image/bmp",
        "ico" => "image/x-icon",
        "svg" => "image/svg+xml",
        "avif" => "image/avif",
        _ => return None,
    })
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ImageData {
    pub mime: String,
    /// base64 编码的文件内容
    pub data: String,
    pub size: u64,
    pub modified: Option<String>,
}

pub fn read_image(root: &Path, rel: &str) -> Result<ImageData, String> {
    use base64::Engine;
    let mime = image_mime(rel).ok_or("不是支持预览的图片格式")?;
    let p = fsbrowse::resolve(root, rel)?;
    let meta = std::fs::metadata(&p).map_err(|e| format!("无法读取：{e}"))?;
    if meta.len() > MAX_IMAGE {
        return Err(format!("TOO_LARGE:{}", meta.len()));
    }
    let bytes = std::fs::read(&p).map_err(|e| format!("读取失败：{e}"))?;
    Ok(ImageData {
        mime: mime.into(),
        data: base64::engine::general_purpose::STANDARD.encode(&bytes),
        size: meta.len(),
        modified: mtime_string(&meta),
    })
}

/// 在项目内新建一个空文件（父目录必须已存在）。
pub fn create(root: &Path, dir_rel: &str, name: &str) -> Result<String, String> {
    let name = name.trim();
    if name.is_empty() || name.contains(['<', '>', ':', '"', '/', '\\', '|', '?', '*']) || name == "." || name == ".." {
        return Err("文件名不能为空，也不能包含 < > : \" / \\ | ? *".into());
    }
    let dir = fsbrowse::resolve(root, dir_rel)?;
    if !dir.is_dir() {
        return Err("目录不存在".into());
    }
    let p = dir.join(name);
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&p)
        .map_err(|e| if e.kind() == std::io::ErrorKind::AlreadyExists { format!("{name} 已存在") } else { format!("创建失败：{e}") })?;
    let rel = dir_rel.trim_matches(['/', '\\']).replace('\\', "/");
    Ok(if rel.is_empty() { name.to_string() } else { format!("{rel}/{name}") })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn encodings_roundtrip() {
        let (s, e) = decode("中文 abc\r\n".as_bytes()).unwrap();
        assert_eq!((s.as_str(), e), ("中文 abc\r\n", "utf-8"));
        let bom = [&[0xEF, 0xBB, 0xBF][..], "x".as_bytes()].concat();
        assert_eq!(decode(&bom).unwrap(), ("x".to_string(), "utf-8-bom"));
        let gbk = encoding_rs::GBK.encode("你好，世界").0.into_owned();
        assert_eq!(decode(&gbk).unwrap(), ("你好，世界".to_string(), "gbk"));
        assert_eq!(encode("你好，世界", "gbk").unwrap(), gbk);
        assert_eq!(encode("x", "utf-8-bom").unwrap(), bom);
        assert!(encode("emoji 😀", "gbk").unwrap_err().starts_with("GBK_UNMAPPABLE:😀"));
        assert_eq!(decode(&[0x00, 0x01, 0x02]).unwrap_err(), "BINARY");
        assert_eq!(detect_eol("a\r\nb\r\n"), "crlf");
        assert_eq!(detect_eol("a\nb"), "lf");
    }

    #[test]
    fn read_save_conflict_and_escape() {
        let t = tempfile::tempdir().unwrap();
        let root = t.path().join("p");
        fs::create_dir_all(root.join("src")).unwrap();
        fs::write(root.join("src/a.txt"), "hello").unwrap();
        fs::write(t.path().join("secret.txt"), "s").unwrap();

        let f = read(&root, "src/a.txt").unwrap();
        assert_eq!((f.content.as_str(), f.encoding.as_str()), ("hello", "utf-8"));
        assert!(read(&root, "../secret.txt").is_err());

        let req = SaveRequest { rel_path: "src/a.txt".into(), content: "改过".into(), encoding: "utf-8".into(), expected_modified: f.modified.clone(), force: false };
        let r = save(&root, &req).unwrap();
        assert_eq!(fs::read_to_string(root.join("src/a.txt")).unwrap(), "改过");
        assert_eq!(r.size, "改过".len() as u64);
        // 目录里没有留下临时文件
        assert_eq!(fs::read_dir(root.join("src")).unwrap().count(), 1);

        // 外部修改后，用旧的修改时间保存会提示冲突；force 可以覆盖
        std::thread::sleep(std::time::Duration::from_millis(1100));
        fs::write(root.join("src/a.txt"), "外部改动").unwrap();
        let stale = SaveRequest { expected_modified: r.modified.clone(), ..req.clone() };
        assert_eq!(save(&root, &stale).unwrap_err(), "CONFLICT");
        save(&root, &SaveRequest { force: true, ..stale }).unwrap();
        assert_eq!(fs::read_to_string(root.join("src/a.txt")).unwrap(), "改过");

        assert!(save(&root, &SaveRequest { rel_path: "../secret.txt".into(), ..req }).is_err());
        assert_eq!(fs::read_to_string(t.path().join("secret.txt")).unwrap(), "s");
    }

    #[test]
    fn rejects_binary_and_large() {
        let t = tempfile::tempdir().unwrap();
        fs::write(t.path().join("a.bin"), [0u8, 1, 2, 3]).unwrap();
        assert_eq!(read(t.path(), "a.bin").unwrap_err(), "BINARY");
        // 超过 5 MB 的文本文件：提示太大
        fs::write(t.path().join("big.log"), "日志一行\n".repeat((MAX_EDIT / 10) as usize)).unwrap();
        assert!(read(t.path(), "big.log").unwrap_err().starts_with("TOO_LARGE:"));
    }

    #[test]
    fn images_and_large_binaries() {
        let t = tempfile::tempdir().unwrap();
        let png = [0x89u8, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0];
        fs::write(t.path().join("a.PNG"), png).unwrap();
        assert_eq!(read(t.path(), "a.PNG").unwrap_err(), "IMAGE");
        let img = read_image(t.path(), "a.PNG").unwrap();
        assert_eq!((img.mime.as_str(), img.size), ("image/png", 10));
        use base64::Engine;
        assert_eq!(base64::engine::general_purpose::STANDARD.decode(img.data).unwrap(), png);
        assert!(read_image(t.path(), "../x.png").is_err());
        assert_eq!(image_mime("logo.svg"), Some("image/svg+xml"));
        assert_eq!(image_mime("png"), None);
        assert_eq!(image_mime("a.txt"), None);
        // 超过 5 MB 的二进制文件：提示“不是文本”，而不是“太大”
        let mut big = vec![0u8; (MAX_EDIT + 10) as usize];
        big[0] = 1;
        fs::write(t.path().join("app.exe"), &big).unwrap();
        assert_eq!(read(t.path(), "app.exe").unwrap_err(), "BINARY");
    }

    #[test]
    fn create_file() {
        let t = tempfile::tempdir().unwrap();
        fs::create_dir(t.path().join("src")).unwrap();
        assert_eq!(create(t.path(), "src", "new.md").unwrap(), "src/new.md");
        assert!(t.path().join("src/new.md").is_file());
        assert!(create(t.path(), "src", "new.md").unwrap_err().contains("已存在"));
        assert!(create(t.path(), "", "a/b").is_err());
        assert!(create(t.path(), "..", "x.txt").is_err());
    }
}
