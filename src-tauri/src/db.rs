use rusqlite::Connection;
use std::path::Path;

use crate::crypto::{count_words, decrypt};

pub fn get_setting_value(db: &Connection, key: &str) -> Option<String> {
    db.query_row("SELECT value FROM settings WHERE key = ?1", [key], |r| r.get(0))
        .ok()
}

pub fn upsert_setting(db: &Connection, key: &str, value: &str) -> Result<(), String> {
    db.execute(
        "INSERT INTO settings (key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = ?2",
        [key, value],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

fn has_column(conn: &Connection, table: &str, column: &str) -> bool {
    conn.prepare(&format!("PRAGMA table_info({table})"))
        .and_then(|mut stmt| {
            let rows = stmt.query_map([], |r| r.get::<_, String>(1))?;
            Ok(rows.filter_map(|n| n.ok()).any(|n| n == column))
        })
        .unwrap_or(false)
}

pub fn init_db(dir: &Path, key: &[u8; 32]) -> Result<Connection, String> {
    let db_path = dir.join("novel.db");
    let conn = Connection::open(db_path).map_err(|e| format!("打开数据库失败: {e}"))?;
    let _ = conn.pragma_update(None, "journal_mode", "WAL");
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS chapter (
            id INTEGER PRIMARY KEY,
            title TEXT NOT NULL DEFAULT '',
            content TEXT NOT NULL DEFAULT '',
            sort INTEGER NOT NULL DEFAULT 0,
            words INTEGER NOT NULL DEFAULT 0,
            cursor INTEGER NOT NULL DEFAULT 0,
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
    .map_err(|e| format!("初始化表结构失败: {e}"))?;
    migrate(&conn, key)?;
    Ok(conn)
}

fn migrate(conn: &Connection, key: &[u8; 32]) -> Result<(), String> {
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
    if !has_column(conn, "chapter", "words") {
        let _ = conn.execute(
            "ALTER TABLE chapter ADD COLUMN words INTEGER NOT NULL DEFAULT 0",
            [],
        );
    }
    if !has_column(conn, "chapter", "cursor") {
        let _ = conn.execute(
            "ALTER TABLE chapter ADD COLUMN cursor INTEGER NOT NULL DEFAULT 0",
            [],
        );
    }
    backfill_words(conn, key)?;
    migrate_daily_totals_to_increments(conn)?;
    ensure_chapter(conn)?;
    init_stats_anchor(conn)?;
    Ok(())
}

fn backfill_words(conn: &Connection, key: &[u8; 32]) -> Result<(), String> {
    let mut stmt = conn
        .prepare("SELECT id, content, words FROM chapter")
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?))
        })
        .map_err(|e| e.to_string())?;
    let mut updates = Vec::new();
    for row in rows {
        let (id, enc, words) = row.map_err(|e| e.to_string())?;
        if words == 0 && !enc.is_empty() {
            let n = count_words(&decrypt(key, &enc));
            updates.push((id, n));
        }
    }
    drop(stmt);
    for (id, n) in updates {
        conn.execute("UPDATE chapter SET words = ?1 WHERE id = ?2", rusqlite::params![n, id])
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// 旧版 daily_stats 存的是全书总字数快照，换成「当日增量」。
fn migrate_daily_totals_to_increments(conn: &Connection) -> Result<(), String> {
    if get_setting_value(conn, "stats_v").as_deref() == Some("2") {
        return Ok(());
    }
    let mut stmt = conn
        .prepare("SELECT date, words FROM daily_stats ORDER BY date ASC")
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))
        .map_err(|e| e.to_string())?;
    let data: Vec<(String, i64)> = rows.filter_map(|r| r.ok()).collect();
    drop(stmt);
    let mut prev = 0i64;
    for (i, (date, total)) in data.iter().enumerate() {
        let inc = if i == 0 { 0 } else { total - prev };
        prev = *total;
        conn.execute(
            "UPDATE daily_stats SET words = ?1 WHERE date = ?2",
            rusqlite::params![inc, date],
        )
        .map_err(|e| e.to_string())?;
    }
    upsert_setting(conn, "stats_v", "2")?;
    Ok(())
}

pub fn ensure_chapter(conn: &Connection) -> Result<(), String> {
    let count: i64 = conn
        .query_row("SELECT COUNT(*) FROM chapter", [], |r| r.get(0))
        .unwrap_or(0);
    if count == 0 {
        conn.execute(
            "INSERT INTO chapter (title, content, sort, words) VALUES ('第一章', '', 1, 0)",
            [],
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(())
}

pub fn manuscript_total(conn: &Connection) -> i64 {
    conn.query_row("SELECT COALESCE(SUM(words), 0) FROM chapter", [], |r| r.get(0))
        .unwrap_or(0)
}

pub fn today_local(conn: &Connection) -> String {
    conn.query_row("SELECT date('now','localtime')", [], |r| r.get(0))
        .unwrap_or_else(|_| "1970-01-01".into())
}

fn init_stats_anchor(conn: &Connection) -> Result<(), String> {
    if get_setting_value(conn, "stats_anchor_date").is_some() {
        return Ok(());
    }
    let today = today_local(conn);
    let total = manuscript_total(conn);
    upsert_setting(conn, "stats_anchor_date", &today)?;
    upsert_setting(conn, "stats_anchor_total", &total.to_string())?;
    Ok(())
}

/// 用章节 words 列更新今日增量，不再每次解密全书。
pub fn update_daily_stats(conn: &Connection) -> Result<i64, String> {
    let total = manuscript_total(conn);
    let today = today_local(conn);
    let anchor_date = get_setting_value(conn, "stats_anchor_date").unwrap_or_default();
    if anchor_date != today {
        upsert_setting(conn, "stats_anchor_date", &today)?;
        upsert_setting(conn, "stats_anchor_total", &total.to_string())?;
    }
    let anchor_total: i64 = get_setting_value(conn, "stats_anchor_total")
        .and_then(|s| s.parse().ok())
        .unwrap_or(total);
    let written = total - anchor_total;
    conn.execute(
        "INSERT INTO daily_stats (date, words) VALUES (?1, ?2)
         ON CONFLICT(date) DO UPDATE SET words = ?2",
        rusqlite::params![today, written],
    )
    .map_err(|e| e.to_string())?;
    Ok(written)
}

pub fn checkpoint(conn: &Connection) -> Result<(), String> {
    conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::Connection;

    #[test]
    fn daily_increment_uses_anchor() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE chapter (id INTEGER PRIMARY KEY, words INTEGER NOT NULL DEFAULT 0);
             CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);
             CREATE TABLE daily_stats (date TEXT PRIMARY KEY, words INTEGER NOT NULL DEFAULT 0);
             INSERT INTO chapter (words) VALUES (100);",
        )
        .unwrap();
        upsert_setting(&conn, "stats_anchor_date", "2099-01-01").unwrap();
        upsert_setting(&conn, "stats_anchor_total", "80").unwrap();
        // 日期对不上会重置锚点，今日增量应为 0
        let written = update_daily_stats(&conn).unwrap();
        assert_eq!(written, 0);
        conn.execute("UPDATE chapter SET words = 130", []).unwrap();
        let written = update_daily_stats(&conn).unwrap();
        assert_eq!(written, 30);
    }
}
