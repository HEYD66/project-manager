//! 卸载：一律交给组件自己的卸载途径（系统卸载程序、Python 安装管理器、VS Installer、rustup），不直接删安装目录。

use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::Duration;

use windows_sys::Win32::Foundation::CloseHandle;
use windows_sys::Win32::System::Threading::{WaitForSingleObject, INFINITE};
use windows_sys::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

use super::inventory::{env_var, uninstall_key_exists, VS_INSTALLER};
use super::{Inst, Route};
use crate::util::display_path;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;
/// 用户在 UAC 提示里点了“否”
const ERROR_CANCELLED: i32 = 1223;

fn wide(s: &OsStr) -> Vec<u16> {
    s.encode_wide().chain(std::iter::once(0)).collect()
}

/// 拆开注册表里的卸载命令。路径可能带引号、可能有空格却没加引号，也可能只写了程序名（MsiExec.exe）。
pub fn split_command(cmd: &str, is_file: impl Fn(&Path) -> bool) -> Option<(PathBuf, String)> {
    let c = cmd.trim();
    if c.is_empty() {
        return None;
    }
    if let Some(rest) = c.strip_prefix('"') {
        let end = rest.find('"')?;
        return Some((PathBuf::from(&rest[..end]), rest[end + 1..].trim().to_string()));
    }
    // 没加引号：取最短的、确实存在的那个文件
    for (i, _) in c.match_indices(' ') {
        if is_file(Path::new(&c[..i])) {
            return Some((PathBuf::from(&c[..i]), c[i + 1..].trim().to_string()));
        }
    }
    if is_file(Path::new(c)) {
        return Some((PathBuf::from(c), String::new()));
    }
    let (p, a) = c.split_once(' ').unwrap_or((c, ""));
    Some((PathBuf::from(p), a.trim().to_string()))
}

/// MsiExec 的 /I{产品码} 打开的是“修改/修复/删除”向导，换成 /X{产品码} 直接卸载
pub fn msi_args(prog: &Path, args: &str) -> String {
    if !prog.file_stem().is_some_and(|s| s.eq_ignore_ascii_case("msiexec")) {
        return args.to_string();
    }
    args.split(' ')
        .map(|a| match a.get(..2) {
            Some("/I" | "/i") if a[2..].starts_with('{') => format!("/X{}", &a[2..]),
            _ => a.to_string(),
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// 用 ShellExecuteEx 运行，需要管理员权限的程序会弹 UAC。`wait` 为真时等它结束。
/// 返回 false 表示用户在 UAC 里点了“否”。
fn shell_run(prog: &Path, args: &str, wait: bool) -> Result<bool, String> {
    let (file, params, verb) = (wide(prog.as_os_str()), wide(OsStr::new(args)), wide(OsStr::new("open")));
    // SAFETY: 全零是 SHELLEXECUTEINFOW 的合法初始值；字符串缓冲区活到调用结束
    let mut info: SHELLEXECUTEINFOW = unsafe { std::mem::zeroed() };
    info.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
    info.fMask = SEE_MASK_NOCLOSEPROCESS;
    info.lpVerb = verb.as_ptr();
    info.lpFile = file.as_ptr();
    info.lpParameters = params.as_ptr();
    info.nShow = SW_SHOWNORMAL;
    if unsafe { ShellExecuteExW(&mut info) } == 0 {
        let e = std::io::Error::last_os_error();
        if e.raw_os_error() == Some(ERROR_CANCELLED) {
            return Ok(false);
        }
        return Err(format!("打不开 {}：{e}", display_path(prog)));
    }
    if !info.hProcess.is_null() {
        unsafe {
            if wait {
                WaitForSingleObject(info.hProcess, INFINITE);
            }
            CloseHandle(info.hProcess);
        }
    }
    Ok(true)
}

/// 卸载一个组件：运行它的卸载途径，等结束后看它还在不在。返回 true 表示已经没了。
/// VS Installer 只负责打开（用户在里面改完再重新扫描），返回 false。
pub fn uninstall(i: &Inst) -> Result<bool, String> {
    match i.uninstall.as_ref().ok_or("这一项没有卸载途径")? {
        Route::Uninstaller { command, machine, wow32, key } => {
            let (prog, args) = split_command(command, |p| p.is_file()).ok_or("注册表里的卸载命令是空的")?;
            if !shell_run(&prog, &msi_args(&prog, &args), true)? {
                return Ok(false);
            }
            // 有的卸载程序把自己复制到临时目录再运行，原来的进程马上就退出了，所以多看几秒
            for _ in 0..12 {
                if !uninstall_key_exists(*machine, *wow32, key) {
                    return Ok(true);
                }
                thread::sleep(Duration::from_millis(500));
            }
            Ok(false)
        }
        Route::Pymanager { tag } => {
            let local = env_var("LOCALAPPDATA").ok_or("找不到 LOCALAPPDATA")?;
            let pm = Path::new(&local).join(r"Microsoft\WindowsApps\pymanager.exe");
            let st = Command::new(&pm)
                .args(["uninstall", "-y", tag])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .creation_flags(CREATE_NO_WINDOW)
                .status()
                .map_err(|e| format!("运行 pymanager 失败：{e}"))?;
            if i.path.exists() && !st.success() {
                return Err(format!("pymanager uninstall {tag} 出错了（返回 {}）", st.code().unwrap_or(-1)));
            }
            Ok(!i.path.exists())
        }
        Route::VsInstaller => {
            shell_run(Path::new(VS_INSTALLER), "", false)?;
            Ok(false)
        }
        Route::Rustup => {
            let rustup = i.bins.first().map(|b| b.join("rustup.exe")).ok_or("找不到 rustup")?;
            // rustup 会在控制台里问“确定吗”，所以开一个新窗口
            Command::new(&rustup)
                .args(["self", "uninstall"])
                .creation_flags(CREATE_NEW_CONSOLE)
                .status()
                .map_err(|e| format!("运行 rustup 失败：{e}"))?;
            Ok(!rustup.exists())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_uninstall_commands() {
        let files = [r"C:\Program Files\Foo App\unins000.exe", r"D:\Android-studio\uninstall.exe"];
        let is_file = |p: &Path| files.iter().any(|f| Path::new(f) == p);
        let s = |c: &str| split_command(c, is_file).map(|(p, a)| (p.display().to_string(), a));
        let pair = |p: &str, a: &str| Some((p.to_string(), a.to_string()));
        assert_eq!(s(r#""C:\Program Files\Foo App\unins000.exe" /SILENT"#), pair(r"C:\Program Files\Foo App\unins000.exe", "/SILENT"));
        assert_eq!(s(r"C:\Program Files\Foo App\unins000.exe /SILENT"), pair(r"C:\Program Files\Foo App\unins000.exe", "/SILENT"));
        assert_eq!(s(r"D:\Android-studio\uninstall.exe"), pair(r"D:\Android-studio\uninstall.exe", ""));
        assert_eq!(s("MsiExec.exe /I{1E3D2A6F-0000-4000-8000-000000000000}"), pair("MsiExec.exe", "/I{1E3D2A6F-0000-4000-8000-000000000000}"));
        assert_eq!(s(r#""C:\x.exe"#), None);
        assert_eq!(s("  "), None);
    }

    #[test]
    fn msiexec_install_becomes_uninstall() {
        let m = Path::new("MsiExec.exe");
        assert_eq!(msi_args(m, "/I{ABC} /qb"), "/X{ABC} /qb");
        assert_eq!(msi_args(m, "/i{ABC}"), "/X{ABC}");
        assert_eq!(msi_args(m, "/X{ABC}"), "/X{ABC}");
        assert_eq!(msi_args(Path::new(r"C:\Windows\System32\msiexec.exe"), "/I{ABC}"), "/X{ABC}");
        assert_eq!(msi_args(Path::new(r"C:\a\setup.exe"), "/I{ABC}"), "/I{ABC}");
    }
}
