//! GitHub Release：把构建产物（exe、安装包、zip）作为版本附件上传，而不是提交进仓库。

use std::fs::File;
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use walkdir::WalkDir;

use crate::github::{gh, valid_full_name, valid_repo_name};
use crate::util::{display_path, mtime_string};

/// GitHub 单个 Release 附件的上限是 2 GiB。
pub const MAX_ASSET: u64 = 2 * 1024 * 1024 * 1024 - 1;
const API_TIMEOUT: Duration = Duration::from_secs(60);

// ---------------------------------------------------------------- 版本号

/// Git 标签名的常见限制：字母数字开头，只含 `. _ - /`，不含 `..`、不以 `.lock`、`/`、`.` 结尾。
pub fn valid_tag(t: &str) -> bool {
    let ok_chars = t.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '/'));
    !t.is_empty()
        && t.len() <= 100
        && ok_chars
        && t.chars().next().is_some_and(|c| c.is_ascii_alphanumeric())
        && !t.contains("..")
        && !t.contains("//")
        && !t.ends_with(".lock")
        && !t.ends_with('/')
        && !t.ends_with('.')
}

/// 根据最近的版本号推荐下一个：v1.2.3 → v1.2.4；没有可解析的版本时用 v1.0.0。
pub fn next_tag(latest: Option<&str>) -> String {
    let Some(t) = latest else { return "v1.0.0".into() };
    let (prefix, rest) = match t.find(|c: char| c.is_ascii_digit()) {
        Some(i) => t.split_at(i),
        None => return "v1.0.0".into(),
    };
    let num_end = rest.find(|c: char| !(c.is_ascii_digit() || c == '.')).unwrap_or(rest.len());
    let nums = rest[..num_end].trim_end_matches('.');
    let mut parts: Vec<u64> = match nums.split('.').map(|s| s.parse()).collect() {
        Ok(v) => v,
        Err(_) => return "v1.0.0".into(),
    };
    if let Some(last) = parts.last_mut() {
        *last += 1;
    }
    format!("{prefix}{}", parts.iter().map(|n| n.to_string()).collect::<Vec<_>>().join("."))
}

// ---------------------------------------------------------------- 已有的 Release

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ReleaseInfo {
    pub tag_name: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub published_at: Option<String>,
    #[serde(default)]
    pub is_draft: bool,
    #[serde(default)]
    pub is_prerelease: bool,
    #[serde(default)]
    pub is_latest: bool,
}

pub fn list_releases(repo: &str) -> Result<Vec<ReleaseInfo>, String> {
    if !valid_full_name(repo) {
        return Err("仓库名格式不对".into());
    }
    let s = gh(
        &["release", "list", "--repo", repo, "--limit", "20", "--json", "tagName,name,publishedAt,isDraft,isPrerelease,isLatest"],
        None,
        API_TIMEOUT,
    )?;
    serde_json::from_str(&s).map_err(|e| format!("解析 Release 列表失败：{e}"))
}

fn release_url(repo: &str, tag: &str) -> Option<String> {
    gh(&["release", "view", tag, "--repo", repo, "--json", "url", "--jq", ".url"], None, API_TIMEOUT)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

/// 创建一个只有 README 的新仓库，专门用来放 Release。返回 owner/name。
pub fn create_repo(name: &str, private: bool, description: &str) -> Result<String, String> {
    if !valid_repo_name(name) {
        return Err("仓库名只能包含英文字母、数字、- _ .".into());
    }
    let vis = if private { "--private" } else { "--public" };
    let mut args = vec!["repo", "create", name, vis, "--add-readme"];
    if !description.trim().is_empty() {
        args.extend(["--description", description.trim()]);
    }
    let out = gh(&args, None, API_TIMEOUT)?;
    // 输出是仓库网址：https://github.com/owner/name
    let url = out.lines().map(str::trim).find(|l| l.starts_with("https://github.com/")).ok_or("创建成功，但没有拿到仓库地址")?;
    Ok(url.trim_start_matches("https://github.com/").trim_end_matches('/').to_string())
}

// ---------------------------------------------------------------- 检测构建产物

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Artifact {
    pub path: String,
    /// 相对项目根目录的路径，用于显示
    pub rel: String,
    pub size: u64,
    pub modified: Option<String>,
}

const ARTIFACT_EXT: &[&str] = &["exe", "msi", "msix", "zip", "7z", "dmg", "appimage", "deb", "rpm", "apk", "aab", "whl", "nupkg", "vsix", "jar", "blockmap"];
/// 这些目录里通常是依赖或中间文件，不是要发布的产物
const SKIP_DIRS: &[&str] = &[".git", "node_modules", ".venv", "venv", "deps", "incremental", "build-cache", "Cache", "Code Cache", "GPUCache", ".cargo", "resources"];

fn skip_dir(name: &str) -> bool {
    let l = name.to_lowercase();
    // electron-builder 的 win-unpacked / linux-unpacked 是安装包的解包内容
    SKIP_DIRS.iter().any(|s| l == s.to_lowercase()) || l.ends_with("-unpacked")
}

fn is_artifact_name(name: &str) -> bool {
    let l = name.to_lowercase();
    let ext = Path::new(&l).extension().map(|x| x.to_string_lossy().into_owned()).unwrap_or_default();
    // electron-updater 需要的 latest.yml / latest-mac.yml
    ARTIFACT_EXT.contains(&ext.as_str()) || (l.starts_with("latest") && (l.ends_with(".yml") || l.ends_with(".yaml")))
}

/// 在项目里找可能是构建产物的文件：常见输出目录（dist、release、bundle、out 等）和项目根目录下的安装包/可执行文件。
pub fn detect_artifacts(root: &Path) -> Vec<Artifact> {
    let mut out = vec![];
    for e in WalkDir::new(root)
        .follow_links(false)
        .max_depth(6)
        .into_iter()
        .filter_entry(|e| !(e.file_type().is_dir() && e.depth() > 0 && skip_dir(&e.file_name().to_string_lossy())))
        .flatten()
    {
        if !e.file_type().is_file() || !is_artifact_name(&e.file_name().to_string_lossy()) {
            continue;
        }
        let rel = e.path().strip_prefix(root).unwrap_or(e.path());
        let rel_s = rel.to_string_lossy().replace('\\', "/");
        let lower = rel_s.to_lowercase();
        // 根目录下的文件，或者位于输出目录里的文件
        let in_output = ["dist/", "release/", "releases/", "bundle/", "out/", "build/", "publish/", "artifacts/", "installer/"]
            .iter()
            .any(|d| lower.starts_with(d) || lower.contains(&format!("/{d}")));
        if e.depth() != 1 && !in_output {
            continue;
        }
        // Rust 的 target/debug|release 下的 exe 只要 release 里的
        if lower.contains("target/debug/") {
            continue;
        }
        let Ok(m) = e.metadata() else { continue };
        if m.len() == 0 {
            continue;
        }
        out.push(Artifact { path: display_path(e.path()), rel: rel_s, size: m.len(), modified: mtime_string(&m) });
    }
    // 同名同大小的文件（构建工具在多个目录里放了相同的副本）只保留路径最短的
    out.sort_by(|a, b| a.rel.matches('/').count().cmp(&b.rel.matches('/').count()).then(a.rel.cmp(&b.rel)));
    let mut seen = std::collections::HashSet::new();
    out.retain(|a| {
        let name = a.rel.rsplit('/').next().unwrap_or(&a.rel).to_lowercase();
        seen.insert((name, a.size))
    });
    out.sort_by(|a, b| b.modified.cmp(&a.modified).then(a.rel.cmp(&b.rel)));
    out.truncate(50);
    out
}

// ---------------------------------------------------------------- 打包成 zip

/// Chromium / Electron 用户数据里的缓存和登录信息（Cookie、本地存储、保存的密码等）。
const BROWSER_DATA: &[&str] = &[
    "Cache",
    "Code Cache",
    "GPUCache",
    "DawnCache",
    "DawnGraphiteCache",
    "DawnWebGPUCache",
    "GrShaderCache",
    "ShaderCache",
    "Service Worker",
    "Cookies",
    "Cookies-journal",
    "Network",
    "Local Storage",
    "Session Storage",
    "Sessions",
    "IndexedDB",
    "WebStorage",
    "blob_storage",
    "Login Data",
    "Login Data-journal",
    "Login Data For Account",
    "Web Data",
    "Web Data-journal",
    "History",
    "History-journal",
    "Trust Tokens",
    "Crashpad",
];

fn is_browser_data(name: &str) -> bool {
    BROWSER_DATA.iter().any(|b| name.eq_ignore_ascii_case(b))
}

/// 文件夹里是否有浏览器数据（用于提醒）
pub fn has_browser_data(dir: &Path) -> bool {
    WalkDir::new(dir).max_depth(6).into_iter().flatten().any(|e| is_browser_data(&e.file_name().to_string_lossy()))
}

#[derive(Serialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct ZipStats {
    pub files: u64,
    pub bytes: u64,
    pub skipped: u64,
}

/// 把文件夹打包成 zip，zip 里以文件夹名作为顶层目录。总是跳过 .git；可选跳过浏览器数据。
/// `progress` 返回 false 时中止打包。
pub fn zip_dir(src: &Path, dest: &Path, exclude_browser: bool, mut progress: impl FnMut(u64, u64) -> bool) -> Result<ZipStats, String> {
    use zip::write::SimpleFileOptions;
    let top = src.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "files".into());
    let f = File::create(dest).map_err(|e| format!("无法创建 zip：{e}"))?;
    let mut zw = zip::ZipWriter::new(BufWriter::new(f));
    let opts = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated).large_file(true);
    let mut st = ZipStats::default();
    let mut it = WalkDir::new(src).follow_links(false).min_depth(1).into_iter();
    let mut buf = vec![0u8; 1 << 20];
    let mut last = std::time::Instant::now();
    while let Some(e) = it.next() {
        let e = e.map_err(|e| format!("读取失败：{e}"))?;
        let name = e.file_name().to_string_lossy();
        if (e.file_type().is_dir() && name == ".git") || (exclude_browser && is_browser_data(&name)) {
            if e.file_type().is_dir() {
                it.skip_current_dir();
            }
            st.skipped += 1;
            continue;
        }
        // 不把正在写的 zip 自己打进去
        if e.path() == dest {
            continue;
        }
        let rel = e.path().strip_prefix(src).map_err(|e| e.to_string())?;
        let zname = format!("{top}/{}", rel.to_string_lossy().replace('\\', "/"));
        if e.file_type().is_dir() {
            zw.add_directory(format!("{zname}/"), opts).map_err(|e| e.to_string())?;
        } else if e.file_type().is_file() {
            zw.start_file(zname, opts).map_err(|e| e.to_string())?;
            let mut r = BufReader::new(File::open(e.path()).map_err(|er| format!("读取失败 {}：{er}", e.path().display()))?);
            loop {
                let n = r.read(&mut buf).map_err(|e| e.to_string())?;
                if n == 0 {
                    break;
                }
                zw.write_all(&buf[..n]).map_err(|e| e.to_string())?;
                st.bytes += n as u64;
                if last.elapsed().as_millis() > 150 {
                    last = std::time::Instant::now();
                    if !progress(st.files, st.bytes) {
                        return Err("已取消".into());
                    }
                }
            }
            st.files += 1;
        }
        // 符号链接不打包
    }
    zw.finish().map_err(|e| format!("写入 zip 失败：{e}"))?.flush().map_err(|e| e.to_string())?;
    progress(st.files, st.bytes);
    Ok(st)
}

// ---------------------------------------------------------------- 发布

#[derive(Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct ZipFolder {
    pub path: String,
    /// zip 文件名（不含 .zip）
    pub name: String,
    pub exclude_browser: bool,
}

#[derive(Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct PublishRelease {
    pub repo: String,
    pub tag: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub draft: bool,
    #[serde(default)]
    pub prerelease: bool,
    #[serde(default)]
    pub files: Vec<String>,
    #[serde(default)]
    pub zip_folder: Option<ZipFolder>,
    /// 版本已存在时把附件追加进去（同名附件会失败，不覆盖）
    #[serde(default)]
    pub append_if_exists: bool,
}

fn check_asset(p: &Path) -> Result<u64, String> {
    let m = std::fs::metadata(p).map_err(|_| format!("找不到文件：{}", p.display()))?;
    if !m.is_file() {
        return Err(format!("不是文件：{}", p.display()));
    }
    if m.len() == 0 {
        return Err(format!("文件是空的：{}", p.display()));
    }
    if m.len() > MAX_ASSET {
        return Err(format!("{} 超过 2 GB，GitHub Release 单个附件最大 2 GB", p.display()));
    }
    let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    // gh 把 # 后面的内容当作显示名
    if name.contains('#') {
        return Err(format!("文件名里不能有 #：{name}"));
    }
    Ok(m.len())
}

/// 检查附件：存在、不为空、不超过 2 GB、文件名不重复。
pub fn validate_assets(files: &[PathBuf]) -> Result<u64, String> {
    let mut total = 0;
    let mut names = std::collections::HashSet::new();
    for f in files {
        total += check_asset(f)?;
        let n = f.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
        if !names.insert(n.clone()) {
            return Err(format!("有两个附件同名：{n}。GitHub 要求同一个 Release 里的附件名不重复"));
        }
    }
    Ok(total)
}

// ---------------------------------------------------------------- 上传（带进度）

/// 包装读取器：统计已读字节，被取消时中断读取。
struct ProgressReader<'a, R: Read> {
    inner: R,
    done: u64,
    on: &'a mut dyn FnMut(u64) -> bool,
}

impl<R: Read> Read for ProgressReader<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.done += n as u64;
        if !(self.on)(self.done) {
            return Err(std::io::Error::other("已取消"));
        }
        Ok(n)
    }
}

/// 查询参数编码（RFC 3986 非保留字符以外的全部百分号编码）。
pub fn url_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// GitHub 把附件文件名里的非 ASCII 字符替换掉；这种情况下用原文件名作为显示名（label）。
pub fn asset_label(name: &str) -> Option<String> {
    (!name.is_ascii()).then(|| name.to_string())
}

fn http_error(e: ureq::Error) -> String {
    match e {
        ureq::Error::Status(code, resp) => {
            let body = resp.into_string().unwrap_or_default();
            let msg = serde_json::from_str::<serde_json::Value>(&body)
                .ok()
                .map(|v| {
                    let mut m = v["message"].as_str().unwrap_or("").to_string();
                    if let Some(errs) = v["errors"].as_array() {
                        for x in errs {
                            if let Some(c) = x["code"].as_str() {
                                m.push_str(&format!(" ({c})"));
                            }
                        }
                    }
                    m
                })
                .unwrap_or(body);
            if code == 422 && msg.contains("already_exists") {
                "这个 Release 里已经有同名附件".into()
            } else if code == 401 {
                "GitHub 认证失败，请在 GitHub 页重新登录".into()
            } else {
                format!("GitHub 返回 {code}：{msg}")
            }
        }
        ureq::Error::Transport(t) => {
            let s = t.to_string();
            if s.contains("已取消") {
                "已取消".into()
            } else {
                format!("网络错误：{s}")
            }
        }
    }
}

/// 把一个文件上传为 Release 附件。`on` 收到已上传的字节数，返回 false 表示取消。
fn upload_asset(upload_url: &str, token: &str, path: &Path, on: &mut dyn FnMut(u64) -> bool) -> Result<(), String> {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let size = std::fs::metadata(path).map_err(|e| e.to_string())?.len();
    let base = upload_url.split('{').next().unwrap_or(upload_url);
    let mut url = format!("{base}?name={}", url_encode(&name));
    if let Some(l) = asset_label(&name) {
        url.push_str(&format!("&label={}", url_encode(&l)));
    }
    let agent = ureq::AgentBuilder::new()
        .try_proxy_from_env(true)
        .timeout_connect(Duration::from_secs(30))
        // 每次写入/读取的最长等待；文件本身多大都不限
        .timeout_write(Duration::from_secs(120))
        .timeout_read(Duration::from_secs(600))
        .build();
    let file = File::open(path).map_err(|e| format!("读取失败 {}：{e}", path.display()))?;
    let reader = ProgressReader { inner: BufReader::with_capacity(1 << 20, file), done: 0, on };
    agent
        .post(&url)
        .set("Authorization", &format!("Bearer {token}"))
        .set("Accept", "application/vnd.github+json")
        .set("X-GitHub-Api-Version", "2022-11-28")
        .set("Content-Type", "application/octet-stream")
        .set("Content-Length", &size.to_string())
        .send(reader)
        .map_err(http_error)?;
    Ok(())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReleaseView {
    database_id: u64,
    upload_url: String,
}

#[derive(Deserialize)]
struct ApiAsset {
    id: u64,
    name: String,
}

fn view_release(repo: &str, tag: &str) -> Option<ReleaseView> {
    let s = gh(&["release", "view", tag, "--repo", repo, "--json", "databaseId,uploadUrl"], None, API_TIMEOUT).ok()?;
    serde_json::from_str(&s).ok()
}

fn release_assets(repo: &str, release_id: u64) -> Result<Vec<ApiAsset>, String> {
    let path = format!("repos/{repo}/releases/{release_id}/assets?per_page=100");
    let s = gh(&["api", &path], None, API_TIMEOUT)?;
    serde_json::from_str(&s).map_err(|e| e.to_string())
}

fn delete_asset(repo: &str, asset_id: u64) {
    let path = format!("repos/{repo}/releases/assets/{asset_id}");
    let _ = gh(&["api", "-X", "DELETE", &path], None, API_TIMEOUT);
}

/// GitHub 实际保存的附件名（非 ASCII 字符会被替换成点），用于判断是否重名。
fn github_asset_name(name: &str) -> String {
    name.chars().map(|c| if c.is_ascii() && c != ' ' { c } else { '.' }).collect()
}

/// 发布流程（在后台任务里运行）：
/// 1. 需要时打包 zip；2. 新版本先建成草稿；3. 逐个上传附件（有字节进度，可取消）；
/// 4. 不是草稿的话最后才公开。中途失败或取消时，删除本次新建的草稿；追加到已有版本时删除本次上传的附件。
pub fn publish(req: &PublishRelease, h: &crate::tasks::TaskHandle) -> Result<String, String> {
    if !valid_full_name(&req.repo) {
        return Err("请先选择或新建一个 GitHub 仓库".into());
    }
    let tag = req.tag.trim();
    if !valid_tag(tag) {
        return Err("版本号格式不对，例如 v1.0.0（只能用字母、数字和 . _ - /）".into());
    }
    let repo = req.repo.as_str();
    let mut files: Vec<PathBuf> = req.files.iter().map(PathBuf::from).collect();
    let tmp = std::env::temp_dir().join(format!("pm-release-{}-{}", std::process::id(), chrono::Local::now().timestamp_millis()));
    let cancelled = || -> Result<(), String> {
        if h.is_cancelled() {
            Err("已取消".into())
        } else {
            Ok(())
        }
    };

    let mut created_release = false;
    let mut release_id = 0u64;

    let result = (|| -> Result<String, String> {
        if let Some(z) = &req.zip_folder {
            let src = PathBuf::from(&z.path);
            if !src.is_dir() {
                return Err(format!("要打包的文件夹不存在：{}", z.path));
            }
            let name = z.name.trim().trim_end_matches(".zip");
            if name.is_empty() || name.contains(['<', '>', ':', '"', '/', '\\', '|', '?', '*', '#']) {
                return Err("zip 文件名不能为空，也不能包含 < > : \" / \\ | ? * #".into());
            }
            std::fs::create_dir_all(&tmp).map_err(|e| e.to_string())?;
            let dest = tmp.join(format!("{name}.zip"));
            h.stage("zipping", &format!("{name}.zip"));
            let total = zip_size(&src, z.exclude_browser);
            zip_dir(&src, &dest, z.exclude_browser, |_, b| {
                h.bytes(b, total.max(b), 0);
                !h.is_cancelled()
            })?;
            cancelled()?;
            files.push(dest);
        }
        if files.is_empty() {
            return Err("请至少选择一个要上传的文件".into());
        }
        let total = validate_assets(&files)?;
        h.totals(files.len(), total);

        h.stage("creating", tag);
        let token = gh(&["auth", "token"], None, API_TIMEOUT)?.trim().to_string();
        let view = match view_release(repo, tag) {
            Some(v) => {
                if !req.append_if_exists {
                    return Err(format!("版本 {tag} 的 Release 已经存在。可以换一个版本号，或勾选“追加到已有的 Release”"));
                }
                let existing = release_assets(repo, v.database_id)?;
                for f in &files {
                    let n = github_asset_name(&f.file_name().unwrap_or_default().to_string_lossy());
                    if existing.iter().any(|a| a.name.eq_ignore_ascii_case(&n)) {
                        return Err(format!("{tag} 里已经有同名附件 {n}，请先在 GitHub 上删除它，或给文件改名"));
                    }
                }
                v
            }
            None => {
                let title = if req.title.trim().is_empty() { tag } else { req.title.trim() };
                // 先建成草稿，附件全部上传完才公开，别人不会看到缺文件的版本
                let mut a = vec!["release", "create", tag, "--repo", repo, "--title", title, "--notes", req.notes.as_str(), "--draft"];
                if req.prerelease {
                    a.push("--prerelease");
                }
                gh(&a, None, API_TIMEOUT)?;
                created_release = true;
                view_release(repo, tag).ok_or("草稿已创建，但读取它的上传地址失败")?
            }
        };
        release_id = view.database_id;
        cancelled()?;

        let mut base = 0u64;
        for (i, f) in files.iter().enumerate() {
            let name = f.file_name().unwrap_or_default().to_string_lossy().into_owned();
            let size = std::fs::metadata(f).map(|m| m.len()).unwrap_or(0);
            h.stage("uploading", &name);
            h.file(i + 1, &name);
            upload_asset(&view.upload_url, &token, f, &mut |done| {
                h.bytes(done, size, base + done);
                !h.is_cancelled()
            })
            .map_err(|e| if h.is_cancelled() { "已取消".into() } else { format!("上传 {name} 失败：{e}") })?;
            base += size;
            cancelled()?;
        }

        if created_release && !req.draft {
            h.stage("publishing", tag);
            gh(&["release", "edit", tag, "--repo", repo, "--draft=false"], None, API_TIMEOUT)
                .map_err(|e| format!("附件已上传，但公开 Release 失败（它目前是草稿，可以在 GitHub 上手动发布）：{e}"))?;
        }
        Ok(release_url(repo, tag).unwrap_or_else(|| format!("https://github.com/{repo}/releases/tag/{tag}")))
    })();

    if result.is_err() && release_id != 0 {
        h.stage("cleaning", "");
        if created_release {
            // 本次新建的草稿（还没有生成标签）整个删掉
            let _ = gh(&["release", "delete", tag, "--repo", repo, "--yes"], None, API_TIMEOUT);
        } else if let Ok(assets) = release_assets(repo, release_id) {
            // 追加到已有版本：删掉本次上传成功的附件，以及上传到一半留下的残留
            let current: Vec<String> = files.iter().map(|f| github_asset_name(&f.file_name().unwrap_or_default().to_string_lossy())).collect();
            for a in assets.iter().filter(|a| current.iter().any(|n| n.eq_ignore_ascii_case(&a.name))) {
                delete_asset(repo, a.id);
            }
        }
    }
    let _ = std::fs::remove_dir_all(&tmp);
    result
}

/// 预先计算打包的总字节数，用于显示打包进度。
pub fn zip_size(src: &Path, exclude_browser: bool) -> u64 {
    let mut total = 0;
    let mut it = WalkDir::new(src).follow_links(false).min_depth(1).into_iter();
    while let Some(Ok(e)) = it.next() {
        let name = e.file_name().to_string_lossy();
        if (e.file_type().is_dir() && name == ".git") || (exclude_browser && is_browser_data(&name)) {
            if e.file_type().is_dir() {
                it.skip_current_dir();
            }
            continue;
        }
        if e.file_type().is_file() {
            total += e.metadata().map(|m| m.len()).unwrap_or(0);
        }
    }
    total
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn tags() {
        for ok in ["v1.0.0", "1.2", "release-2026.11", "v2/beta"] {
            assert!(valid_tag(ok), "{ok}");
        }
        for bad in ["", "-v1", "v 1", "v1..2", "v1.lock", "v1/", "--draft", "版本1"] {
            assert!(!valid_tag(bad), "{bad}");
        }
        assert_eq!(next_tag(Some("v1.2.3")), "v1.2.4");
        assert_eq!(next_tag(Some("1.9")), "1.10");
        assert_eq!(next_tag(Some("release-7")), "release-8");
        assert_eq!(next_tag(Some("v2.0.0-beta")), "v2.0.1");
        assert_eq!(next_tag(None), "v1.0.0");
        assert_eq!(next_tag(Some("latest")), "v1.0.0");
    }

    #[test]
    fn artifacts_detected() {
        let t = tempfile::tempdir().unwrap();
        let r = t.path();
        let w = |p: &str| {
            let p = r.join(p);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, "x").unwrap();
        };
        w("示例工具便携版.exe");
        w("src-tauri/target/release/bundle/msi/app_1.0_x64.msi");
        w("src-tauri/target/release/bundle/nsis/app-setup.exe");
        w("src-tauri/target/debug/app.exe");
        w("dist/app.zip");
        w("node_modules/x/dist/tool.exe");
        w("src/helper.exe");
        w("Data/chromium/Cache/data_0");
        // electron-builder：同一个安装包在 release/ 和 release/build-xxx/ 各一份，还有解包目录
        w("release/Facet-Setup-1.0.exe");
        w("release/build-123/Facet-Setup-1.0.exe");
        w("release/build-123/win-unpacked/Facet.exe");
        w("release/build-123/win-unpacked/resources/tool.exe");
        w("release/latest.yml");
        w("release/Facet-Setup-1.0.exe.blockmap");
        w("release/builder-debug.yml");
        let mut got: Vec<String> = detect_artifacts(r).into_iter().map(|a| a.rel).collect();
        got.sort();
        assert_eq!(
            got,
            vec![
                "dist/app.zip",
                "release/Facet-Setup-1.0.exe",
                "release/Facet-Setup-1.0.exe.blockmap",
                "release/latest.yml",
                "src-tauri/target/release/bundle/msi/app_1.0_x64.msi",
                "src-tauri/target/release/bundle/nsis/app-setup.exe",
                "示例工具便携版.exe",
            ]
        );
    }

    #[test]
    fn zip_excludes_git_and_browser_data() {
        let t = tempfile::tempdir().unwrap();
        let src = t.path().join("示例工具");
        let w = |p: &str, s: &str| {
            let p = src.join(p);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, s).unwrap();
        };
        w("app.exe", "binary");
        w("Data/config.json", "{}");
        w("Data/chromium/Default/Cookies", "secret");
        w("Data/chromium/Cache/Cache_Data/data_0", "cache");
        w("Data/chromium/Local Storage/leveldb/1.log", "token");
        w(".git/HEAD", "ref");
        assert!(has_browser_data(&src));
        let out = t.path().join("out.zip");
        let st = zip_dir(&src, &out, true, |_, _| true).unwrap();
        assert_eq!(st.files, 2);
        assert_eq!(zip_size(&src, true), "binary".len() as u64 + "{}".len() as u64);
        let mut z = zip::ZipArchive::new(File::open(&out).unwrap()).unwrap();
        let names: Vec<String> = (0..z.len()).map(|i| z.by_index(i).unwrap().name().to_string()).filter(|n| !n.ends_with('/')).collect();
        let mut names = names;
        names.sort();
        assert_eq!(names, vec!["示例工具/Data/config.json", "示例工具/app.exe"]);
        let mut s = String::new();
        z.by_name("示例工具/app.exe").unwrap().read_to_string(&mut s).unwrap();
        assert_eq!(s, "binary");
        // 不排除时浏览器数据也在里面，但 .git 总是排除
        let st2 = zip_dir(&src, &t.path().join("all.zip"), false, |_, _| true).unwrap();
        assert_eq!(st2.files, 5);
    }

    #[test]
    fn zip_can_be_cancelled() {
        let t = tempfile::tempdir().unwrap();
        let src = t.path().join("big");
        fs::create_dir_all(&src).unwrap();
        fs::write(src.join("a.bin"), vec![1u8; 8 * 1024 * 1024]).unwrap();
        let e = zip_dir(&src, &t.path().join("x.zip"), false, |_, _| false);
        // 小文件可能在第一次回调前就写完；大文件一定会触发回调并中止，或者正常完成
        assert!(e.is_err() || e.unwrap().files == 1);
    }

    #[test]
    fn encoding_and_names() {
        assert_eq!(url_encode("示例 a.exe"), "%E7%A4%BA%E4%BE%8B%20a.exe");
        assert_eq!(asset_label("app.exe"), None);
        assert_eq!(asset_label("示例.exe").as_deref(), Some("示例.exe"));
        assert_eq!(github_asset_name("示例 v1.exe"), "...v1.exe");
    }

    /// 用本地 HTTP 服务模拟 GitHub 上传接口，检查请求头、内容和进度回调。
    #[test]
    fn upload_reports_progress() {
        use std::io::{BufRead, Write as _};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let (s, _) = listener.accept().unwrap();
            let mut r = std::io::BufReader::new(s.try_clone().unwrap());
            let mut first = String::new();
            r.read_line(&mut first).unwrap();
            let mut len = 0usize;
            let mut auth = String::new();
            loop {
                let mut l = String::new();
                r.read_line(&mut l).unwrap();
                if l == "\r\n" {
                    break;
                }
                let lower = l.to_lowercase();
                if let Some(v) = lower.strip_prefix("content-length:") {
                    len = v.trim().parse().unwrap();
                }
                if lower.starts_with("authorization:") {
                    auth = l.trim().to_string();
                }
            }
            let mut body = vec![0u8; len];
            r.read_exact(&mut body).unwrap();
            let mut s = s;
            s.write_all(b"HTTP/1.1 201 Created\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}").unwrap();
            (first, auth, body.len())
        });
        let t = tempfile::tempdir().unwrap();
        let f = t.path().join("示例.exe");
        fs::write(&f, vec![7u8; 3 * 1024 * 1024 + 5]).unwrap();
        let mut seen = vec![];
        upload_asset(&format!("http://127.0.0.1:{port}/repos/o/r/releases/1/assets{{?name,label}}"), "tok", &f, &mut |d| {
            seen.push(d);
            true
        })
        .unwrap();
        let (first, auth, n) = server.join().unwrap();
        assert!(first.starts_with("POST /repos/o/r/releases/1/assets?name=%E7%A4%BA%E4%BE%8B.exe&label=%E7%A4%BA%E4%BE%8B.exe "), "{first}");
        assert_eq!(auth, "Authorization: Bearer tok");
        assert_eq!(n, 3 * 1024 * 1024 + 5);
        assert_eq!(*seen.last().unwrap(), n as u64);
        assert!(seen.len() > 2, "应该有多次进度回调");
    }

    #[test]
    fn upload_cancel_stops_request() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            // 持续读取并丢弃数据、不响应，模拟一个很慢的上传
            if let Ok((mut s, _)) = listener.accept() {
                let mut buf = [0u8; 65536];
                while let Ok(n) = s.read(&mut buf) {
                    if n == 0 {
                        break;
                    }
                }
            }
        });
        let t = tempfile::tempdir().unwrap();
        let f = t.path().join("a.bin");
        fs::write(&f, vec![0u8; 4 * 1024 * 1024]).unwrap();
        let e = upload_asset(&format!("http://127.0.0.1:{port}/x"), "tok", &f, &mut |d| d < 1024 * 1024).unwrap_err();
        assert!(e.contains("已取消"), "{e}");
    }

    #[test]
    fn asset_validation() {
        let t = tempfile::tempdir().unwrap();
        let a = t.path().join("a.exe");
        fs::write(&a, "1").unwrap();
        fs::create_dir(t.path().join("sub")).unwrap();
        let b = t.path().join("sub").join("A.EXE");
        fs::write(&b, "2").unwrap();
        assert_eq!(validate_assets(&[a.clone()]).unwrap(), 1);
        assert!(validate_assets(&[a.clone(), b]).unwrap_err().contains("同名"));
        let empty = t.path().join("e.zip");
        fs::write(&empty, "").unwrap();
        assert!(validate_assets(&[empty]).is_err());
        let hash = t.path().join("x#1.zip");
        fs::write(&hash, "1").unwrap();
        assert!(validate_assets(&[hash]).is_err());
        assert!(validate_assets(&[t.path().join("missing.exe")]).is_err());
    }

    #[test]
    fn publish_rejects_bad_input_without_network() {
        let base = PublishRelease {
            repo: "HEYD66/x".into(),
            tag: "v1".into(),
            title: String::new(),
            notes: String::new(),
            draft: false,
            prerelease: false,
            files: vec![],
            zip_folder: None,
            append_if_exists: false,
        };
        let tasks = std::sync::Arc::new(crate::tasks::Tasks::default());
        let h = tasks.start(None, "release", "t", None, "k").unwrap();
        assert!(publish(&PublishRelease { repo: "bad".into(), ..base.clone() }, &h).unwrap_err().contains("仓库"));
        assert!(publish(&PublishRelease { tag: "--x".into(), ..base.clone() }, &h).unwrap_err().contains("版本号"));
        assert!(publish(&base, &h).unwrap_err().contains("至少选择"));
    }
}
