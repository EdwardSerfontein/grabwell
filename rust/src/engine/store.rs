//! SQLite persistence for download history and settings.

use std::path::Path;

use anyhow::Result;
use rusqlite::{params, Connection, OptionalExtension};

use crate::api::types::{DownloadItem, DownloadOptions, DownloadRequest, DownloadStatus};

pub struct Store {
    conn: Connection,
}

const COLUMNS: &str = "id, url, title, thumbnail, preset_key, preset_label, output_dir, is_playlist,
    file_path, status, progress, downloaded_bytes, total_bytes, error, created_at, options_json, finished_at";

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
        let store = Store { conn };
        store.add_column("options_json", "TEXT NOT NULL DEFAULT '{}'")?;
        store.add_column("finished_at", "INTEGER")?;
        Ok(store)
    }

    fn add_column(&self, name: &str, decl: &str) -> Result<()> {
        let exists = self
            .conn
            .prepare("SELECT 1 FROM pragma_table_info('downloads') WHERE name=?1")?
            .exists(params![name])?;
        if !exists {
            self.conn
                .execute_batch(&format!("ALTER TABLE downloads ADD COLUMN {name} {decl}"))?;
        }
        Ok(())
    }

    pub fn insert(&self, req: &DownloadRequest, created_at: i64) -> Result<i64> {
        self.conn.execute(
            "INSERT INTO downloads (url, title, thumbnail, preset_key, preset_label, output_dir, is_playlist, status, created_at, options_json)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'queued', ?8, ?9)",
            params![
                req.url,
                req.title,
                req.thumbnail,
                req.preset_key,
                req.preset_label,
                req.output_dir,
                req.is_playlist as i32,
                created_at,
                serde_json::to_string(&req.options)?
            ],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn save(&self, it: &DownloadItem) -> Result<()> {
        self.conn.execute(
            "UPDATE downloads SET file_path=?2, status=?3, progress=?4, downloaded_bytes=?5,
               total_bytes=?6, error=?7, title=?8, thumbnail=?9, finished_at=?10 WHERE id=?1",
            params![
                it.id,
                it.file_path,
                it.status.as_str(),
                it.progress,
                it.downloaded_bytes,
                it.total_bytes,
                it.error,
                it.title,
                it.thumbnail,
                it.finished_at
            ],
        )?;
        Ok(())
    }

    pub fn delete(&self, id: i64) -> Result<()> {
        self.conn.execute("DELETE FROM downloads WHERE id=?1", params![id])?;
        Ok(())
    }

    pub fn all(&self) -> Result<Vec<DownloadItem>> {
        let mut stmt = self
            .conn
            .prepare(&format!("SELECT {COLUMNS} FROM downloads ORDER BY id"))?;
        let rows = stmt.query_map([], |r| {
            let status: String = r.get(9)?;
            let options: String = r.get(15)?;
            Ok(DownloadItem {
                id: r.get(0)?,
                url: r.get(1)?,
                title: r.get(2)?,
                thumbnail: r.get(3)?,
                preset_key: r.get(4)?,
                preset_label: r.get(5)?,
                output_dir: r.get(6)?,
                is_playlist: r.get::<_, i32>(7)? != 0,
                options: serde_json::from_str::<DownloadOptions>(&options).unwrap_or_default(),
                file_path: r.get(8)?,
                status: DownloadStatus::parse(&status),
                progress: r.get(10)?,
                downloaded_bytes: r.get(11)?,
                total_bytes: r.get(12)?,
                speed_bps: 0.0,
                eta_secs: -1,
                stage: String::new(),
                error: r.get(13)?,
                created_at: r.get(14)?,
                finished_at: r.get(16)?,
                removed: false,
            })
        })?;
        Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
    }

    /// After a download folder moved: point history entries at the new place.
    pub fn rewrite_paths(&self, old_prefix: &str, new_prefix: &str) -> Result<()> {
        let n = old_prefix.len() as i64;
        self.conn.execute(
            "UPDATE downloads SET output_dir = ?2 || substr(output_dir, ?3 + 1)
             WHERE substr(output_dir, 1, ?3) = ?1",
            params![old_prefix, new_prefix, n],
        )?;
        self.conn.execute(
            "UPDATE downloads SET file_path = ?2 || substr(file_path, ?3 + 1)
             WHERE file_path IS NOT NULL AND substr(file_path, 1, ?3) = ?1",
            params![old_prefix, new_prefix, n],
        )?;
        Ok(())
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rewrites_moved_download_paths_and_keeps_options() {
        let path = std::env::temp_dir().join(format!("reelstow-store-{}.db", super::super::paths::now_millis()));
        let store = Store::open(&path).unwrap();
        let req = DownloadRequest {
            url: "u".into(),
            title: "t".into(),
            thumbnail: None,
            preset_key: "a:mp3".into(),
            preset_label: "MP3".into(),
            output_dir: r"C:\Users\x\Downloads\Grabwell".into(),
            is_playlist: false,
            options: DownloadOptions { subtitle_lang: "en".into(), section_end: Some(9.5), ..Default::default() },
        };
        let id = store.insert(&req, 1).unwrap();
        let mut it = store.all().unwrap().pop().unwrap();
        it.file_path = Some(r"C:\Users\x\Downloads\Grabwell\Song.mp3".into());
        store.save(&it).unwrap();
        store
            .rewrite_paths(r"C:\Users\x\Downloads\Grabwell", r"C:\Users\x\Downloads\Reelstow")
            .unwrap();
        let it = store.all().unwrap().pop().unwrap();
        assert_eq!(it.id, id);
        assert_eq!(it.output_dir, r"C:\Users\x\Downloads\Reelstow");
        assert_eq!(it.file_path.as_deref(), Some(r"C:\Users\x\Downloads\Reelstow\Song.mp3"));
        assert_eq!(it.options.subtitle_lang, "en");
        assert_eq!(it.options.section_end, Some(9.5));
        drop(store);
        let _ = std::fs::remove_file(&path);
    }
}
