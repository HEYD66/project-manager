//! GitHub 集成：借用 GitHub CLI（gh）的登录状态，程序本身不保存任何 token。
//! 网络操作只用安全的方式：不强制推送，拉取只做快进合并。

use std::io::Read;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use std::io::Write as _;

use crate::git::{self, FileChange};
use crate::util::CREATE_NO_WINDOW;

const NET_TIMEOUT: Duration = Duration::from_secs(180);
const LOCAL_TIMEOUT: Duration = Duration::from_secs(60);

/// 找到 gh.exe：PATH、winget 安装目录、默认安装目录。
pub fn gh_path() -> Option<PathBuf> {
    if let Ok(p) = crate::launcher::resolve_program("gh.exe") {
        return Some(p);
    }
    let local = std::env::var("LOCALAPPDATA").unwrap_or_default();
    let winget = Path::new(&local).join(r"Microsoft\WinGet\Packages");
    if let Ok(rd) = std::fs::read_dir(&winget) {
        for e in rd.flatten() {
            if e.file_name().to_string_lossy().starts_with("GitHub.cli") {
                let p = e.path().join(r"bin\gh.exe");
                if p.is_file() {
                    return Some(p);
                }
            }
        }
    }
    let pf = std::env::var("ProgramFiles").unwrap_or_default();
    let p = Path::new(&pf).join(r"GitHub CLI\gh.exe");
    p.is_file().then_some(p)
}

/// 运行子进程并限制时长，超时就结束它。
fn run(program: &Path, args: &[String], cwd: Option<&Path>, timeout: Duration) -> Result<Output, String> {
    let mut cmd = Command::new(program);
    cmd.args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GCM_INTERACTIVE", "never")
        .env("GH_PROMPT_DISABLED", "1")
        .env("GH_NO_UPDATE_NOTIFIER", "1")
        .env("NO_COLOR", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .creation_flags(CREATE_NO_WINDOW);
    if let Some(d) = cwd {
        cmd.current_dir(d);
    }
    let mut child = cmd.spawn().map_err(|e| format!("无法运行 {}：{e}", program.display()))?;
    let mut so = child.stdout.take().unwrap();
    let mut se = child.stderr.take().unwrap();
    let t1 = std::thread::spawn(move || {
        let mut v = vec![];
        let _ = so.read_to_end(&mut v);
        v
    });
    let t2 = std::thread::spawn(move || {
        let mut v = vec![];
        let _ = se.read_to_end(&mut v);
        v
    });
    let start = Instant::now();
    let status = loop {
        match child.try_wait().map_err(|e| e.to_string())? {
            Some(s) => break s,
            None if start.elapsed() > timeout => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("操作超时（超过 {} 秒），已中止。请检查网络后重试", timeout.as_secs()));
            }
            None => std::thread::sleep(Duration::from_millis(50)),
        }
    };
    Ok(Output { status, stdout: t1.join().unwrap_or_default(), stderr: t2.join().unwrap_or_default() })
}

fn text(o: &Output) -> String {
    let mut s = String::from_utf8_lossy(&o.stderr).trim().to_string();
    let out = String::from_utf8_lossy(&o.stdout).trim().to_string();
    if s.is_empty() {
        s = out;
    }
    s
}

/// 把常见的 git / gh 错误翻译成能看懂的提示。
pub fn explain(raw: &str) -> String {
    let l = raw.to_lowercase();
    let hint = if l.contains("fetch first") || l.contains("non-fast-forward") || (l.contains("rejected") && l.contains("behind")) {
        "远程有你本地没有的新提交，请先“拉取”，再推送。"
    } else if l.contains("not possible to fast-forward") || l.contains("diverg") {
        "本地和远程各自有新的提交（已分叉），不能自动合并。请在编辑器或 Git 客户端里合并后再推送。"
    } else if l.contains("would be overwritten") {
        "本地有未提交的改动和远程的更新冲突，请先提交这些改动再拉取。"
    } else if l.contains("authentication failed") || l.contains("could not read username") || l.contains("401") {
        "GitHub 认证失败，请在 GitHub 页重新登录。"
    } else if l.contains("repository not found") || l.contains("404") {
        "找不到远程仓库，可能已被删除、改名，或当前账号没有权限。"
    } else if l.contains("name already exists") {
        "你的 GitHub 账号下已经有同名仓库，请换一个名字。"
    } else if l.contains("could not resolve host") || l.contains("timed out") || l.contains("unable to access") {
        "无法连接 GitHub，请检查网络或代理。"
    } else if l.contains("no upstream") || l.contains("has no upstream") {
        "当前分支还没有对应的远程分支。"
    } else if l.contains("nothing to commit") {
        "没有需要提交的改动。"
    } else if l.contains("gh001") || l.contains("exceeds github's file size limit") {
        "有文件超过 GitHub 100 MB 的单文件限制，请把它加入 .gitignore。"
    } else if l.contains("repository is empty") || l.contains("empty repository") {
        "这个仓库还没有任何提交，无法创建 Release。请先推送一次代码，或新建仓库时勾选“包含 README”。"
    } else if l.contains("already_exists") || (l.contains("tag_name") && l.contains("already exists")) {
        "这个版本号的 Release 已经存在。可以换一个版本号，或勾选“追加到已有的 Release”。"
    } else {
        ""
    };
    if hint.is_empty() {
        raw.to_string()
    } else {
        format!("{hint}\n\n详情：{raw}")
    }
}

pub(crate) fn gh(args: &[&str], cwd: Option<&Path>, timeout: Duration) -> Result<String, String> {
    let p = gh_path().ok_or("未安装 GitHub CLI（gh）")?;
    let a: Vec<String> = args.iter().map(|s| s.to_string()).collect();
    let o = run(&p, &a, cwd, timeout)?;
    if !o.status.success() {
        return Err(explain(&text(&o)));
    }
    Ok(String::from_utf8_lossy(&o.stdout).into_owned())
}

/// 运行 git。`net` 为 true 时，对 github.com 临时使用 gh 作为凭据助手（不修改全局配置）。
fn git_run(dir: &Path, args: &[&str], net: bool) -> Result<String, String> {
    let mut a: Vec<String> = vec![];
    if net {
        if let Some(p) = gh_path() {
            let helper = format!("!'{}' auth git-credential", p.to_string_lossy().replace('\\', "/"));
            a.extend(["-c".into(), "credential.https://github.com.helper=".into()]);
            a.extend(["-c".into(), format!("credential.https://github.com.helper={helper}")]);
        }
    }
    a.push("-C".into());
    a.push(dir.to_string_lossy().into_owned());
    a.extend(args.iter().map(|s| s.to_string()));
    let o = run(Path::new("git"), &a, None, if net { NET_TIMEOUT } else { LOCAL_TIMEOUT })?;
    if !o.status.success() {
        return Err(explain(&text(&o)));
    }
    let mut s = String::from_utf8_lossy(&o.stdout).into_owned();
    let err = String::from_utf8_lossy(&o.stderr);
    if !err.trim().is_empty() {
        s.push_str(&err);
    }
    Ok(s)
}

// ---------------------------------------------------------------- 账号与提交身份

#[derive(Serialize, Default, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Account {
    pub gh_installed: bool,
    pub logged_in: bool,
    pub login: String,
    pub name: String,
    pub id: u64,
    pub avatar_url: String,
    pub html_url: String,
    /// GitHub 推荐的隐私邮箱：ID+login@users.noreply.github.com
    pub noreply_email: String,
    pub git_name: String,
    pub git_email: String,
    pub error: Option<String>,
}

pub fn account() -> Account {
    let mut a = Account { gh_installed: gh_path().is_some(), ..Default::default() };
    let cfg = |k: &str| {
        run(Path::new("git"), &["config".into(), "--global".into(), k.into()], None, LOCAL_TIMEOUT)
            .ok()
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .unwrap_or_default()
    };
    a.git_name = cfg("user.name");
    a.git_email = cfg("user.email");
    if !a.gh_installed {
        return a;
    }
    #[derive(Deserialize)]
    struct U {
        login: String,
        name: Option<String>,
        id: u64,
        avatar_url: Option<String>,
        html_url: Option<String>,
    }
    match gh(&["api", "user"], None, Duration::from_secs(20)).and_then(|s| serde_json::from_str::<U>(&s).map_err(|e| e.to_string())) {
        Ok(u) => {
            a.logged_in = true;
            a.noreply_email = format!("{}+{}@users.noreply.github.com", u.id, u.login);
            a.name = u.name.unwrap_or_default();
            a.login = u.login;
            a.id = u.id;
            a.avatar_url = u.avatar_url.unwrap_or_default();
            a.html_url = u.html_url.unwrap_or_default();
        }
        Err(e) => a.error = Some(e),
    }
    a
}

/// 从 gh 的输出里找出一次性验证码，例如 `! First copy your one-time code: C6F2-802A`。
pub fn parse_device_code(line: &str) -> Option<String> {
    let idx = line.to_lowercase().find("one-time code")?;
    let rest = &line[idx..];
    let rest = rest.split_once(':').map(|(_, r)| r)?;
    let code: String = rest.trim().chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '-').collect();
    (code.len() >= 4).then_some(code)
}

#[derive(Serialize, Clone, Debug)]
#[serde(tag = "stage", rename_all = "camelCase")]
pub enum LoginEvent {
    /// 拿到了验证码，浏览器已经打开（或将要打开）
    Code { code: String, url: String },
    Done { ok: bool, message: String },
}

/// 在后台运行 `gh auth login --web`，不弹终端：读出验证码交给界面显示，替用户按下回车让 gh 打开浏览器，
/// 然后等用户在浏览器里授权。返回子进程，调用方可以用它取消登录。
pub fn start_login(emit: impl Fn(LoginEvent) + Send + Sync + 'static) -> Result<std::sync::Arc<std::sync::Mutex<std::process::Child>>, String> {
    use std::io::{BufRead, BufReader};
    use std::sync::{Arc, Mutex};
    let p = gh_path().ok_or("未安装 GitHub CLI（gh）。可以运行 winget install GitHub.cli 安装")?;
    let mut child = Command::new(p)
        .args(["auth", "login", "--hostname", "github.com", "--git-protocol", "https", "--web", "--skip-ssh-key"])
        .env("GH_NO_UPDATE_NOTIFIER", "1")
        .env("NO_COLOR", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|e| format!("无法启动 gh：{e}"))?;
    let stdin = Arc::new(Mutex::new(child.stdin.take()));
    let out = child.stdout.take();
    let err = child.stderr.take();
    let child = Arc::new(Mutex::new(child));
    let emit = Arc::new(emit);
    let log = Arc::new(Mutex::new(Vec::<String>::new()));

    // stdout 和 stderr 都可能出现验证码，分别读
    let mut readers = vec![];
    for stream in [out.map(|s| Box::new(s) as Box<dyn Read + Send>), err.map(|s| Box::new(s) as Box<dyn Read + Send>)].into_iter().flatten() {
        let (emit, stdin, log) = (emit.clone(), stdin.clone(), log.clone());
        readers.push(std::thread::spawn(move || {
            let mut r = BufReader::new(stream);
            let mut buf = Vec::new();
            // gh 的“按回车打开浏览器”提示没有换行，所以按字节读到换行或冒号后的空格为止
            while let Ok(n) = r.read_until(b'\n', &mut buf) {
                if n == 0 {
                    break;
                }
                let line = String::from_utf8_lossy(&buf).trim().to_string();
                buf.clear();
                if line.is_empty() {
                    continue;
                }
                if let Some(code) = parse_device_code(&line) {
                    emit(LoginEvent::Code { code, url: "https://github.com/login/device".into() });
                    // 替用户按回车：gh 会打开默认浏览器，然后开始等待授权
                    if let Some(si) = stdin.lock().ok().as_mut().and_then(|g| g.as_mut()) {
                        let _ = si.write_all(b"\n");
                        let _ = si.flush();
                    }
                }
                if let Ok(mut l) = log.lock() {
                    l.push(line);
                }
            }
        }));
    }

    let c2 = child.clone();
    std::thread::spawn(move || {
        for r in readers {
            let _ = r.join();
        }
        // 15 分钟内没有完成授权就放弃（GitHub 的验证码本身 15 分钟过期）
        let start = std::time::Instant::now();
        let status = loop {
            let st = c2.lock().ok().and_then(|mut c| c.try_wait().ok().flatten());
            if let Some(s) = st {
                break Some(s);
            }
            if start.elapsed() > Duration::from_secs(15 * 60) {
                if let Ok(mut c) = c2.lock() {
                    let _ = c.kill();
                }
                break None;
            }
            std::thread::sleep(Duration::from_millis(300));
        };
        let text = log.lock().map(|l| l.join("\n")).unwrap_or_default();
        let ev = match status {
            Some(s) if s.success() => LoginEvent::Done { ok: true, message: "登录成功".into() },
            Some(_) => LoginEvent::Done { ok: false, message: if text.is_empty() { "登录没有完成".into() } else { explain(&text) } },
            None => LoginEvent::Done { ok: false, message: "等待超过 15 分钟，验证码已过期，请重新登录".into() },
        };
        emit(ev);
    });
    Ok(child)
}

/// 设置全局 Git 提交身份（只在用户点击确认后调用）。
pub fn set_identity(name: &str, email: &str) -> Result<(), String> {
    let (name, email) = (name.trim(), email.trim());
    if name.is_empty() || !email.contains('@') {
        return Err("请填写名字和有效的邮箱".into());
    }
    for (k, v) in [("user.name", name), ("user.email", email)] {
        let o = run(Path::new("git"), &["config".into(), "--global".into(), k.into(), v.into()], None, LOCAL_TIMEOUT)?;
        if !o.status.success() {
            return Err(text(&o));
        }
    }
    Ok(())
}

fn ensure_identity(dir: &Path) -> Result<(), String> {
    let get = |k: &str| git_run(dir, &["config", k], false).map(|s| s.trim().to_string()).unwrap_or_default();
    if get("user.name").is_empty() || get("user.email").is_empty() {
        return Err("IDENTITY_MISSING".into());
    }
    Ok(())
}

// ---------------------------------------------------------------- 仓库列表与克隆

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Repo {
    pub name: String,
    pub name_with_owner: String,
    #[serde(default)]
    pub description: Option<String>,
    pub is_private: bool,
    #[serde(default)]
    pub is_fork: bool,
    pub url: String,
    pub updated_at: String,
}

pub fn list_repos() -> Result<Vec<Repo>, String> {
    let s = gh(
        &["repo", "list", "--limit", "500", "--json", "name,nameWithOwner,description,isPrivate,isFork,url,updatedAt"],
        None,
        Duration::from_secs(60),
    )?;
    let mut v: Vec<Repo> = serde_json::from_str(&s).map_err(|e| format!("解析仓库列表失败：{e}"))?;
    v.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
    Ok(v)
}

/// GitHub 仓库名只允许字母、数字、`-`、`_`、`.`。
pub fn valid_repo_name(s: &str) -> bool {
    !s.is_empty() && s.len() <= 100 && s != "." && s != ".." && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

pub fn valid_full_name(s: &str) -> bool {
    match s.split_once('/') {
        Some((o, n)) => valid_repo_name(o) && valid_repo_name(n),
        None => false,
    }
}

/// 把项目名转成可用的仓库名：非法字符换成 `-`。
pub fn suggest_repo_name(name: &str) -> String {
    let s: String = name.chars().map(|c| if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') { c } else { '-' }).collect();
    let s = s.trim_matches('-').to_string();
    let mut out = String::new();
    for c in s.chars() {
        if !(c == '-' && out.ends_with('-')) {
            out.push(c);
        }
    }
    if out.is_empty() {
        "my-project".into()
    } else {
        out
    }
}

pub fn clone_repo(full_name: &str, dest: &Path) -> Result<(), String> {
    if !valid_full_name(full_name) {
        return Err("仓库名格式不对".into());
    }
    if dest.symlink_metadata().is_ok() {
        return Err(format!("目标文件夹已存在：{}", dest.display()));
    }
    let parent = dest.parent().ok_or("目标路径无效")?;
    std::fs::create_dir_all(parent).map_err(|e| format!("无法创建母文件夹：{e}"))?;
    let url = format!("https://github.com/{full_name}.git");
    let dest_s = dest.to_string_lossy().into_owned();
    let r = git_run(parent, &["clone", "--", &url, &dest_s], true);
    if r.is_err() && dest.exists() {
        let _ = std::fs::remove_dir_all(dest);
    }
    r.map(|_| ())
}

// ---------------------------------------------------------------- 上传（发布）与同步

pub fn gitignore_template(stacks: &[String]) -> String {
    let mut lines: Vec<&str> = vec!["# 由项目管理器生成", "Thumbs.db", ".DS_Store", ".env", "*.log"];
    for s in stacks {
        lines.extend(match s.as_str() {
            "Node" => vec!["node_modules/", "dist/", ".next/", "coverage/"],
            "Python" => vec!["__pycache__/", "*.pyc", ".venv/", "venv/", ".pytest_cache/"],
            "Rust" => vec!["target/"],
            ".NET" => vec!["bin/", "obj/", ".vs/"],
            "Java" => vec!["target/", "build/", ".gradle/", "*.class"],
            "Go" => vec!["bin/"],
            _ => vec![],
        });
    }
    let mut seen = std::collections::HashSet::new();
    let mut out: Vec<&str> = lines.into_iter().filter(|l| seen.insert(*l)).collect();
    out.push("");
    out.join("\n")
}

#[derive(Serialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct LargeFile {
    pub path: String,
    pub size: u64,
}

#[derive(Serialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct PendingFiles {
    pub is_repo: bool,
    pub has_commits: bool,
    pub has_gitignore: bool,
    pub remote: Option<String>,
    pub branch: Option<String>,
    pub files: Vec<FileChange>,
    pub total: usize,
    pub total_bytes: u64,
    /// 超过 50 MB 的文件（GitHub 超过 100 MB 会拒收）
    pub large: Vec<LargeFile>,
}

const WARN_SIZE: u64 = 50 * 1024 * 1024;
pub const MAX_SIZE: u64 = 100 * 1024 * 1024;

/// 预览“提交全部改动”会包含哪些文件，不修改项目。
/// `extra_ignore` 用于预览“将要生成的 .gitignore”的效果。
pub fn pending_files(dir: &Path, extra_ignore: Option<&str>) -> Result<PendingFiles, String> {
    let is_repo = dir.join(".git").exists();
    let mut p = PendingFiles { is_repo, has_gitignore: dir.join(".gitignore").is_file(), ..Default::default() };
    let tmp = std::env::temp_dir().join(format!("pm-preview-{}-{}", std::process::id(), chrono::Local::now().timestamp_nanos_opt().unwrap_or(0)));
    let cleanup = || {
        let _ = std::fs::remove_dir_all(&tmp);
    };
    let mut args: Vec<String> = vec![];
    if let Some(ig) = extra_ignore {
        std::fs::create_dir_all(&tmp).map_err(|e| e.to_string())?;
        let f = tmp.join("exclude");
        std::fs::write(&f, ig).map_err(|e| e.to_string())?;
        args.extend(["-c".into(), format!("core.excludesFile={}", f.to_string_lossy().replace('\\', "/"))]);
    }
    if !is_repo {
        // 用一个临时的空仓库来计算未跟踪文件，不在项目里留下任何东西
        let gd = tmp.join("git");
        std::fs::create_dir_all(&gd).map_err(|e| e.to_string())?;
        let o = run(Path::new("git"), &["init".into(), "-q".into(), "--bare".into(), gd.to_string_lossy().into_owned()], None, LOCAL_TIMEOUT)?;
        if !o.status.success() {
            cleanup();
            return Err(text(&o));
        }
        args.extend([format!("--git-dir={}", gd.display()), format!("--work-tree={}", dir.display())]);
        args.extend(["-c".into(), "core.bare=false".into()]);
    } else {
        args.extend(["-C".into(), dir.to_string_lossy().into_owned()]);
        p.has_commits = git_run(dir, &["rev-parse", "--verify", "-q", "HEAD"], false).is_ok();
        p.remote = git_run(dir, &["remote", "get-url", "origin"], false).ok().map(|s| git::sanitize_remote(s.trim()));
        p.branch = git_run(dir, &["branch", "--show-current"], false).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    }
    args.extend(["status".into(), "--porcelain=v1".into(), "-z".into(), "-uall".into()]);
    let o = run(Path::new("git"), &args, Some(dir), LOCAL_TIMEOUT);
    cleanup();
    let o = o?;
    if !o.status.success() {
        return Err(text(&o));
    }
    let files = git::parse_porcelain_v1_z(&String::from_utf8_lossy(&o.stdout));
    p.total = files.len();
    for f in &files {
        if f.status == "D" {
            continue;
        }
        if let Ok(m) = std::fs::metadata(dir.join(&f.path)) {
            p.total_bytes += m.len();
            if m.len() > WARN_SIZE {
                p.large.push(LargeFile { path: f.path.clone(), size: m.len() });
            }
        }
    }
    p.large.sort_by(|a, b| b.size.cmp(&a.size));
    p.files = files.into_iter().take(500).collect();
    Ok(p)
}

fn commit_all(dir: &Path, message: &str) -> Result<bool, String> {
    let msg = message.trim();
    if msg.is_empty() {
        return Err("请填写提交说明".into());
    }
    ensure_identity(dir)?;
    let pf = pending_files(dir, None)?;
    if let Some(big) = pf.large.iter().find(|f| f.size > MAX_SIZE) {
        return Err(format!("文件 {} 超过 100 MB，GitHub 会拒收。请把它加入 .gitignore 后再提交", big.path));
    }
    if pf.total == 0 {
        return Ok(false);
    }
    git_run(dir, &["add", "-A"], false)?;
    git_run(dir, &["commit", "-q", "-m", msg], false)?;
    Ok(true)
}

fn has_upstream(dir: &Path) -> bool {
    git_run(dir, &["rev-parse", "--abbrev-ref", "--symbolic-full-name", "@{u}"], false).is_ok()
}

pub fn push(dir: &Path) -> Result<String, String> {
    if git_run(dir, &["remote", "get-url", "origin"], false).is_err() {
        return Err("这个项目还没有关联远程仓库，请先“上传到 GitHub”".into());
    }
    if git_run(dir, &["branch", "--show-current"], false).map(|s| s.trim().is_empty()).unwrap_or(true) {
        return Err("当前不在任何分支上（分离的 HEAD），无法推送".into());
    }
    if has_upstream(dir) {
        git_run(dir, &["push"], true)?;
    } else {
        git_run(dir, &["push", "-u", "origin", "HEAD"], true)?;
    }
    Ok("已推送到 GitHub".into())
}

pub fn pull(dir: &Path) -> Result<String, String> {
    if !has_upstream(dir) {
        return Err("当前分支没有对应的远程分支，无法拉取".into());
    }
    let out = git_run(dir, &["pull", "--ff-only", "--no-rebase"], true)?;
    Ok(if out.contains("Already up to date") || out.contains("已经是最新") { "已经是最新".into() } else { "已拉取最新代码".into() })
}

pub fn fetch(dir: &Path) -> Result<(), String> {
    git_run(dir, &["fetch", "--prune", "origin"], true).map(|_| ())
}

pub fn commit_and_push(dir: &Path, message: &str, do_push: bool) -> Result<String, String> {
    let committed = commit_all(dir, message)?;
    if !do_push {
        return Ok(if committed { "已提交".into() } else { "没有需要提交的改动".into() });
    }
    match push(dir) {
        Ok(_) => Ok(if committed { "已提交并推送到 GitHub".into() } else { "没有新改动，已推送之前的提交".into() }),
        Err(e) if committed => Err(format!("已经在本地提交，但推送失败：{e}")),
        Err(e) => Err(e),
    }
}

#[derive(Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct PublishOptions {
    pub repo_name: String,
    #[serde(default)]
    pub description: String,
    pub private: bool,
    pub message: String,
    pub write_gitignore: bool,
}

/// 上传到 GitHub：必要时 git init、生成 .gitignore、提交全部文件，然后创建远程仓库并推送。
pub fn publish(dir: &Path, stacks: &[String], o: &PublishOptions) -> Result<String, String> {
    if !valid_repo_name(&o.repo_name) {
        return Err("仓库名只能包含英文字母、数字、- _ .".into());
    }
    if dir.join(".git").exists() && git_run(dir, &["remote", "get-url", "origin"], false).is_ok() {
        return Err("这个项目已经关联了远程仓库 origin".into());
    }
    let created_git = !dir.join(".git").exists();
    let created_ignore = o.write_gitignore && !dir.join(".gitignore").exists();
    let undo_local = || {
        if created_git {
            let _ = std::fs::remove_dir_all(dir.join(".git"));
        }
        if created_ignore {
            let _ = std::fs::remove_file(dir.join(".gitignore"));
        }
    };
    let step = || -> Result<(), String> {
        if created_git {
            git_run(dir, &["init", "-q", "-b", "main"], false)?;
        }
        if created_ignore {
            std::fs::write(dir.join(".gitignore"), gitignore_template(stacks)).map_err(|e| format!("写入 .gitignore 失败：{e}"))?;
        }
        let has_commits = git_run(dir, &["rev-parse", "--verify", "-q", "HEAD"], false).is_ok();
        let committed = commit_all(dir, &o.message)?;
        if !has_commits && !committed {
            return Err("项目里没有任何文件可以提交".into());
        }
        Ok(())
    };
    if let Err(e) = step() {
        undo_local();
        return Err(e);
    }
    // 本地已经准备好；从这里开始失败不回滚本地提交，只报告
    let vis = if o.private { "--private" } else { "--public" };
    let dir_s = dir.to_string_lossy().into_owned();
    let mut args = vec!["repo", "create", o.repo_name.as_str(), vis, "--source", dir_s.as_str(), "--remote", "origin"];
    if !o.description.trim().is_empty() {
        args.extend(["--description", o.description.trim()]);
    }
    gh(&args, Some(dir), NET_TIMEOUT).map_err(|e| format!("创建 GitHub 仓库失败（本地提交已保留）：{e}"))?;
    push(dir).map_err(|e| format!("仓库已创建，但推送失败：{e}"))?;
    Ok("已上传到 GitHub".into())
}

/// 远程地址对应的网页地址（只支持 github.com）。
pub fn web_url(remote: &str) -> Option<String> {
    let (host, owner) = git::parse_remote(remote)?;
    if host != "github.com" {
        return None;
    }
    let name = remote.trim().trim_end_matches('/').trim_end_matches(".git").rsplit(['/', ':']).next()?.to_string();
    Some(format!("https://github.com/{owner}/{name}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        assert!(valid_repo_name("shop-admin_1.0"));
        assert!(!valid_repo_name("商城"));
        assert!(!valid_repo_name("a b"));
        assert!(!valid_repo_name(".."));
        assert!(valid_full_name("HEYD66/repo"));
        assert!(!valid_full_name("a/b/c"));
        assert!(!valid_full_name("--upload-pack=x/y"));
        assert_eq!(suggest_repo_name("商城后台 v2"), "v2");
        assert_eq!(suggest_repo_name("My Tool (new)"), "My-Tool-new");
        assert_eq!(suggest_repo_name("中文"), "my-project");
    }

    #[test]
    fn urls() {
        assert_eq!(web_url("https://github.com/me/repo.git").as_deref(), Some("https://github.com/me/repo"));
        assert_eq!(web_url("git@github.com:me/repo.git").as_deref(), Some("https://github.com/me/repo"));
        assert_eq!(web_url("https://gitlab.com/me/repo.git"), None);
    }

    #[test]
    fn device_code() {
        assert_eq!(parse_device_code("! First copy your one-time code: C6F2-802A").as_deref(), Some("C6F2-802A"));
        assert_eq!(parse_device_code("! First copy your one-time code: AB12-CD34 (expires)").as_deref(), Some("AB12-CD34"));
        assert_eq!(parse_device_code("Press Enter to open https://github.com/login/device"), None);
        assert_eq!(parse_device_code("one-time code:"), None);
    }

    #[test]
    fn explain_errors() {
        assert!(explain("! [rejected] main -> main (fetch first)").starts_with("远程有"));
        assert!(explain("fatal: Not possible to fast-forward, aborting.").contains("分叉"));
        assert_eq!(explain("something odd"), "something odd");
    }

    #[test]
    fn gitignore_by_stack() {
        let t = gitignore_template(&["Node".into(), "Python".into()]);
        assert!(t.contains("node_modules/") && t.contains(".venv/"));
        assert_eq!(t.matches(".env\n").count(), 1);
    }

    fn git_ok(d: &Path, args: &[&str]) {
        git_run(d, args, false).unwrap();
    }

    #[test]
    fn pending_preview_does_not_touch_project() {
        if git::git_version().is_none() {
            return;
        }
        let t = tempfile::tempdir().unwrap();
        let d = t.path();
        std::fs::create_dir_all(d.join("node_modules/x")).unwrap();
        std::fs::write(d.join("node_modules/x/i.js"), "x").unwrap();
        std::fs::write(d.join("index.js"), "1").unwrap();
        // 非仓库：预览不创建 .git
        let p = pending_files(d, None).unwrap();
        assert!(!p.is_repo);
        assert_eq!(p.total, 2);
        assert!(!d.join(".git").exists());
        let p = pending_files(d, Some(&gitignore_template(&["Node".into()]))).unwrap();
        assert_eq!(p.total, 1);
        assert_eq!(p.files[0].path, "index.js");
    }

    /// 用本地裸仓库当作“远程”，测试提交、推送、拉取（不访问网络）。
    #[test]
    fn commit_push_pull_with_local_remote() {
        if git::git_version().is_none() {
            return;
        }
        let t = tempfile::tempdir().unwrap();
        let remote = t.path().join("remote.git");
        let a = t.path().join("a");
        let b = t.path().join("b");
        std::fs::create_dir_all(&a).unwrap();
        run(Path::new("git"), &["init".into(), "-q".into(), "--bare".into(), "-b".into(), "main".into(), remote.to_string_lossy().into()], None, LOCAL_TIMEOUT).unwrap();
        git_ok(&a, &["init", "-q", "-b", "main"]);
        git_ok(&a, &["config", "user.name", "t"]);
        git_ok(&a, &["config", "user.email", "t@e"]);
        git_ok(&a, &["remote", "add", "origin", &remote.to_string_lossy()]);
        std::fs::write(a.join("x.txt"), "1").unwrap();
        assert_eq!(commit_and_push(&a, "第一次", true).unwrap(), "已提交并推送到 GitHub");
        assert!(has_upstream(&a));
        assert_eq!(commit_and_push(&a, "空", false).unwrap(), "没有需要提交的改动");

        git_ok(t.path(), &["clone", "-q", &remote.to_string_lossy(), &b.to_string_lossy()]);
        git_ok(&b, &["config", "user.name", "t"]);
        git_ok(&b, &["config", "user.email", "t@e"]);
        std::fs::write(b.join("y.txt"), "2").unwrap();
        commit_and_push(&b, "来自 b", true).unwrap();

        // a 落后，推送新提交会被拒绝并给出中文提示
        std::fs::write(a.join("z.txt"), "3").unwrap();
        let e = commit_and_push(&a, "来自 a", true).unwrap_err();
        assert!(e.contains("已经在本地提交") && e.contains("拉取"), "{e}");
        // 已分叉：快进拉取失败
        let e = pull(&a).unwrap_err();
        assert!(e.contains("分叉"), "{e}");
        // b 端没有新提交时拉取是最新
        assert_eq!(pull(&b).unwrap(), "已经是最新");
    }

    #[test]
    fn identity_missing_detected() {
        if git::git_version().is_none() {
            return;
        }
        let t = tempfile::tempdir().unwrap();
        git_ok(t.path(), &["init", "-q"]);
        // 仓库级配置为空字符串，模拟没有身份
        git_ok(t.path(), &["config", "user.name", ""]);
        std::fs::write(t.path().join("a"), "1").unwrap();
        assert_eq!(commit_all(t.path(), "m").unwrap_err(), "IDENTITY_MISSING");
    }
}
