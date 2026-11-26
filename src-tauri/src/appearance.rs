//! 窗口外观：Windows 11 的 Mica 半透明材质、系统强调色、窗口深浅色。

use serde::Serialize;
use tauri::window::{Effect, EffectState, EffectsBuilder};
use tauri::{AppHandle, Manager, Theme};

/// 读取注册表里的字符串或 DWORD 值。
fn reg_get(key: &str, value: &str) -> Option<RegValue> {
    use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD, RRF_RT_REG_SZ};
    let (root, sub) = match key.split_once('\\') {
        Some(("HKCU", s)) => (HKEY_CURRENT_USER, s),
        Some(("HKLM", s)) => (HKEY_LOCAL_MACHINE, s),
        _ => return None,
    };
    let w = |s: &str| s.encode_utf16().chain(std::iter::once(0)).collect::<Vec<u16>>();
    let (sub_w, val_w) = (w(sub), w(value));
    // 先按 DWORD 读
    let mut dw: u32 = 0;
    let mut len = 4u32;
    let r = unsafe { RegGetValueW(root, sub_w.as_ptr(), val_w.as_ptr(), RRF_RT_REG_DWORD, std::ptr::null_mut(), &mut dw as *mut u32 as *mut _, &mut len) };
    if r == 0 {
        return Some(RegValue::Dword(dw));
    }
    let mut buf = vec![0u16; 256];
    let mut len = (buf.len() * 2) as u32;
    let r = unsafe { RegGetValueW(root, sub_w.as_ptr(), val_w.as_ptr(), RRF_RT_REG_SZ, std::ptr::null_mut(), buf.as_mut_ptr() as *mut _, &mut len) };
    if r == 0 {
        let n = (len as usize / 2).saturating_sub(1);
        return Some(RegValue::Sz(String::from_utf16_lossy(&buf[..n])));
    }
    None
}

enum RegValue {
    Dword(u32),
    Sz(String),
}

/// Windows 11 的内部版本号从 22000 开始。
pub fn windows_build() -> u32 {
    match reg_get(r"HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion", "CurrentBuildNumber") {
        Some(RegValue::Sz(s)) => s.trim().parse().unwrap_or(0),
        Some(RegValue::Dword(d)) => d,
        None => 0,
    }
}

pub fn supports_mica() -> bool {
    windows_build() >= 22000
}

/// DWM 的 AccentColor 是 0xAABBGGRR。
pub fn accent_from_abgr(v: u32) -> String {
    let r = v & 0xff;
    let g = (v >> 8) & 0xff;
    let b = (v >> 16) & 0xff;
    format!("#{r:02x}{g:02x}{b:02x}")
}

/// 系统强调色，读不到时返回 None。
pub fn system_accent() -> Option<String> {
    match reg_get(r"HKCU\Software\Microsoft\Windows\DWM", "AccentColor") {
        Some(RegValue::Dword(v)) => Some(accent_from_abgr(v)),
        _ => None,
    }
}

/// Windows 的“应用模式”是否是深色。读不到时按浅色处理。
/// 不能用网页里的 prefers-color-scheme 判断：窗口主题被程序设置后，它反映的是程序设的值，不是系统的。
pub fn system_dark() -> bool {
    matches!(reg_get(r"HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize", "AppsUseLightTheme"), Some(RegValue::Dword(0)))
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Appearance {
    /// 主窗口是否启用了 Mica（前端据此把背景设为半透明）
    pub mica: bool,
    pub accent: Option<String>,
    pub build: u32,
    pub system_dark: bool,
}

/// 启动时给主窗口加上 Mica；不支持的系统（Windows 10）保持不透明。
pub fn apply_mica(app: &AppHandle) -> bool {
    let Some(w) = app.get_webview_window("main") else { return false };
    if !supports_mica() {
        // 窗口是按透明创建的，不支持 Mica 时给一个不透明的底色，避免透出桌面
        let _ = w.set_background_color(Some(tauri::window::Color(251, 246, 242, 255)));
        return false;
    }
    w.set_effects(EffectsBuilder::new().effect(Effect::Mica).state(EffectState::FollowsWindowActiveState).build()).is_ok()
}

/// 把设置里的主题（light / dark / system）换算成实际的深浅色。
pub fn effective_dark(theme: &str) -> bool {
    match theme {
        "dark" => true,
        "light" => false,
        _ => system_dark(),
    }
}

/// 设置窗口的深浅色（标题栏和 Mica 材质会跟着变）。
/// 总是传明确的深色或浅色：传 None（跟随系统）会让 WebView2 和窗口主题互相触发，页面卡死。
pub fn set_theme(app: &AppHandle, dark: bool, mica: bool) {
    let t = Some(if dark { Theme::Dark } else { Theme::Light });
    for label in ["main", "quick"] {
        if let Some(w) = app.get_webview_window(label) {
            if w.theme().ok() != t {
                let _ = w.set_theme(t);
            }
            if label == "main" && !mica {
                let c = if dark { tauri::window::Color(26, 22, 19, 255) } else { tauri::window::Color(251, 246, 242, 255) };
                let _ = w.set_background_color(Some(c));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accent_conversion() {
        // 0xff d7 78 00 → 蓝色 #0078d7（Windows 默认强调色）
        assert_eq!(accent_from_abgr(0xffd77800), "#0078d7");
        assert_eq!(accent_from_abgr(0x00000000), "#000000");
    }

    #[test]
    fn reads_build_number() {
        assert!(windows_build() > 10000, "应能读到 Windows 版本号");
    }
}
