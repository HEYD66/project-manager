mod appearance;
mod commands;
mod db;
mod editor;
mod envs;
mod fsbrowse;
mod git;
mod github;
mod io;
mod launcher;
mod migration;
mod release;
mod scanner;
mod servers;
mod tasks;
mod tray;
mod util;

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

use tauri::{Manager, WindowEvent};

use commands::AppState;

/// 便携版：数据放在 exe 所在目录下的 `data` 文件夹。
fn data_dir() -> Result<PathBuf, String> {
    let exe = std::env::current_exe().map_err(|e| format!("无法确定程序位置：{e}"))?;
    let dir = exe.parent().ok_or("无法确定程序目录")?.join("data");
    std::fs::create_dir_all(&dir).map_err(|e| writable_hint(&dir, &e.to_string()))?;
    let probe = dir.join(".write-test");
    std::fs::write(&probe, b"ok").map_err(|e| writable_hint(&dir, &e.to_string()))?;
    let _ = std::fs::remove_file(probe);
    Ok(dir)
}

fn writable_hint(dir: &std::path::Path, e: &str) -> String {
    format!(
        "数据目录不可写：{}\n{e}\n\n这是便携版程序，数据保存在程序所在目录。请把程序移到可写的位置（例如 D:\\Tools\\ProjectManager），不要放在 Program Files 下。",
        dir.display()
    )
}

/// 新建 / 克隆项目的默认母文件夹：源码运行时是仓库根目录下的 projects，
/// 便携版是 exe 旁边的 projects。文件夹在第一次创建项目时才建立。
fn projects_dir() -> PathBuf {
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(|p| p.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("."));
    // 源码运行时 exe 在 <仓库>\src-tauri\target\debug 下，向上找到仓库根目录。
    // 不用编译期的 CARGO_MANIFEST_DIR：在中文路径下它会出现乱码。
    if cfg!(debug_assertions) {
        for anc in exe_dir.ancestors() {
            if anc.file_name().is_some_and(|n| n == "src-tauri") {
                if let Some(root) = anc.parent() {
                    return root.join("projects");
                }
            }
        }
    }
    exe_dir.join("projects")
}

fn init_state() -> Result<AppState, String> {
    let dir = data_dir()?;
    let db_path = dir.join("projects.db");
    let conn = db::open(&db_path)?;
    pick_default_launcher(&conn)?;
    Ok(AppState {
        db: Arc::new(Mutex::new(conn)),
        db_path,
        data_dir: dir,
        projects_dir: projects_dir(),
        git_version: git::git_version(),
        scan_cancel: Arc::new(AtomicBool::new(false)),
        migrating: Arc::new(AtomicBool::new(false)),
        net_busy: Arc::new(AtomicBool::new(false)),
        tasks: Arc::new(tasks::Tasks::default()),
        unsaved: std::sync::atomic::AtomicUsize::new(0),
        mica: AtomicBool::new(false),
        login: Mutex::new(None),
        shortcut_error: Mutex::new(None),
    })
}

/// 第一次运行（还没有保存过设置）时，默认打开方式选本机能找到的第一个编辑器。
fn pick_default_launcher(conn: &rusqlite::Connection) -> Result<(), String> {
    let saved: Option<String> = conn
        .query_row("SELECT value FROM settings WHERE key = 'app'", [], |r| r.get(0))
        .ok();
    if saved.is_some() {
        return Ok(());
    }
    let mut s = db::get_settings(conn)?;
    let launchers = db::list_launchers(conn)?;
    s.default_launcher = ["vscode", "kiro"]
        .iter()
        .find(|id| {
            launchers
                .iter()
                .any(|l| &l.id == *id && launcher::resolve_program(&l.program).is_ok())
        })
        .map(|s| s.to_string())
        .unwrap_or_else(|| "explorer".into());
    db::save_settings(conn, &s)
}

fn fatal(msg: &str) -> ! {
    use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};
    eprintln!("{msg}");
    let text: Vec<u16> = msg.encode_utf16().chain(std::iter::once(0)).collect();
    let title: Vec<u16> = "项目管理器".encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        MessageBoxW(std::ptr::null_mut(), text.as_ptr(), title.as_ptr(), MB_OK | MB_ICONERROR);
    }
    std::process::exit(1);
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let state = match init_state() {
        Ok(s) => s,
        Err(e) => fatal(&e),
    };
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .manage(state)
        .manage(envs::api::EnvState::default())
        .manage(servers::api::ServerState::default())
        .setup(|app| {
            tray::setup_tray(app.handle())?;
            let state = app.state::<AppState>();
            let mica = appearance::apply_mica(app.handle());
            state.mica.store(mica, std::sync::atomic::Ordering::SeqCst);
            if let Some(theme) = state.db.lock().ok().and_then(|c| db::get_settings(&c).ok()).map(|s| s.theme) {
                appearance::set_theme(app.handle(), appearance::effective_dark(&theme), mica);
            }
            let shortcut = state.db.lock().ok().and_then(|c| db::get_settings(&c).ok()).map(|s| s.global_shortcut);
            if let Some(sc) = shortcut {
                if let Err(e) = tray::register_shortcut(app.handle(), &sc) {
                    eprintln!("{e}");
                    if let Ok(mut g) = state.shortcut_error.lock() {
                        *g = Some(e);
                    }
                }
            }
            Ok(())
        })
        .on_window_event(|win, ev| {
            if let WindowEvent::CloseRequested { api, .. } = ev {
                match win.label() {
                    "main" => {
                        let to_tray = win
                            .app_handle()
                            .state::<AppState>()
                            .db
                            .lock()
                            .ok()
                            .and_then(|c| db::get_settings(&c).ok())
                            .map(|s| s.close_to_tray)
                            .unwrap_or(true);
                        if to_tray {
                            api.prevent_close();
                            let _ = win.hide();
                        } else {
                            api.prevent_close();
                            tray::request_quit(win.app_handle());
                        }
                    }
                    _ => {
                        api.prevent_close();
                        let _ = win.hide();
                    }
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::app_info,
            commands::list_projects,
            commands::list_projects_quick,
            commands::add_project,
            commands::add_projects,
            commands::update_project,
            commands::batch_update,
            commands::remove_projects,
            commands::relocate_project,
            commands::project_details,
            commands::get_settings,
            commands::save_settings,
            commands::get_scan_roots,
            commands::set_scan_roots,
            commands::list_drives,
            commands::scan,
            commands::cancel_scan,
            commands::refresh_git,
            commands::list_launchers,
            commands::save_launcher,
            commands::delete_launcher,
            commands::check_launcher,
            commands::open_with,
            commands::list_dir,
            commands::open_entry,
            commands::editor_read,
            commands::editor_save,
            commands::editor_create,
            commands::editor_image,
            commands::editor_set_unsaved,
            commands::system_appearance,
            commands::set_window_theme,
            commands::reveal_entry,
            commands::export_json,
            commands::import_preview,
            commands::import_apply,
            commands::plan_migration,
            commands::preview_template,
            commands::execute_migration,
            commands::list_migrations,
            commands::pending_migrations,
            commands::undo_batch,
            commands::resume_migration,
            commands::show_main,
            commands::hide_quick,
            commands::github_account,
            commands::github_login,
            commands::github_logout,
            commands::github_login_cancel,
            commands::git_set_identity,
            commands::github_repos,
            commands::github_clone,
            commands::github_pending,
            commands::github_publish,
            commands::github_sync,
            commands::github_open_web,
            commands::release_info,
            commands::release_set_repo,
            commands::release_create_repo,
            commands::release_start,
            commands::list_tasks,
            commands::cancel_task,
            commands::dismiss_task,
            commands::quit_app,
            commands::file_sizes,
            commands::open_url,
            commands::create_project,
            commands::new_project_root,
            commands::git_log,
            commands::git_commit_detail,
            commands::git_working_changes,
            envs::api::env_scan,
            envs::api::env_sizes,
            envs::api::env_fix_preview,
            envs::api::env_fix_apply,
            envs::api::env_backups,
            envs::api::env_restore,
            envs::api::env_uninstall,
            envs::api::env_clean,
            envs::api::env_reveal,
            envs::api::env_project,
            envs::api::env_project_clean,
            servers::api::server_vault_status,
            servers::api::server_vault_init,
            servers::api::server_vault_unlock,
            servers::api::server_vault_lock,
            servers::api::server_vault_set_idle,
            servers::api::server_vault_change_password,
            servers::api::server_vault_reset,
            servers::api::server_list,
            servers::api::server_save,
            servers::api::server_delete,
            servers::api::server_test,
            servers::api::server_export_json,
            servers::api::server_pick_key_dir,
            servers::api::server_read_key_file,
            servers::api::server_open_external_wt,
            servers::api::server_connect,
            servers::api::server_disconnect,
            servers::api::server_term_write,
            servers::api::server_term_resize,
            servers::api::server_sftp_list,
            servers::api::server_sftp_mkdir,
            servers::api::server_sftp_create_file,
            servers::api::server_sftp_rename,
            servers::api::server_sftp_delete,
            servers::api::server_sftp_chmod,
            servers::api::server_sftp_upload,
            servers::api::server_sftp_download,
            servers::api::server_sftp_cancel_transfer,
            servers::api::server_sftp_read_text,
            servers::api::server_sftp_write_text,
            servers::api::server_monitor_poll,
            servers::api::server_snippet_list,
            servers::api::server_snippet_save,
            servers::api::server_snippet_delete,
            servers::api::server_tunnel_list,
            servers::api::server_tunnel_save,
            servers::api::server_tunnel_delete,
            servers::api::server_tunnel_start,
            servers::api::server_tunnel_stop,
        ])
        .run(tauri::generate_context!())
        .expect("启动 Tauri 应用失败");
}
