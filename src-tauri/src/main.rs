// Prevents additional console window on Windows in release, DO NOT REMOVE!!
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;

use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine as _;
use rand::RngCore;
use rusqlite::Connection;
use serde::Serialize;
use git2::{Cred, RemoteCallbacks, Repository, Signature};
use tauri::menu::{Menu, MenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{Manager, State};

/// 全局应用状态：数据库连接 + AES 密钥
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
struct DailyStat {
    date: String,
    words: i64,
}

#[derive(Serialize)]
struct GitConfig {
    remote: String,
    has_token: bool,
}

fn data_dir(app: &tauri::AppHandle) -> PathBuf {
    app.path()
        .app_data_dir()
        .expect("failed to resolve app data dir")
}

/// 首次运行生成 32 字节随机密钥并落盘；之后从磁盘读取。
fn load_or_create_key(dir: &PathBuf) -> [u8; 32] {
    let key_path = dir.join("key.bin");
    if key_path.exists() {
        let bytes = fs::read(&key_path).expect("failed to read key file");
        let mut key = [0u8; 32];
        key.copy_from_slice(&bytes[..32]);
        key
    } else {
        let mut key = [0u8; 32];
        rand::thread_rng().fill_bytes(&mut key);
        fs::write(&key_path, key).expect("failed to write key file");
        key
    }
}

/// AES-256-GCM 加密，输出 base64(nonce || ciphertext)。
fn encrypt(key: &[u8; 32], plaintext: &str) -> String {
    let cipher = Aes256Gcm::new_from_slice(key).expect("invalid key length");
    let mut nonce_bytes = [0u8; 12];
    rand::thread_rng().fill_bytes(&mut nonce_bytes);
    let nonce = Nonce::from_slice(&nonce_bytes);
    let ct = cipher
        .encrypt(nonce, plaintext.as_bytes())
        .expect("encrypt failed");
    let mut out = nonce_bytes.to_vec();
    out.extend_from_slice(&ct);
    B64.encode(out)
}

/// 解密 base64(nonce || ciphertext)。对空/无效数据容错，返回空字符串而非 panic。
fn decrypt(key: &[u8; 32], encoded: &str) -> String {
    if encoded.is_empty() {
        return String::new();
    }
    let cipher = match Aes256Gcm::new_from_slice(key) {
        Ok(c) => c,
        Err(_) => return String::new(),
    };
    let data = match B64.decode(encoded) {
        Ok(d) => d,
        Err(_) => return String::new(),
    };
    if data.len() < 12 {
        return String::new();
    }
    let (nonce_bytes, ct) = data.split_at(12);
    let nonce = Nonce::from_slice(nonce_bytes);
    match cipher.decrypt(nonce, ct) {
        Ok(pt) => String::from_utf8(pt).unwrap_or_default(),
        Err(_) => String::new(),
    }
}

fn count_words(text: &str) -> i64 {
    text.chars().filter(|c| !c.is_whitespace()).count() as i64
}

fn get_setting_value(db: &Connection, key: &str) -> Option<String> {
    db.query_row("SELECT value FROM settings WHERE key = ?1", [key], |r| r.get(0))
        .ok()
}

fn has_column(conn: &Connection, table: &str, column: &str) -> bool {
    conn.prepare(&format!("PRAGMA table_info({})", table))
        .and_then(|mut stmt| {
            let rows = stmt.query_map([], |r| r.get::<_, String>(1))?;
            Ok(rows.filter_map(|n| n.ok()).any(|n| n == column))
        })
        .unwrap_or(false)
}

fn init_db(dir: &PathBuf) -> Connection {
    let db_path = dir.join("novel.db");
    let conn = Connection::open(db_path).expect("failed to open db");
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS chapter (
            id INTEGER PRIMARY KEY,
            title TEXT NOT NULL DEFAULT '',
            content TEXT NOT NULL DEFAULT '',
            sort INTEGER NOT NULL DEFAULT 0,
            created_at TEXT NOT NULL DEFAULT (datetime('now')),
            updated_at TEXT NOT NULL DEFAULT (datetime('now'))
        );
        CREATE TABLE IF NOT EXISTS settings (
            key TEXT PRIMARY KEY,
            value TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS daily_stats (
            date TEXT PRIMARY KEY,
            words INTEGER NOT NULL DEFAULT 0
        );",
    )
    .expect("failed to init schema");
    migrate(&conn);
    conn
}

/// 旧版单章节表升级：补充 title / sort / created_at 列。
fn migrate(conn: &Connection) {
    if !has_column(conn, "chapter", "title") {
        let _ = conn.execute(
            "ALTER TABLE chapter ADD COLUMN title TEXT NOT NULL DEFAULT ''",
            [],
        );
        let _ = conn.execute(
            "ALTER TABLE chapter ADD COLUMN sort INTEGER NOT NULL DEFAULT 0",
            [],
        );
        let _ = conn.execute(
            "ALTER TABLE chapter ADD COLUMN created_at TEXT NOT NULL DEFAULT (datetime('now'))",
            [],
        );
        let _ = conn.execute("UPDATE chapter SET title = '第一章' WHERE title = ''", []);
    }
    ensure_chapter(conn);
}

/// 保证至少存在一个章节。
fn ensure_chapter(conn: &Connection) {
    let count: i64 = conn
        .query_row("SELECT COUNT(*) FROM chapter", [], |r| r.get(0))
        .unwrap_or(0);
    if count == 0 {
        let _ = conn.execute(
            "INSERT INTO chapter (title, content, sort) VALUES ('第一章', '', 1)",
            [],
        );
    }
}

/// 更新今日字数统计（所有章节字数之和）。
fn update_daily_stats(conn: &Connection, key: &[u8; 32]) {
    let mut total = 0i64;
    if let Ok(mut stmt) = conn.prepare("SELECT content FROM chapter") {
        if let Ok(rows) = stmt.query_map([], |r| r.get::<_, String>(0)) {
            for row in rows.flatten() {
                total += count_words(&decrypt(key, &row));
            }
        }
    }
    let _ = conn.execute(
        "INSERT INTO daily_stats (date, words) VALUES (date('now','localtime'), ?1)
         ON CONFLICT(date) DO UPDATE SET words = ?1",
        [total],
    );
}

// ---------- 章节命令 ----------

#[tauri::command]
fn list_chapters(state: State<'_, AppState>) -> Result<Vec<Chapter>, String> {
    let db = state.db.lock().map_err(|e| e.to_string())?;
    let key = state.key;
    let mut stmt = db
        .prepare("SELECT id, title, content FROM chapter ORDER BY sort, id")
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], move |r| {
            let id: i64 = r.get(0)?;
            let title: String = r.get(1)?;
            let enc: String = r.get(2)?;
            Ok(Chapter {
                id,
                title,
                words: count_words(&decrypt(&key, &enc)),
            })
        })
        .map_err(|e| e.to_string())?;
    rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())
}

#[tauri::command]
fn create_chapter(state: State<'_, AppState>, title: String) -> Result<i64, String> {
    let db = state.db.lock().map_err(|e| e.to_string())?;
    let max_sort: i64 = db
        .query_row("SELECT COALESCE(MAX(sort), 0) FROM chapter", [], |r| {
            r.get(0)
        })
        .unwrap_or(0);
    db.execute(
        "INSERT INTO chapter (title, content, sort) VALUES (?1, '', ?2)",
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
    ensure_chapter(&db);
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
fn load_chapter(state: State<'_, AppState>, id: i64) -> Result<String, String> {
    let db = state.db.lock().map_err(|e| e.to_string())?;
    let encrypted: Option<String> = db
        .query_row("SELECT content FROM chapter WHERE id = ?1", [id], |r| {
            r.get(0)
        })
        .ok();
    Ok(encrypted
        .map(|c| decrypt(&state.key, &c))
        .unwrap_or_default())
}

#[tauri::command]
fn save_chapter(state: State<'_, AppState>, id: i64, content: String) -> Result<(), String> {
    let encrypted = encrypt(&state.key, &content);
    let db = state.db.lock().map_err(|e| e.to_string())?;
    db.execute(
        "UPDATE chapter SET content = ?1, updated_at = datetime('now') WHERE id = ?2",
        rusqlite::params![encrypted.as_str(), id],
    )
    .map_err(|e| e.to_string())?;
    update_daily_stats(&db, &state.key);
    Ok(())
}

// ---------- 统计 ----------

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

/// 导出全部章节为网文格式 TXT，写到桌面，返回文件路径。
#[tauri::command]
fn export_txt(state: State<'_, AppState>, app: tauri::AppHandle) -> Result<String, String> {
    let db = state.db.lock().map_err(|e| e.to_string())?;
    let mut stmt = db
        .prepare("SELECT title, content FROM chapter ORDER BY sort, id")
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })
        .map_err(|e| e.to_string())?;

    let mut out = String::new();
    let mut idx = 0usize;
    for row in rows {
        let (title, enc) = row.map_err(|e| e.to_string())?;
        let content = decrypt(&state.key, &enc);
        idx += 1;
        out.push_str(&format!("第{}章 {}\n\n", idx, title));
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

// ---------- Git 云同步 ----------

#[tauri::command]
fn set_git_config(state: State<'_, AppState>, remote: String, token: String) -> Result<(), String> {
    let db = state.db.lock().map_err(|e| e.to_string())?;
    let enc_token = encrypt(&state.key, &token);
    db.execute(
        "INSERT INTO settings (key, value) VALUES ('git_remote', ?1)
         ON CONFLICT(key) DO UPDATE SET value = ?1",
        [remote.as_str()],
    )
    .map_err(|e| e.to_string())?;
    db.execute(
        "INSERT INTO settings (key, value) VALUES ('git_token', ?1)
         ON CONFLICT(key) DO UPDATE SET value = ?1",
        [enc_token.as_str()],
    )
    .map_err(|e| e.to_string())?;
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
        let remote = get_setting_value(&db, "git_remote").ok_or("未配置远程仓库")?;
        let enc = get_setting_value(&db, "git_token").ok_or("未配置访问令牌")?;
        let token = decrypt(&state.key, &enc);
        (remote, token)
    };

    let dir = data_dir(&app);
    fs::write(dir.join(".gitignore"), "key.bin\n").map_err(|e| e.to_string())?;

    let repo = Repository::open(&dir)
        .or_else(|_| Repository::init(&dir))
        .map_err(|e| e.to_string())?;

    let mut index = repo.index().map_err(|e| e.to_string())?;
    index
        .add_all(["*"].iter(), git2::IndexAddOption::DEFAULT, None)
        .map_err(|e| e.to_string())?;
    index.write().map_err(|e| e.to_string())?;

    let sig = Signature::now("syswatch", "syswatch@local").map_err(|e| e.to_string())?;
    let tree_id = index.write_tree().map_err(|e| e.to_string())?;
    let tree = repo.find_tree(tree_id).map_err(|e| e.to_string())?;
    let head = repo
        .head()
        .ok()
        .and_then(|h| h.target())
        .and_then(|t| repo.find_commit(t).ok());
    match head {
        Some(parent) => {
            let _ = repo.commit(Some("HEAD"), &sig, &sig, "auto sync", &tree, &[&parent]);
        }
        None => {
            let _ = repo.commit(Some("HEAD"), &sig, &sig, "auto sync", &tree, &[]);
        }
    }

    repo.remote_set_url("origin", &remote)
        .map_err(|e| e.to_string())?;

    let branch = repo
        .head()
        .ok()
        .and_then(|h| h.shorthand().map(|s| s.to_string()))
        .unwrap_or_else(|| "master".to_string());

    let mut cb = RemoteCallbacks::new();
    cb.credentials(move |_url, username, _allowed| {
        Cred::userpass_plaintext(username.unwrap_or("git"), &token)
    });
    let mut opts = git2::PushOptions::new();
    opts.remote_callbacks(cb);
    let refspec = format!("refs/heads/{}:refs/heads/{}", branch, branch);
    let mut origin = repo.find_remote("origin").map_err(|e| e.to_string())?;
    origin
        .push(&[refspec.as_str()], Some(&mut opts))
        .map_err(|e| e.to_string())?;

    Ok("同步完成".to_string())
}

// ---------- 目标 / 设置 / 窗口 ----------

#[tauri::command]
fn get_goal(state: State<'_, AppState>) -> Result<i32, String> {
    let db = state.db.lock().map_err(|e| e.to_string())?;
    let goal: Option<i32> = db
        .query_row("SELECT value FROM settings WHERE key = 'goal'", [], |r| {
            r.get::<_, String>(0)
        })
        .ok()
        .and_then(|s| s.parse().ok());
    Ok(goal.unwrap_or(3000))
}

#[tauri::command]
fn set_goal(state: State<'_, AppState>, goal: i32) -> Result<(), String> {
    let db = state.db.lock().map_err(|e| e.to_string())?;
    db.execute(
        "INSERT INTO settings (key, value) VALUES ('goal', ?1)
         ON CONFLICT(key) DO UPDATE SET value = ?1",
        [goal.to_string()],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
fn set_window_stealth(window: tauri::Window, stealth: bool) -> Result<(), String> {
    window.set_resizable(!stealth).map_err(|e| e.to_string())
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
fn get_setting(state: State<'_, AppState>, key: String) -> Result<Option<String>, String> {
    let db = state.db.lock().map_err(|e| e.to_string())?;
    let val: Option<String> = db
        .query_row("SELECT value FROM settings WHERE key = ?1", [key.as_str()], |r| {
            r.get(0)
        })
        .ok();
    Ok(val)
}

#[tauri::command]
fn set_setting(state: State<'_, AppState>, key: String, value: String) -> Result<(), String> {
    let db = state.db.lock().map_err(|e| e.to_string())?;
    db.execute(
        "INSERT INTO settings (key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = ?2",
        [key.as_str(), value.as_str()],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

fn main() {
    tauri::Builder::default()
        .setup(|app| {
            let dir = data_dir(app.handle());
            fs::create_dir_all(&dir).expect("failed to create data dir");
            let key = load_or_create_key(&dir);
            let db = init_db(&dir);
            app.manage(AppState {
                db: Mutex::new(db),
                key,
            });

            // 托盘图标 + 菜单
            let show = MenuItem::with_id(app, "show", "显示", true, None::<&str>)?;
            let quit = MenuItem::with_id(app, "quit", "退出", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&show, &quit])?;
            let _tray = TrayIconBuilder::new()
                .icon(app.default_window_icon().expect("missing icon").clone())
                .menu(&menu)
                .show_menu_on_left_click(true)
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "show" => {
                        if let Some(w) = app.get_webview_window("main") {
                            let _ = w.show();
                            let _ = w.set_focus();
                        }
                    }
                    "quit" => app.exit(0),
                    _ => {}
                })
                .build(app)?;

            Ok(())
        })
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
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
            export_txt,
            set_git_config,
            get_git_config,
            git_sync,
            get_goal,
            set_goal,
            set_window_stealth,
            minimize_window,
            close_window,
            get_setting,
            set_setting
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
