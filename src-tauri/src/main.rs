#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod crypto;
mod db;
mod git_ops;

use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;

use rusqlite::Connection;
use serde::Serialize;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, TrayIconBuilder, TrayIconEvent};
use tauri::{Emitter, Manager, State};

use crypto::{count_words, decrypt, encrypt, export_heading, load_or_create_key};
use db::{
    checkpoint, ensure_chapter, get_setting_value, init_db, today_local, update_daily_stats,
    upsert_setting,
};

struct AppState {
    db: Mutex<Connection>,
    key: [u8; 32],
}

#[derive(Serialize)]
struct Chapter {
    id: i64,
    title: String,
    words: i64,
}

#[derive(Serialize)]
struct ChapterBody {
    content: String,
    cursor: i64,
}

#[derive(Serialize)]
struct SaveResult {
    chapter_words: i64,
    today_words: i64,
}

#[derive(Serialize)]
struct DailyStat {
    date: String,
    words: i64,
}

#[derive(Serialize)]
struct GitConfig {
    remote: String,
    has_token: bool,
}

const ALLOWED_SETTINGS: &[&str] = &[
    "font_size",
    "line_height",
    "letter_spacing",
    "font_color",
    "bg_color",
    "font_family",
    "font_bold",
    "font_italic",
    "last_chapter_id",
    "text_alpha",
    "sidebar_hidden",
    "stealth",
];

fn data_dir(app: &tauri::AppHandle) -> PathBuf {
    app.path()
        .app_data_dir()
        .expect("failed to resolve app data dir")
}

fn show_main(app: &tauri::AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.set_skip_taskbar(false);
        let _ = w.set_focus();
    }
}

#[tauri::command]
fn list_chapters(state: State<'_, AppState>) -> Result<Vec<Chapter>, String> {
    let db = state.db.lock().map_err(|e| e.to_string())?;
    let mut stmt = db
        .prepare("SELECT id, title, words FROM chapter ORDER BY sort, id")
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |r| {
            Ok(Chapter {
                id: r.get(0)?,
                title: r.get(1)?,
                words: r.get(2)?,
            })
        })
        .map_err(|e| e.to_string())?;
    rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())
}

#[tauri::command]
fn create_chapter(state: State<'_, AppState>, title: String) -> Result<i64, String> {
    let db = state.db.lock().map_err(|e| e.to_string())?;
    let max_sort: i64 = db
        .query_row("SELECT COALESCE(MAX(sort), 0) FROM chapter", [], |r| r.get(0))
        .unwrap_or(0);
    db.execute(
        "INSERT INTO chapter (title, content, sort, words) VALUES (?1, '', ?2, 0)",
        rusqlite::params![title.as_str(), max_sort + 1],
    )
    .map_err(|e| e.to_string())?;
    Ok(db.last_insert_rowid())
}

#[tauri::command]
fn delete_chapter(state: State<'_, AppState>, id: i64) -> Result<(), String> {
    let db = state.db.lock().map_err(|e| e.to_string())?;
    db.execute("DELETE FROM chapter WHERE id = ?1", [id])
        .map_err(|e| e.to_string())?;
    ensure_chapter(&db)?;
    update_daily_stats(&db)?;
    Ok(())
}

#[tauri::command]
fn rename_chapter(state: State<'_, AppState>, id: i64, title: String) -> Result<(), String> {
    let db = state.db.lock().map_err(|e| e.to_string())?;
    db.execute(
        "UPDATE chapter SET title = ?1 WHERE id = ?2",
        rusqlite::params![title.as_str(), id],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
fn load_chapter(state: State<'_, AppState>, id: i64) -> Result<ChapterBody, String> {
    let db = state.db.lock().map_err(|e| e.to_string())?;
    match db.query_row(
        "SELECT content, cursor FROM chapter WHERE id = ?1",
        [id],
        |r| {
            let enc: String = r.get(0)?;
            let cursor: i64 = r.get(1)?;
            Ok(ChapterBody {
                content: decrypt(&state.key, &enc),
                cursor,
            })
        },
    ) {
        Ok(body) => Ok(body),
        Err(rusqlite::Error::QueryReturnedNoRows) => Ok(ChapterBody {
            content: String::new(),
            cursor: 0,
        }),
        Err(e) => Err(e.to_string()),
    }
}

#[tauri::command]
fn save_chapter(
    state: State<'_, AppState>,
    id: i64,
    content: String,
    cursor: i64,
) -> Result<SaveResult, String> {
    let words = count_words(&content);
    let encrypted = encrypt(&state.key, &content)?;
    let db = state.db.lock().map_err(|e| e.to_string())?;
    db.execute(
        "UPDATE chapter SET content = ?1, words = ?2, cursor = ?3, updated_at = datetime('now') WHERE id = ?4",
        rusqlite::params![encrypted.as_str(), words, cursor.max(0), id],
    )
    .map_err(|e| e.to_string())?;
    let today_words = update_daily_stats(&db)?;
    Ok(SaveResult {
        chapter_words: words,
        today_words,
    })
}

#[tauri::command]
fn get_stats(state: State<'_, AppState>, days: i64) -> Result<Vec<DailyStat>, String> {
    let db = state.db.lock().map_err(|e| e.to_string())?;
    let mut stmt = db
        .prepare("SELECT date, words FROM daily_stats ORDER BY date DESC LIMIT ?1")
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([days], |r| {
            Ok(DailyStat {
                date: r.get(0)?,
                words: r.get(1)?,
            })
        })
        .map_err(|e| e.to_string())?;
    rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())
}

#[tauri::command]
fn get_today_words(state: State<'_, AppState>) -> Result<i64, String> {
    let db = state.db.lock().map_err(|e| e.to_string())?;
    let today = today_local(&db);
    let words: i64 = db
        .query_row(
            "SELECT words FROM daily_stats WHERE date = ?1",
            [today],
            |r| r.get(0),
        )
        .unwrap_or(0);
    Ok(words)
}

#[tauri::command]
fn export_txt(state: State<'_, AppState>, app: tauri::AppHandle) -> Result<String, String> {
    let db = state.db.lock().map_err(|e| e.to_string())?;
    let mut stmt = db
        .prepare("SELECT title, content FROM chapter ORDER BY sort, id")
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
        .map_err(|e| e.to_string())?;

    let mut out = String::new();
    let mut idx = 0usize;
    for row in rows {
        let (title, enc) = row.map_err(|e| e.to_string())?;
        let content = decrypt(&state.key, &enc);
        idx += 1;
        out.push_str(&export_heading(idx, &title));
        out.push_str("\n\n");
        out.push_str(content.trim_end());
        out.push_str("\n\n");
    }

    let dir = app.path().desktop_dir().map_err(|e| e.to_string())?;
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let path = dir.join(format!("小说导出_{}.txt", ts));
    fs::write(&path, out).map_err(|e| e.to_string())?;
    Ok(path.to_string_lossy().to_string())
}

#[tauri::command]
fn set_git_config(
    state: State<'_, AppState>,
    remote: String,
    token: Option<String>,
) -> Result<(), String> {
    let db = state.db.lock().map_err(|e| e.to_string())?;
    upsert_setting(&db, "git_remote", remote.trim())?;
    if let Some(token) = token {
        let token = token.trim();
        if !token.is_empty() {
            let enc_token = encrypt(&state.key, token)?;
            upsert_setting(&db, "git_token", &enc_token)?;
        }
    }
    Ok(())
}

#[tauri::command]
fn get_git_config(state: State<'_, AppState>) -> Result<GitConfig, String> {
    let db = state.db.lock().map_err(|e| e.to_string())?;
    let remote = get_setting_value(&db, "git_remote").unwrap_or_default();
    let has_token = get_setting_value(&db, "git_token").is_some();
    Ok(GitConfig { remote, has_token })
}

#[tauri::command]
fn git_sync(state: State<'_, AppState>, app: tauri::AppHandle) -> Result<String, String> {
    let (remote, token) = {
        let db = state.db.lock().map_err(|e| e.to_string())?;
        checkpoint(&db)?;
        let remote = get_setting_value(&db, "git_remote").ok_or("未配置远程仓库")?;
        let enc = get_setting_value(&db, "git_token").ok_or("未配置访问令牌")?;
        let token = decrypt(&state.key, &enc);
        (remote, token)
    };
    git_ops::sync(&data_dir(&app), &remote, &token)
}

#[tauri::command]
fn get_goal(state: State<'_, AppState>) -> Result<i32, String> {
    let db = state.db.lock().map_err(|e| e.to_string())?;
    let goal: Option<i32> = get_setting_value(&db, "goal")
        .and_then(|s| s.parse().ok());
    Ok(goal.unwrap_or(3000))
}

#[tauri::command]
fn set_goal(state: State<'_, AppState>, goal: i32) -> Result<(), String> {
    if goal <= 0 {
        return Err("目标须为正整数".into());
    }
    let db = state.db.lock().map_err(|e| e.to_string())?;
    upsert_setting(&db, "goal", &goal.to_string())
}

#[tauri::command]
fn set_window_stealth(window: tauri::Window, stealth: bool) -> Result<(), String> {
    window.set_resizable(!stealth).map_err(|e| e.to_string())?;
    window.set_skip_taskbar(stealth).map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
fn minimize_window(window: tauri::Window) -> Result<(), String> {
    window.hide().map_err(|e| e.to_string())
}

#[tauri::command]
fn close_window(window: tauri::Window) -> Result<(), String> {
    window.hide().map_err(|e| e.to_string())
}

#[tauri::command]
fn quit_app(app: tauri::AppHandle) {
    app.exit(0);
}

#[tauri::command]
fn get_setting(state: State<'_, AppState>, key: String) -> Result<Option<String>, String> {
    if !ALLOWED_SETTINGS.contains(&key.as_str()) {
        return Err("不允许的设置项".into());
    }
    let db = state.db.lock().map_err(|e| e.to_string())?;
    Ok(get_setting_value(&db, &key))
}

#[tauri::command]
fn set_setting(state: State<'_, AppState>, key: String, value: String) -> Result<(), String> {
    if !ALLOWED_SETTINGS.contains(&key.as_str()) {
        return Err("不允许的设置项".into());
    }
    let db = state.db.lock().map_err(|e| e.to_string())?;
    upsert_setting(&db, &key, &value)
}

fn main() {
    tauri::Builder::default()
        .setup(|app| {
            let dir = data_dir(app.handle());
            fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            let key = load_or_create_key(&dir)?;
            let db = init_db(&dir, &key)?;
            app.manage(AppState {
                db: Mutex::new(db),
                key,
            });

            let show = MenuItem::with_id(app, "show", "显示", true, None::<&str>)?;
            let quit = MenuItem::with_id(app, "quit", "退出", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&show, &quit])?;
            let _tray = TrayIconBuilder::new()
                .icon(app.default_window_icon().expect("missing icon").clone())
                .tooltip("隐墨")
                .menu(&menu)
                .show_menu_on_left_click(true)
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::DoubleClick {
                        button: MouseButton::Left,
                        ..
                    } = event
                    {
                        show_main(tray.app_handle());
                    }
                })
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "show" => show_main(app),
                    "quit" => {
                        if let Some(w) = app.get_webview_window("main") {
                            let _ = w.emit("quit-requested", ());
                        } else {
                            app.exit(0);
                        }
                    }
                    _ => {}
                })
                .build(app)?;

            Ok(())
        })
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                let _ = window.emit("hide-requested", ());
                let _ = window.hide();
                api.prevent_close();
            }
        })
        .invoke_handler(tauri::generate_handler![
            list_chapters,
            create_chapter,
            delete_chapter,
            rename_chapter,
            load_chapter,
            save_chapter,
            get_stats,
            get_today_words,
            export_txt,
            set_git_config,
            get_git_config,
            git_sync,
            get_goal,
            set_goal,
            set_window_stealth,
            minimize_window,
            close_window,
            quit_app,
            get_setting,
            set_setting
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
