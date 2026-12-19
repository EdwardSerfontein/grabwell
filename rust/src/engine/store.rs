//! SQLite persistence for download history and settings.

use std::path::Path;

use anyhow::Result;
use rusqlite::{params, Connection, OptionalExtension};

use crate::api::types::{DownloadItem, DownloadRequest, DownloadStatus};

pub struct Store {
    conn: Connection,
}

impl Store {
    pub fn open(path: &Path) -> Result<Store> {
        let conn = Connection::open(path)?;
        conn.execute_batch(
            "PRAGMA journal_mode=WAL;
             CREATE TABLE IF NOT EXISTS downloads (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                url TEXT NOT NULL,
                title TEXT NOT NULL,
                thumbnail TEXT,
                preset_key TEXT NOT NULL,
                preset_label TEXT NOT NULL,
                output_dir TEXT NOT NULL,
                is_playlist INTEGER NOT NULL DEFAULT 0,
                file_path TEXT,
                status TEXT NOT NULL,
                progress REAL NOT NULL DEFAULT 0,
                downloaded_bytes INTEGER NOT NULL DEFAULT 0,
                total_bytes INTEGER NOT NULL DEFAULT 0,
                error TEXT,
                created_at INTEGER NOT NULL
             );
             CREATE TABLE IF NOT EXISTS settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);",
        )?;
        Ok(Store { conn })
    }

    pub fn insert(&self, req: &DownloadRequest, created_at: i64) -> Result<i64> {
        self.conn.execute(
            "INSERT INTO downloads (url, title, thumbnail, preset_key, preset_label, output_dir, is_playlist, status, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'queued', ?8)",
            params![
                req.url,
                req.title,
                req.thumbnail,
                req.preset_key,
                req.preset_label,
                req.output_dir,
                req.is_playlist as i32,
                created_at
            ],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn save(&self, it: &DownloadItem) -> Result<()> {
        self.conn.execute(
            "UPDATE downloads SET file_path=?2, status=?3, progress=?4, downloaded_bytes=?5,
               total_bytes=?6, error=?7, title=?8 WHERE id=?1",
            params![
                it.id,
                it.file_path,
                it.status.as_str(),
                it.progress,
                it.downloaded_bytes,
                it.total_bytes,
                it.error,
                it.title
            ],
        )?;
        Ok(())
    }

    pub fn delete(&self, id: i64) -> Result<()> {
        self.conn.execute("DELETE FROM downloads WHERE id=?1", params![id])?;
        Ok(())
    }

    pub fn all(&self) -> Result<Vec<DownloadItem>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, url, title, thumbnail, preset_key, preset_label, output_dir, is_playlist,
                    file_path, status, progress, downloaded_bytes, total_bytes, error, created_at
             FROM downloads ORDER BY id",
        )?;
        let rows = stmt.query_map([], |r| {
            let status: String = r.get(9)?;
            let status = DownloadStatus::parse(&status);
            Ok(DownloadItem {
                id: r.get(0)?,
                url: r.get(1)?,
                title: r.get(2)?,
                thumbnail: r.get(3)?,
                preset_key: r.get(4)?,
                preset_label: r.get(5)?,
                output_dir: r.get(6)?,
                is_playlist: r.get::<_, i32>(7)? != 0,
                file_path: r.get(8)?,
                status,
                progress: r.get(10)?,
                downloaded_bytes: r.get(11)?,
                total_bytes: r.get(12)?,
                speed_bps: 0.0,
                eta_secs: -1,
                stage: String::new(),
                error: r.get(13)?,
                created_at: r.get(14)?,
                removed: false,
            })
        })?;
        Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
    }

    pub fn get_setting(&self, key: &str) -> Option<String> {
        self.conn
            .query_row("SELECT value FROM settings WHERE key=?1", params![key], |r| r.get(0))
            .optional()
            .ok()
            .flatten()
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value=excluded.value",
            params![key, value],
        )?;
        Ok(())
    }
}
