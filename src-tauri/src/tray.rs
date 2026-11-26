//! 系统托盘、全局快捷键和窗口显示控制。

use std::sync::atomic::{AtomicBool, Ordering};

use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, Theme, WebviewUrl, WebviewWindowBuilder};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};

pub fn show_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
    }
}

/// 呼出或隐藏快速搜索小窗。
/// 小窗第一次用到时才创建（省下启动时常驻的一个 WebView2 渲染进程），之后隐藏复用，不再销毁。
pub fn show_quick(app: &AppHandle) {
    let Some(w) = app.get_webview_window("quick") else {
        // 连按两次快捷键时只创建一次
        static CREATING: AtomicBool = AtomicBool::new(false);
        if CREATING.swap(true, Ordering::SeqCst) {
            return;
        }
        // Tauri 文档：Windows 上在事件回调里同步创建窗口可能死锁，放到单独线程里创建
        let app = app.clone();
        std::thread::spawn(move || {
            if let Err(e) = create_quick(&app) {
                eprintln!("创建快速搜索窗口失败：{e}");
            }
            CREATING.store(false, Ordering::SeqCst);
        });
        return;
    };
    if w.is_visible().unwrap_or(false) {
        let _ = w.hide();
        return;
    }
    let _ = w.center();
    let _ = w.show();
    let _ = w.set_focus();
    let _ = app.emit_to("quick", "quick-shown", ());
}

/// 以隐藏状态创建小窗。页面渲染完成后由前端（QuickSearch）自己 show + focus，避免先闪一下白底。
fn create_quick(app: &AppHandle) -> tauri::Result<()> {
    let st = app.state::<crate::commands::AppState>();
    let theme = st.db.lock().ok().and_then(|c| crate::db::get_settings(&c).ok()).map(|s| s.theme);
    let dark = crate::appearance::effective_dark(theme.as_deref().unwrap_or("system"));
    WebviewWindowBuilder::new(app, "quick", WebviewUrl::default())
        .title("快速搜索")
        .inner_size(640.0, 420.0)
        .visible(false)
        .decorations(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .resizable(false)
        .center()
        .theme(Some(if dark { Theme::Dark } else { Theme::Light }))
        .build()?;
    Ok(())
}

#[derive(serde::Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct QuitInfo {
    tasks: usize,
    unsaved: usize,
    ssh_sessions: usize,
}

/// 退出程序。有后台任务（如上传 Release）、编辑器未保存文件或活跃 SSH 会话时，先显示主窗口让用户确认。
pub fn request_quit(app: &AppHandle) {
    let st = app.state::<crate::commands::AppState>();
    let ssh_sessions = app
        .try_state::<crate::servers::api::ServerState>()
        .map(|s| s.active_session_count())
        .unwrap_or(0);
    let info = QuitInfo {
        tasks: st.tasks.running_count(),
        unsaved: st.unsaved.load(std::sync::atomic::Ordering::SeqCst),
        ssh_sessions,
    };
    if info.tasks == 0 && info.unsaved == 0 && info.ssh_sessions == 0 {
        app.exit(0);
        return;
    }
    show_main(app);
    let _ = app.emit_to("main", "confirm-quit", info);
}

pub fn setup_tray(app: &AppHandle) -> tauri::Result<()> {
    let show = MenuItem::with_id(app, "show", "显示主窗口", true, None::<&str>)?;
    let quick = MenuItem::with_id(app, "quick", "快速搜索", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "退出", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&show, &quick, &quit])?;
    let mut b = TrayIconBuilder::with_id("main-tray")
        .tooltip("项目管理器")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, e| match e.id.as_ref() {
            "show" => show_main(app),
            "quick" => show_quick(app),
            "quit" => request_quit(app),
            _ => {}
        })
        .on_tray_icon_event(|tray, e| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
                show_main(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        b = b.icon(icon.clone());
    }
    b.build(app)?;
    Ok(())
}

/// 注册（或重新注册）呼出快速搜索窗口的全局快捷键。空字符串表示不使用快捷键。
pub fn register_shortcut(app: &AppHandle, shortcut: &str) -> Result<(), String> {
    let gs = app.global_shortcut();
    gs.unregister_all().map_err(|e| e.to_string())?;
    let shortcut = shortcut.trim();
    if shortcut.is_empty() {
        return Ok(());
    }
    gs.on_shortcut(shortcut, |app, _sc, ev| {
        if ev.state == ShortcutState::Pressed {
            show_quick(app);
        }
    })
    .map_err(|e| format!("无法注册全局快捷键 {shortcut}（可能格式不对，或已被其他程序占用）：{e}"))
}
