//! Windows API 的薄封装：注册表读写、exe 的版本信息、通知其他程序环境变量变了。

use std::path::Path;

use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegDeleteKeyValueW, RegEnumKeyExW, RegGetValueW, RegOpenKeyExW, RegSetKeyValueW, HKEY, HKEY_CURRENT_USER,
    HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_32KEY, KEY_WOW64_64KEY, REG_EXPAND_SZ, REG_SZ, RRF_NOEXPAND, RRF_RT_REG_DWORD,
    RRF_RT_REG_EXPAND_SZ, RRF_RT_REG_SZ, RRF_SUBKEY_WOW6432KEY, RRF_SUBKEY_WOW6464KEY,
};

/// 注册表位置：当前用户、本机（64 位视图）、本机的 32 位视图（WOW6432Node）
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Hive {
    User,
    Machine,
    Machine32,
}

impl Hive {
    fn root(self) -> HKEY {
        match self {
            Hive::User => HKEY_CURRENT_USER,
            _ => HKEY_LOCAL_MACHINE,
        }
    }
    fn get_flag(self) -> u32 {
        match self {
            Hive::User => 0,
            Hive::Machine => RRF_SUBKEY_WOW6464KEY,
            Hive::Machine32 => RRF_SUBKEY_WOW6432KEY,
        }
    }
    fn open_flag(self) -> u32 {
        match self {
            Hive::User => 0,
            Hive::Machine => KEY_WOW64_64KEY,
            Hive::Machine32 => KEY_WOW64_32KEY,
        }
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// 读字符串值，不展开 %变量%。返回值和它是不是 REG_EXPAND_SZ。
pub fn get_str(hive: Hive, sub: &str, value: &str) -> Option<(String, bool)> {
    let (sub_w, val_w) = (wide(sub), wide(value));
    let flags = RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ | RRF_NOEXPAND | hive.get_flag();
    let mut kind = 0u32;
    let mut len = 0u32;
    let r = unsafe { RegGetValueW(hive.root(), sub_w.as_ptr(), val_w.as_ptr(), flags, &mut kind, std::ptr::null_mut(), &mut len) };
    if r != 0 {
        return None;
    }
    let mut buf = vec![0u16; len as usize / 2 + 1];
    len = (buf.len() * 2) as u32;
    let r = unsafe { RegGetValueW(hive.root(), sub_w.as_ptr(), val_w.as_ptr(), flags, &mut kind, buf.as_mut_ptr() as *mut _, &mut len) };
    if r != 0 {
        return None;
    }
    let n = (len as usize / 2).min(buf.len());
    let s = String::from_utf16_lossy(&buf[..n]);
    Some((s.trim_end_matches('\0').to_string(), kind == REG_EXPAND_SZ))
}

/// 读字符串值（不关心类型）
pub fn get_string(hive: Hive, sub: &str, value: &str) -> Option<String> {
    get_str(hive, sub, value).map(|(s, _)| s).filter(|s| !s.is_empty())
}

pub fn get_dword(hive: Hive, sub: &str, value: &str) -> Option<u32> {
    let (sub_w, val_w) = (wide(sub), wide(value));
    let mut dw = 0u32;
    let mut len = 4u32;
    let r = unsafe {
        RegGetValueW(hive.root(), sub_w.as_ptr(), val_w.as_ptr(), RRF_RT_REG_DWORD | hive.get_flag(), std::ptr::null_mut(), &mut dw as *mut u32 as *mut _, &mut len)
    };
    (r == 0).then_some(dw)
}

/// 列出子键名
pub fn subkeys(hive: Hive, sub: &str) -> Vec<String> {
    let sub_w = wide(sub);
    let mut key: HKEY = std::ptr::null_mut();
    let r = unsafe { RegOpenKeyExW(hive.root(), sub_w.as_ptr(), 0, KEY_READ | hive.open_flag(), &mut key) };
    if r != 0 {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut buf = [0u16; 512];
    for i in 0.. {
        let mut len = buf.len() as u32;
        let r = unsafe {
            RegEnumKeyExW(key, i, buf.as_mut_ptr(), &mut len, std::ptr::null(), std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut())
        };
        if r != 0 {
            break;
        }
        out.push(String::from_utf16_lossy(&buf[..len as usize]));
    }
    unsafe { RegCloseKey(key) };
    out
}

pub fn key_exists(hive: Hive, sub: &str) -> bool {
    let sub_w = wide(sub);
    let mut key: HKEY = std::ptr::null_mut();
    let r = unsafe { RegOpenKeyExW(hive.root(), sub_w.as_ptr(), 0, KEY_READ | hive.open_flag(), &mut key) };
    if r == 0 {
        unsafe { RegCloseKey(key) };
    }
    r == 0
}

/// 写当前用户的环境变量（`HKCU\Environment`）
pub fn set_user_env(name: &str, value: &str, expand: bool) -> Result<(), String> {
    let (sub_w, name_w, data) = (wide("Environment"), wide(name), wide(value));
    let kind = if expand { REG_EXPAND_SZ } else { REG_SZ };
    let r = unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, sub_w.as_ptr(), name_w.as_ptr(), kind, data.as_ptr() as *const _, (data.len() * 2) as u32) };
    if r == 0 {
        Ok(())
    } else {
        Err(format!("写入环境变量 {name} 失败：{}", std::io::Error::from_raw_os_error(r as i32)))
    }
}

pub fn delete_user_env(name: &str) -> Result<(), String> {
    let (sub_w, name_w) = (wide("Environment"), wide(name));
    let r = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, sub_w.as_ptr(), name_w.as_ptr()) };
    // 2 = 本来就没有
    if r == 0 || r == 2 {
        Ok(())
    } else {
        Err(format!("删除环境变量 {name} 失败：{}", std::io::Error::from_raw_os_error(r as i32)))
    }
}

/// 通知资源管理器等程序环境变量变了，之后新开的终端才会拿到新值。
pub fn broadcast_env_change() {
    use windows_sys::Win32::UI::WindowsAndMessaging::{SendMessageTimeoutW, HWND_BROADCAST, SMTO_ABORTIFHUNG, WM_SETTINGCHANGE};
    let s = wide("Environment");
    let mut result = 0usize;
    unsafe {
        SendMessageTimeoutW(HWND_BROADCAST, WM_SETTINGCHANGE, 0, s.as_ptr() as isize, SMTO_ABORTIFHUNG, 3000, &mut result);
    }
}

/// exe 的版本信息里的 ProductVersion（没有时用数字版本号）
pub fn file_version(path: &Path) -> Option<String> {
    use windows_sys::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW, VS_FIXEDFILEINFO};
    let p = wide(&path.to_string_lossy());
    let mut handle = 0u32;
    let size = unsafe { GetFileVersionInfoSizeW(p.as_ptr(), &mut handle) };
    if size == 0 {
        return None;
    }
    let mut data = vec![0u8; size as usize];
    if unsafe { GetFileVersionInfoW(p.as_ptr(), 0, size, data.as_mut_ptr() as *mut _) } == 0 {
        return None;
    }
    let query = |sub: &str| -> Option<(*const u8, u32)> {
        let s = wide(sub);
        let mut ptr: *mut core::ffi::c_void = std::ptr::null_mut();
        let mut len = 0u32;
        let ok = unsafe { VerQueryValueW(data.as_ptr() as *const _, s.as_ptr(), &mut ptr, &mut len) };
        (ok != 0 && !ptr.is_null() && len > 0).then_some((ptr as *const u8, len))
    };
    if let Some((ptr, len)) = query(r"\VarFileInfo\Translation") {
        if len >= 4 {
            let (lang, cp) = unsafe { (*(ptr as *const u16), *(ptr as *const u16).add(1)) };
            if let Some((sp, sl)) = query(&format!(r"\StringFileInfo\{lang:04x}{cp:04x}\ProductVersion")) {
                let chars = unsafe { std::slice::from_raw_parts(sp as *const u16, sl as usize) };
                let s = String::from_utf16_lossy(chars).trim_end_matches('\0').trim().to_string();
                if !s.is_empty() {
                    return Some(s);
                }
            }
        }
    }
    let (ptr, len) = query("\\")?;
    if (len as usize) < std::mem::size_of::<VS_FIXEDFILEINFO>() {
        return None;
    }
    let fi = unsafe { &*(ptr as *const VS_FIXEDFILEINFO) };
    Some(format!(
        "{}.{}.{}",
        fi.dwProductVersionMS >> 16,
        fi.dwProductVersionMS & 0xffff,
        fi.dwProductVersionLS >> 16
    ))
}
