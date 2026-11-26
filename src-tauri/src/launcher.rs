//! 用外部程序打开项目：解析参数模板、定位程序、启动进程。

use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::db::Launcher;
use crate::util::{CREATE_NEW_CONSOLE, CREATE_NO_WINDOW};

/// 把参数模板拆成参数数组。空白分隔，双引号可以把含空格的内容括成一个参数。
/// `{path}` 在每个参数内替换为项目路径，路径本身不会再被拆分，也不经过 shell。
pub fn parse_args(template: &str, path: &str) -> Result<Vec<String>, String> {
    let mut args = vec![];
    let mut cur = String::new();
    let mut in_quote = false;
    let mut has_token = false;
    for ch in template.chars() {
        match ch {
            '"' => {
                in_quote = !in_quote;
                has_token = true;
            }
            c if c.is_whitespace() && !in_quote => {
                if has_token {
                    args.push(std::mem::take(&mut cur));
                    has_token = false;
                }
            }
            c => {
                cur.push(c);
                has_token = true;
            }
        }
    }
    if in_quote {
        return Err("参数模板中的引号没有闭合".into());
    }
    if has_token {
        args.push(cur);
    }
    Ok(args.into_iter().map(|a| a.replace("{path}", path)).collect())
}

/// 在 PATH 和常见安装位置里查找程序。
/// 找到的如果是 `bin\xxx.cmd` 这类启动脚本，会尝试向上找到同名的 `.exe`，避免弹出控制台。
pub fn resolve_program(program: &str) -> Result<PathBuf, String> {
    let program = program.trim().trim_matches('"');
    let p = Path::new(program);
    if p.is_absolute() {
        return if p.symlink_metadata().is_ok() {
            Ok(p.to_path_buf())
        } else {
            Err(format!("找不到程序：{program}"))
        };
    }
    if program.contains(['\\', '/']) {
        return Err(format!("程序路径必须是绝对路径：{program}"));
    }
    let stem = Path::new(program)
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| program.to_string());
    for c in known_locations(&stem.to_lowercase()) {
        if c.is_file() {
            return Ok(c);
        }
    }
    let has_ext = Path::new(program).extension().is_some();
    let exts: Vec<String> = if has_ext {
        vec![String::new()]
    } else {
        std::env::var("PATHEXT")
            .unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".into())
            .split(';')
            .filter(|s| !s.is_empty())
            .map(|s| s.to_lowercase())
            .collect()
    };
    let path_var = std::env::var_os("PATH").unwrap_or_default();
    for dir in std::env::split_paths(&path_var) {
        for ext in &exts {
            let cand = dir.join(format!("{program}{ext}"));
            // WindowsApps 下的应用别名（如 wt.exe）是特殊的重解析点，用 symlink_metadata 判断
            if cand.symlink_metadata().is_ok() {
                if ext == ".cmd" || ext == ".bat" {
                    if let Some(exe) = exe_near_script(&cand, &stem) {
                        return Ok(exe);
                    }
                }
                return Ok(cand);
            }
        }
    }
    Err(format!("找不到程序“{program}”。请在 设置 → 打开方式 中填写它的完整路径。"))
}

fn known_locations(stem: &str) -> Vec<PathBuf> {
    let local = std::env::var("LOCALAPPDATA").unwrap_or_default();
    let pf = std::env::var("ProgramFiles").unwrap_or_default();
    let mut v = vec![];
    match stem {
        "code" => {
            v.push(PathBuf::from(&local).join(r"Programs\Microsoft VS Code\Code.exe"));
            v.push(PathBuf::from(&pf).join(r"Microsoft VS Code\Code.exe"));
        }
        "kiro" => {
            v.push(PathBuf::from(&local).join(r"Programs\Kiro\Kiro.exe"));
            v.push(PathBuf::from(&pf).join(r"Kiro\Kiro.exe"));
        }
        "cursor" => {
            v.push(PathBuf::from(&local).join(r"Programs\cursor\Cursor.exe"));
        }
        _ => {}
    }
    v
}

/// `D:\Kiro\bin\kiro.cmd` → `D:\Kiro\Kiro.exe`；向上最多找 3 层。
fn exe_near_script(script: &Path, stem: &str) -> Option<PathBuf> {
    let mut dir = script.parent()?;
    for _ in 0..3 {
        dir = dir.parent()?;
        if let Ok(rd) = std::fs::read_dir(dir) {
            for e in rd.flatten() {
                let name = e.file_name().to_string_lossy().to_lowercase();
                if name == format!("{}.exe", stem.to_lowercase()) {
                    return Some(e.path());
                }
            }
        }
    }
    None
}

/// 用指定的打开方式打开项目目录。`explorer` 由调用方用系统 Shell 处理。
pub fn launch(l: &Launcher, project_path: &Path) -> Result<(), String> {
    if !project_path.is_dir() {
        return Err(format!("项目路径不存在：{}", project_path.display()));
    }
    let program = resolve_program(&l.program)?;
    let path_str = project_path.to_string_lossy();
    let args = parse_args(&l.args, &path_str)?;
    let flags = if l.terminal { CREATE_NEW_CONSOLE } else { CREATE_NO_WINDOW };
    Command::new(&program)
        .args(&args)
        .current_dir(project_path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(flags)
        .spawn()
        .map_err(|e| format!("启动 {} 失败：{e}", program.display()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn args_with_spaces_and_chinese() {
        let p = r#"D:\我的 项目\a"b"#;
        assert_eq!(parse_args("\"{path}\"", p).unwrap(), vec![p.to_string()]);
        assert_eq!(parse_args("-d \"{path}\"", p).unwrap(), vec!["-d".to_string(), p.to_string()]);
        assert_eq!(
            parse_args("--new-window {path} --goto", p).unwrap(),
            vec!["--new-window".to_string(), p.to_string(), "--goto".to_string()]
        );
        assert_eq!(parse_args("", p).unwrap(), Vec::<String>::new());
        assert_eq!(parse_args("\"\"", p).unwrap(), vec![String::new()]);
        assert!(parse_args("\"{path}", p).is_err());
    }

    #[test]
    fn resolve_missing_program() {
        let e = resolve_program("definitely-not-a-real-program-xyz").unwrap_err();
        assert!(e.contains("找不到程序"));
        assert!(resolve_program(r"C:\nope\nope.exe").is_err());
        assert!(resolve_program(r"rel\path.exe").is_err());
    }

    #[test]
    fn resolve_cmd_script_to_exe() {
        let t = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(t.path().join("bin")).unwrap();
        std::fs::write(t.path().join("bin").join("tool.cmd"), "@echo off").unwrap();
        std::fs::write(t.path().join("Tool.exe"), "").unwrap();
        let exe = exe_near_script(&t.path().join("bin").join("tool.cmd"), "tool").unwrap();
        assert!(exe.to_string_lossy().ends_with("Tool.exe"));
    }

    #[test]
    fn resolve_powershell() {
        assert!(resolve_program("powershell.exe").is_ok());
    }
}
