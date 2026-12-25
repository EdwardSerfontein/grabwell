//! Podcasts: subscriptions, checks for new episodes, episode downloads with tags Windows
//! shows, and local transcripts (whisper.cpp) that can be searched.
//!
//! Episode downloads go through the download queue (`manager`) like any other download,
//! with the preset key [EPISODE_PRESET]; the queue calls [download_job] for them.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Context, Result};
use rusqlite::{params, Connection, OptionalExtension, Row};

use super::feed::{self, Feed, OpmlFeed};
use super::paths::{bin_dir, data_dir, exe, hidden_command, jobs_dir, kill_tree, now_millis};
use super::{manager, tools};
use crate::api::types::{
    DownloadOptions, DownloadRequest, EpisodeHit, EpisodeView, OpmlImport, PodcastEpisode,
    PodcastEvent, PodcastFound, PodcastShow, ToolProgress, TranscriberStatus, TranscriptLine,
    TranscriptState,
};

pub const EPISODE_PRESET: &str = "p:episode";
const UA: &str = concat!("Reelstow/", env!("CARGO_PKG_VERSION"), " (podcasts)");
/// At most this many new episodes of one show are downloaded by one check.
const MAX_AUTO_PER_CHECK: usize = 5;

type Emitter = Box<dyn Fn(PodcastEvent) + Send + Sync>;

pub struct Podcasts {
    conn: Mutex<Connection>,
    emitter: Mutex<Option<Emitter>>,
    checking: AtomicBool,
    /// Wakes the transcription worker.
    work: (Mutex<bool>, Condvar),
    /// The episode being transcribed and its program's process id.
    transcribing: Mutex<Option<(i64, Option<u32>)>>,
    progress: Mutex<HashMap<i64, f64>>,
}

static PODCASTS: OnceLock<Podcasts> = OnceLock::new();
static STARTED: AtomicBool = AtomicBool::new(false);

pub fn get() -> Result<&'static Podcasts> {
    if let Some(p) = PODCASTS.get() {
        return Ok(p);
    }
    let conn = open_db(&data_dir().join("podcasts.db"))?;
    // A transcription cut short by the last shutdown starts again.
    conn.execute("UPDATE episodes SET transcript='waiting' WHERE transcript='working'", [])?;
    let _ = PODCASTS.set(Podcasts {
        conn: Mutex::new(conn),
        emitter: Mutex::new(None),
        checking: AtomicBool::new(false),
        work: (Mutex::new(false), Condvar::new()),
        transcribing: Mutex::new(None),
        progress: Mutex::new(HashMap::new()),
    });
    Ok(PODCASTS.get().unwrap())
}

fn open_db(path: &Path) -> Result<Connection> {
    let conn = Connection::open(path)?;
    conn.execute_batch(
        "PRAGMA journal_mode=WAL;
         CREATE TABLE IF NOT EXISTS shows (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            feed_url TEXT NOT NULL UNIQUE,
            title TEXT NOT NULL,
            author TEXT NOT NULL DEFAULT '',
            description TEXT NOT NULL DEFAULT '',
            link TEXT NOT NULL DEFAULT '',
            image_url TEXT NOT NULL DEFAULT '',
            image_path TEXT,
            language TEXT NOT NULL DEFAULT '',
            folder TEXT NOT NULL,
            auto_download INTEGER NOT NULL DEFAULT 1,
            transcribe INTEGER NOT NULL DEFAULT 0,
            added_at INTEGER NOT NULL,
            last_checked INTEGER NOT NULL DEFAULT 0,
            last_error TEXT,
            etag TEXT,
            last_modified TEXT
         );
         CREATE TABLE IF NOT EXISTS episodes (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            show_id INTEGER NOT NULL,
            guid TEXT NOT NULL,
            title TEXT NOT NULL,
            description TEXT NOT NULL DEFAULT '',
            published INTEGER NOT NULL DEFAULT 0,
            duration INTEGER NOT NULL DEFAULT 0,
            url TEXT NOT NULL,
            mime TEXT NOT NULL DEFAULT '',
            size INTEGER NOT NULL DEFAULT 0,
            image_url TEXT NOT NULL DEFAULT '',
            link TEXT NOT NULL DEFAULT '',
            season INTEGER NOT NULL DEFAULT 0,
            number INTEGER NOT NULL DEFAULT 0,
            found_at INTEGER NOT NULL,
            download_id INTEGER,
            file_path TEXT,
            played INTEGER NOT NULL DEFAULT 0,
            transcript TEXT NOT NULL DEFAULT '',
            transcript_error TEXT,
            transcript_queued INTEGER NOT NULL DEFAULT 0,
            UNIQUE(show_id, guid)
         );
         CREATE INDEX IF NOT EXISTS episodes_by_show ON episodes(show_id, published DESC);
         CREATE TABLE IF NOT EXISTS transcript_lines (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            episode_id INTEGER NOT NULL,
            start_ms INTEGER NOT NULL,
            end_ms INTEGER NOT NULL,
            text TEXT NOT NULL
         );
         CREATE INDEX IF NOT EXISTS lines_by_episode ON transcript_lines(episode_id, start_ms);
         CREATE VIRTUAL TABLE IF NOT EXISTS episode_fts USING fts5(title, show, notes);
         CREATE VIRTUAL TABLE IF NOT EXISTS line_fts USING fts5(text);",
    )?;
    // Added in 1.3; fails harmlessly when the columns are already there.
    let _ = conn.execute("ALTER TABLE shows ADD COLUMN keep_latest INTEGER NOT NULL DEFAULT 0", []);
    let _ = conn.execute("ALTER TABLE episodes ADD COLUMN downloaded_at INTEGER NOT NULL DEFAULT 0", []);
    Ok(conn)
}

fn client(timeout_secs: u64) -> Result<reqwest::blocking::Client> {
    Ok(reqwest::blocking::Client::builder()
        .user_agent(UA)
        // For downloads this is how long a stalled connection may wait, not the whole download.
        .timeout(Duration::from_secs(timeout_secs))
        .connect_timeout(Duration::from_secs(20))
        .build()?)
}

// ---------------------------------------------------------------- small helpers

/// A name Windows accepts for a file or folder.
pub fn safe_name(s: &str, max_chars: usize) -> String {
    let mut out: String = s
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => ' ',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect();
    out = out.split_whitespace().collect::<Vec<_>>().join(" ");
    if out.chars().count() > max_chars {
        out = out.chars().take(max_chars).collect();
    }
    let out = out.trim_end_matches(['.', ' ']).trim().to_string();
    let upper = out.to_ascii_uppercase();
    let stem = upper.split('.').next().unwrap_or("");
    let reserved = ["CON", "PRN", "AUX", "NUL"].contains(&stem)
        || ((stem.starts_with("COM") || stem.starts_with("LPT")) && stem.len() == 4);
    if out.is_empty() {
        "Untitled".into()
    } else if reserved {
        format!("_{out}")
    } else {
        out
    }
}

/// Words a user typed -> an FTS5 query that finds them all (the last as a prefix).
pub fn fts_query(q: &str) -> Option<String> {
    let words: Vec<String> = q
        .split(|c: char| !c.is_alphanumeric() && c != '\'')
        .map(|w| w.trim_matches('\''))
        .filter(|w| !w.is_empty())
        .map(|w| format!("\"{}\"", w.replace('"', "")))
        .collect();
    if words.is_empty() {
        return None;
    }
    let mut s = words.join(" ");
    s.push('*');
    Some(s)
}

fn ymd(ms: i64) -> (i64, i64, i64) {
    let days = ms.div_euclid(86_400_000);
    // Civil from days (Howard Hinnant).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

fn date_text(ms: i64) -> Option<String> {
    (ms > 0).then(|| {
        let (y, m, d) = ymd(ms);
        format!("{y:04}-{m:02}-{d:02}")
    })
}

const MEDIA_EXTS: &[&str] = &["mp3", "m4a", "mp4", "m4v", "aac", "ogg", "oga", "opus", "wav", "flac", "mov", "webm", "m4b"];
const AUDIO_EXTS: &[&str] = &["mp3", "m4a", "m4b", "aac", "ogg", "oga", "opus", "wav", "flac"];

fn extension_for(url: &str, mime: &str) -> String {
    let path = reqwest::Url::parse(url).map(|u| u.path().to_string()).unwrap_or_default();
    if let Some(ext) = path.rsplit('.').next().map(|e| e.to_ascii_lowercase()) {
        if MEDIA_EXTS.contains(&ext.as_str()) {
            return ext;
        }
    }
    match mime.to_ascii_lowercase().as_str() {
        "audio/aac" | "audio/aacp" => "aac",
        "audio/mp4" | "audio/x-m4a" | "audio/m4a" => "m4a",
        "video/mp4" => "mp4",
        "video/quicktime" => "mov",
        "audio/ogg" | "application/ogg" => "ogg",
        "audio/opus" => "opus",
        "audio/wav" | "audio/x-wav" => "wav",
        "audio/flac" => "flac",
        "video/webm" | "audio/webm" => "webm",
        _ => "mp3",
    }
    .into()
}

fn row_show(r: &Row) -> rusqlite::Result<PodcastShow> {
    Ok(PodcastShow {
        id: r.get("id")?,
        feed_url: r.get("feed_url")?,
        title: r.get("title")?,
        author: r.get("author")?,
        description: r.get("description")?,
        link: r.get("link")?,
        image_url: r.get("image_url")?,
        image_path: r
            .get::<_, Option<String>>("image_path")?
            .filter(|p| Path::new(p).is_file()),
        folder: r.get("folder")?,
        auto_download: r.get::<_, i64>("auto_download")? != 0,
        transcribe: r.get::<_, i64>("transcribe")? != 0,
        keep_latest: r.get("keep_latest")?,
        is_video_channel: r.get::<_, String>("feed_url")?.contains("youtube.com/feeds/"),
        episode_count: r.get("episode_count")?,
        unplayed: r.get("unplayed")?,
        downloaded: r.get("downloaded")?,
        added_at: r.get("added_at")?,
        last_checked: r.get("last_checked")?,
        last_error: r.get("last_error")?,
    })
}

const SHOW_SELECT: &str = "SELECT s.*,
    (SELECT COUNT(*) FROM episodes e WHERE e.show_id = s.id) AS episode_count,
    (SELECT COUNT(*) FROM episodes e WHERE e.show_id = s.id AND e.played = 0 AND e.published > s.added_at) AS unplayed,
    (SELECT COUNT(*) FROM episodes e WHERE e.show_id = s.id AND e.file_path IS NOT NULL) AS downloaded
    FROM shows s";

const EPISODE_SELECT: &str = "SELECT e.*, s.title AS show_title, s.added_at AS show_added, s.image_url AS show_image
    FROM episodes e JOIN shows s ON s.id = e.show_id";

fn state_of(s: &str) -> TranscriptState {
    match s {
        "waiting" => TranscriptState::Waiting,
        "working" => TranscriptState::Working,
        "done" => TranscriptState::Done,
        "failed" => TranscriptState::Failed,
        _ => TranscriptState::None,
    }
}

impl Podcasts {
    pub fn set_emitter(&self, f: Emitter) {
        *self.emitter.lock().unwrap() = Some(f);
    }

    fn emit(&self, kind: &str, show_id: Option<i64>, episode_id: Option<i64>, progress: f64, message: Option<String>) {
        if let Some(f) = self.emitter.lock().unwrap().as_ref() {
            f(PodcastEvent { kind: kind.into(), show_id, episode_id, progress, message });
        }
    }

    fn changed(&self, show_id: Option<i64>, episode_id: Option<i64>) {
        self.emit("changed", show_id, episode_id, 0.0, None);
    }

    fn row_episode(&self, r: &Row) -> rusqlite::Result<PodcastEpisode> {
        let id: i64 = r.get("id")?;
        let played = r.get::<_, i64>("played")? != 0;
        let published: i64 = r.get("published")?;
        let show_added: i64 = r.get("show_added")?;
        let image: String = r.get("image_url")?;
        Ok(PodcastEpisode {
            id,
            show_id: r.get("show_id")?,
            show_title: r.get("show_title")?,
            title: r.get("title")?,
            description: r.get("description")?,
            published,
            duration_secs: r.get("duration")?,
            url: r.get("url")?,
            size: r.get("size")?,
            image_url: if image.is_empty() { r.get("show_image")? } else { image },
            link: r.get("link")?,
            season: r.get("season")?,
            number: r.get("number")?,
            download_id: r.get("download_id")?,
            file_path: r.get::<_, Option<String>>("file_path")?.filter(|p| Path::new(p).is_file()),
            played,
            is_new: !played && published > show_added,
            transcript: state_of(&r.get::<_, String>("transcript")?),
            transcript_progress: self.progress.lock().unwrap().get(&id).copied().unwrap_or(0.0),
            transcript_error: r.get("transcript_error")?,
        })
    }

    // ------------------------------------------------------------ reading

    pub fn shows(&self) -> Result<Vec<PodcastShow>> {
        let conn = self.conn.lock().unwrap();
        let mut st = conn.prepare(&format!("{SHOW_SELECT} ORDER BY s.title COLLATE NOCASE"))?;
        let rows = st.query_map([], row_show)?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    pub fn show(&self, id: i64) -> Result<PodcastShow> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(&format!("{SHOW_SELECT} WHERE s.id = ?1"), [id], row_show)
            .optional()?
            .ok_or_else(|| anyhow!("this podcast is no longer in your list"))
    }

    pub fn episode(&self, id: i64) -> Result<PodcastEpisode> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(&format!("{EPISODE_SELECT} WHERE e.id = ?1"), [id], |r| self.row_episode(r))
            .optional()?
            .ok_or_else(|| anyhow!("this episode is no longer in your list"))
    }

    pub fn episodes(&self, show_id: Option<i64>, view: EpisodeView, limit: u32) -> Result<Vec<PodcastEpisode>> {
        let mut filter = Vec::new();
        if let Some(id) = show_id {
            filter.push(format!("e.show_id = {id}"));
        }
        match view {
            EpisodeView::Latest => {}
            EpisodeView::New => filter.push("e.played = 0 AND e.published > s.added_at".into()),
            EpisodeView::Downloaded => filter.push("e.file_path IS NOT NULL".into()),
        }
        let filter = if filter.is_empty() { String::new() } else { format!(" WHERE {}", filter.join(" AND ")) };
        let limit = if limit == 0 { 100_000 } else { limit };
        let conn = self.conn.lock().unwrap();
        let mut st = conn.prepare(&format!(
            "{EPISODE_SELECT}{filter} ORDER BY e.published DESC, e.id DESC LIMIT {limit}"
        ))?;
        let rows = st.query_map([], |r| self.row_episode(r))?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    fn show_id_for_feed(&self, url: &str) -> Option<i64> {
        let conn = self.conn.lock().unwrap();
        conn.query_row("SELECT id FROM shows WHERE feed_url = ?1", [url], |r| r.get(0)).optional().ok().flatten()
    }

    // ------------------------------------------------------------ finding podcasts

    /// Search the Apple Podcasts directory, or read the podcast at an address (a feed, an
    /// Apple Podcasts page, or a website that links to its feed).
    pub fn find(&self, input: &str) -> Result<Vec<PodcastFound>> {
        let input = input.trim();
        if input.is_empty() {
            return Ok(Vec::new());
        }
        let looks_like_address = !input.contains(' ')
            && (input.starts_with("http://") || input.starts_with("https://") || input.contains('.'));
        let mut found = if looks_like_address {
            let url = if input.contains("://") { input.to_string() } else { format!("https://{input}") };
            vec![self.read_address(&url)?]
        } else {
            itunes_search(input)?
        };
        for f in &mut found {
            f.subscribed_id = self.show_id_for_feed(&f.feed_url);
        }
        Ok(found)
    }

    fn read_address(&self, url: &str) -> Result<PodcastFound> {
        // Apple Podcasts pages: ask Apple's directory for the feed.
        if url.contains("podcasts.apple.com") || url.contains("itunes.apple.com") {
            if let Some(id) = apple_id(url) {
                return itunes_lookup(&id);
            }
        }
        let (feed_url, mut feed) = fetch_feed_or_page(url)?;
        if feed.image.is_empty() && feed.link.starts_with("http") {
            feed.image = page_image(&feed.link).unwrap_or_default();
        }
        Ok(PodcastFound {
            title: feed.title,
            author: feed.author,
            feed_url,
            image_url: feed.image,
            genre: String::new(),
            episode_count: feed.episodes.len() as i64,
            subscribed_id: None,
        })
    }

    // ------------------------------------------------------------ subscribing

    /// Subscribe to a feed (or return the show when already subscribed). With
    /// `download_latest`, the newest episode starts downloading when new episodes download
    /// automatically.
    pub fn subscribe(&self, feed_url: &str, download_latest: bool) -> Result<PodcastShow> {
        let feed_url = feed_url.trim();
        if let Some(id) = self.show_id_for_feed(feed_url) {
            return self.show(id);
        }
        let fetched = fetch_feed(feed_url, None, None)?;
        let Some(feed) = fetched.feed else { bail!("the podcast's feed sent nothing") };
        if feed.episodes.is_empty() {
            bail!("this feed has no episodes to download");
        }
        // A feed that moved: keep the address it moved to.
        let feed_url = fetched.final_url.as_deref().unwrap_or(feed_url).to_string();
        if let Some(id) = self.show_id_for_feed(&feed_url) {
            return self.show(id);
        }
        let mut feed = feed;
        if feed.image.is_empty() && feed.link.starts_with("http") {
            feed.image = page_image(&feed.link).unwrap_or_default();
        }
        let base = manager::get()?.settings().output_dir;
        let title = if feed.title.is_empty() { "Podcast".to_string() } else { feed.title.clone() };
        let folder = PathBuf::from(base).join("Podcasts").join(safe_name(&title, 80));
        let now = now_millis();
        let id = {
            let conn = self.conn.lock().unwrap();
            conn.execute(
                "INSERT INTO shows (feed_url, title, author, description, link, image_url, language, folder,
                    added_at, last_checked, etag, last_modified)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?9, ?10, ?11)",
                params![
                    feed_url, title, feed.author, feed.description, feed.link, feed.image, feed.language,
                    folder.to_string_lossy(), now, fetched.etag, fetched.last_modified
                ],
            )?;
            conn.last_insert_rowid()
        };
        self.store_episodes(id, &title, &feed);
        self.save_artwork(id, &feed.image);
        if download_latest {
            let newest = self.episodes(Some(id), EpisodeView::Latest, 1)?;
            if let Some(e) = newest.first() {
                let _ = self.download(e.id);
            }
        }
        self.changed(Some(id), None);
        self.show(id)
    }

    /// Add the feed's episodes not seen before; returns their ids, newest first.
    fn store_episodes(&self, show_id: i64, show_title: &str, feed: &Feed) -> Vec<i64> {
        let now = now_millis();
        let mut added: Vec<(i64, i64)> = Vec::new();
        let mut conn = self.conn.lock().unwrap();
        let Ok(tx) = conn.transaction() else { return Vec::new() };
        for e in &feed.episodes {
            let title = if e.title.is_empty() { "Untitled episode" } else { e.title.as_str() };
            let inserted = tx.execute(
                "INSERT OR IGNORE INTO episodes (show_id, guid, title, description, published, duration, url,
                    mime, size, image_url, link, season, number, found_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
                params![
                    show_id, e.guid, title, e.description, e.published, e.duration_secs, e.url, e.mime,
                    e.size, e.image, e.link, e.season, e.number, now
                ],
            );
            if inserted.unwrap_or(0) == 1 {
                let id = tx.last_insert_rowid();
                let _ = tx.execute(
                    "INSERT INTO episode_fts (rowid, title, show, notes) VALUES (?1, ?2, ?3, ?4)",
                    params![id, title, show_title, e.description],
                );
                added.push((e.published, id));
            } else {
                // The feed may change an episode's address (a new host) or notes.
                let _ = tx.execute(
                    "UPDATE episodes SET url = ?3, title = ?4, duration = CASE WHEN ?5 > 0 THEN ?5 ELSE duration END
                     WHERE show_id = ?1 AND guid = ?2",
                    params![show_id, e.guid, e.url, title, e.duration_secs],
                );
            }
        }
        let _ = tx.commit();
        added.sort_by(|a, b| b.0.cmp(&a.0));
        added.into_iter().map(|(_, id)| id).collect()
    }

    fn save_artwork(&self, show_id: i64, url: &str) {
        if url.is_empty() {
            return;
        }
        let Ok(c) = client(30) else { return };
        let Ok(resp) = c.get(url).send().and_then(|r| r.error_for_status()) else { return };
        let ext = match resp.headers().get("content-type").and_then(|v| v.to_str().ok()).unwrap_or("") {
            t if t.contains("png") => "png",
            t if t.contains("webp") => "webp",
            t if t.contains("gif") => "gif",
            _ => "jpg",
        };
        let Ok(bytes) = resp.bytes() else { return };
        if bytes.len() < 200 {
            return;
        }
        let dir = data_dir().join("podcasts").join("art");
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join(format!("{show_id}.{ext}"));
        if std::fs::write(&path, &bytes).is_ok() {
            let conn = self.conn.lock().unwrap();
            let _ = conn.execute(
                "UPDATE shows SET image_path = ?2 WHERE id = ?1",
                params![show_id, path.to_string_lossy()],
            );
        }
    }

    /// `keep_latest`: keep only this many downloaded episodes of the show (0 keeps all);
    /// older ones go to the Recycle Bin.
    pub fn set_options(&self, show_id: i64, auto_download: bool, transcribe: bool, keep_latest: i64) -> Result<()> {
        {
            let conn = self.conn.lock().unwrap();
            conn.execute(
                "UPDATE shows SET auto_download = ?2, transcribe = ?3, keep_latest = ?4 WHERE id = ?1",
                params![show_id, auto_download as i64, transcribe as i64, keep_latest.max(0)],
            )?;
        }
        self.prune(show_id);
        self.changed(Some(show_id), None);
        Ok(())
    }

    /// Move a show's downloaded episodes beyond its "keep latest" number to the Recycle
    /// Bin, most recently downloaded kept first. Returns how many were removed.
    pub fn prune(&self, show_id: i64) -> usize {
        let old: Vec<(i64, String)> = {
            let conn = self.conn.lock().unwrap();
            let keep: i64 = conn
                .query_row("SELECT keep_latest FROM shows WHERE id = ?1", [show_id], |r| r.get(0))
                .unwrap_or(0);
            if keep <= 0 {
                return 0;
            }
            let Ok(mut st) = conn.prepare(
                "SELECT id, file_path FROM episodes WHERE show_id = ?1 AND file_path IS NOT NULL
                 ORDER BY downloaded_at DESC, published DESC",
            ) else {
                return 0;
            };
            let rows = st
                .query_map([show_id], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))
                .map(|m| m.flatten().collect::<Vec<_>>())
                .unwrap_or_default();
            // Files deleted outside Reelstow don't count.
            rows.into_iter().filter(|(_, p)| Path::new(p).is_file()).skip(keep as usize).collect()
        };
        let mut removed = 0;
        for (id, path) in old {
            let p = Path::new(&path);
            let mut files = vec![p.to_path_buf()];
            let t = transcript_path(p);
            if t.is_file() {
                files.push(t);
            }
            if trash::delete_all(&files).is_ok() {
                let conn = self.conn.lock().unwrap();
                let _ = conn.execute("UPDATE episodes SET file_path = NULL WHERE id = ?1", [id]);
                removed += 1;
            }
        }
        if removed > 0 {
            self.changed(Some(show_id), None);
        }
        removed
    }

    /// Stop following a show. Its downloaded episodes stay unless `delete_files`.
    pub fn unsubscribe(&self, show_id: i64, delete_files: bool) -> Result<()> {
        let show = self.show(show_id)?;
        let files: Vec<String> = {
            let conn = self.conn.lock().unwrap();
            let mut st = conn.prepare("SELECT file_path FROM episodes WHERE show_id = ?1 AND file_path IS NOT NULL")?;
            let v = st.query_map([show_id], |r| r.get(0))?.collect::<rusqlite::Result<Vec<String>>>()?;
            conn.execute_batch(&format!(
                "DELETE FROM episode_fts WHERE rowid IN (SELECT id FROM episodes WHERE show_id = {show_id});
                 DELETE FROM line_fts WHERE rowid IN (SELECT t.id FROM transcript_lines t JOIN episodes e ON e.id = t.episode_id WHERE e.show_id = {show_id});
                 DELETE FROM transcript_lines WHERE episode_id IN (SELECT id FROM episodes WHERE show_id = {show_id});
                 DELETE FROM episodes WHERE show_id = {show_id};
                 DELETE FROM shows WHERE id = {show_id};"
            ))?;
            v
        };
        if delete_files {
            for f in files {
                remove_episode_files(Path::new(&f));
            }
            // Only removes the folder when nothing else is in it.
            let _ = std::fs::remove_dir(&show.folder);
        }
        if let Some(p) = show.image_path {
            let _ = std::fs::remove_file(p);
        }
        self.changed(Some(show_id), None);
        Ok(())
    }

    // ------------------------------------------------------------ checking for new episodes

    /// Look for new episodes of one show, or of every show. Runs on the calling thread.
    pub fn check(&self, show_id: Option<i64>) -> Result<usize> {
        if self.checking.swap(true, Ordering::SeqCst) {
            return Ok(0);
        }
        struct Done<'a>(&'a AtomicBool);
        impl Drop for Done<'_> {
            fn drop(&mut self) {
                self.0.store(false, Ordering::SeqCst);
            }
        }
        let _done = Done(&self.checking);
        let shows: Vec<PodcastShow> = match show_id {
            Some(id) => vec![self.show(id)?],
            None => self.shows()?,
        };
        self.emit("checking", show_id, None, 0.0, None);
        let mut total_new = 0;
        for (i, show) in shows.iter().enumerate() {
            match self.check_one(show) {
                Ok(n) => total_new += n,
                Err(e) => {
                    let conn = self.conn.lock().unwrap();
                    let _ = conn.execute(
                        "UPDATE shows SET last_checked = ?2, last_error = ?3 WHERE id = ?1",
                        params![show.id, now_millis(), friendly_error(&e)],
                    );
                }
            }
            self.emit("checking", show_id, None, (i + 1) as f64 / shows.len().max(1) as f64, None);
        }
        let msg = match total_new {
            0 => "No new episodes".to_string(),
            1 => "1 new episode".to_string(),
            n => format!("{n} new episodes"),
        };
        self.emit("checked", show_id, None, 1.0, Some(msg));
        self.changed(show_id, None);
        Ok(total_new)
    }

    fn check_one(&self, show: &PodcastShow) -> Result<usize> {
        let (etag, modified): (Option<String>, Option<String>) = {
            let conn = self.conn.lock().unwrap();
            conn.query_row("SELECT etag, last_modified FROM shows WHERE id = ?1", [show.id], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })?
        };
        let fetched = fetch_feed(&show.feed_url, etag.as_deref(), modified.as_deref())?;
        let now = now_millis();
        let Some(feed) = fetched.feed else {
            // Not changed since the last check.
            let conn = self.conn.lock().unwrap();
            conn.execute("UPDATE shows SET last_checked = ?2, last_error = NULL WHERE id = ?1", params![show.id, now])?;
            return Ok(0);
        };
        let new_ids = self.store_episodes(show.id, &show.title, &feed);
        {
            let conn = self.conn.lock().unwrap();
            conn.execute(
                "UPDATE shows SET last_checked = ?2, last_error = NULL, etag = ?3, last_modified = ?4,
                    author = CASE WHEN ?5 <> '' THEN ?5 ELSE author END,
                    description = CASE WHEN ?6 <> '' THEN ?6 ELSE description END
                 WHERE id = ?1",
                params![show.id, now, fetched.etag, fetched.last_modified, feed.author, feed.description],
            )?;
        }
        if !feed.image.is_empty() && (feed.image != show.image_url || show.image_path.is_none()) {
            {
                let conn = self.conn.lock().unwrap();
                conn.execute("UPDATE shows SET image_url = ?2 WHERE id = ?1", params![show.id, feed.image])?;
            }
            self.save_artwork(show.id, &feed.image);
        }
        // Only episodes published after subscribing count as new (a feed may add old ones).
        let new_ids: Vec<i64> = new_ids
            .into_iter()
            .filter(|id| self.episode(*id).map(|e| e.is_new).unwrap_or(false))
            .collect();
        if show.auto_download {
            for id in new_ids.iter().take(MAX_AUTO_PER_CHECK) {
                let _ = self.download(*id);
            }
        }
        Ok(new_ids.len())
    }

    // ------------------------------------------------------------ downloads

    /// Put an episode in the download queue (or return the download already there).
    pub fn download(&self, episode_id: i64) -> Result<i64> {
        let ep = self.episode(episode_id)?;
        let mgr = manager::get()?;
        if let Some(did) = ep.download_id {
            let busy = mgr
                .list()
                .into_iter()
                .any(|d| d.id == did && (d.status.is_active() || d.status == crate::api::types::DownloadStatus::Paused));
            if busy {
                mgr.resume(did);
                return Ok(did);
            }
        }
        let show = self.show(ep.show_id)?;
        let id = mgr.enqueue(DownloadRequest {
            url: ep.url.clone(),
            title: ep.title.clone(),
            thumbnail: Some(ep.image_url.clone()).filter(|s| !s.is_empty()),
            preset_key: EPISODE_PRESET.into(),
            preset_label: format!("Podcast · {}", show.title),
            output_dir: show.folder.clone(),
            is_playlist: false,
            options: DownloadOptions { episode_id, ..Default::default() },
        })?;
        {
            let conn = self.conn.lock().unwrap();
            conn.execute("UPDATE episodes SET download_id = ?2 WHERE id = ?1", params![episode_id, id])?;
        }
        self.changed(Some(ep.show_id), Some(episode_id));
        Ok(id)
    }

    pub fn set_played(&self, ids: &[i64], played: bool) -> Result<()> {
        {
            let conn = self.conn.lock().unwrap();
            for id in ids {
                conn.execute("UPDATE episodes SET played = ?2 WHERE id = ?1", params![id, played as i64])?;
            }
        }
        self.changed(None, None);
        Ok(())
    }

    pub fn set_show_played(&self, show_id: i64) -> Result<()> {
        {
            let conn = self.conn.lock().unwrap();
            conn.execute("UPDATE episodes SET played = 1 WHERE show_id = ?1", [show_id])?;
        }
        self.changed(Some(show_id), None);
        Ok(())
    }

    /// Delete an episode's file (and its transcript file); the episode stays in the list.
    pub fn delete_file(&self, episode_id: i64) -> Result<()> {
        let path: Option<String> = {
            let conn = self.conn.lock().unwrap();
            conn.query_row("SELECT file_path FROM episodes WHERE id = ?1", [episode_id], |r| r.get(0))?
        };
        if let Some(p) = path {
            remove_episode_files(Path::new(&p));
        }
        {
            let conn = self.conn.lock().unwrap();
            conn.execute("UPDATE episodes SET file_path = NULL WHERE id = ?1", [episode_id])?;
        }
        self.changed(None, Some(episode_id));
        Ok(())
    }

    fn set_file(&self, episode_id: i64, path: &Path) {
        let conn = self.conn.lock().unwrap();
        let _ = conn.execute(
            "UPDATE episodes SET file_path = ?2, downloaded_at = ?3 WHERE id = ?1",
            params![episode_id, path.to_string_lossy(), now_millis()],
        );
    }

    fn show_language(&self, show_id: i64) -> String {
        let conn = self.conn.lock().unwrap();
        let lang: String = conn
            .query_row("SELECT language FROM shows WHERE id = ?1", [show_id], |r| r.get(0))
            .unwrap_or_default();
        let code: String = lang.chars().take_while(|c| c.is_ascii_alphabetic()).collect::<String>().to_ascii_lowercase();
        if code.len() == 2 {
            code
        } else {
            "auto".into()
        }
    }

    // ------------------------------------------------------------ search

    pub fn search(&self, query: &str) -> Result<Vec<EpisodeHit>> {
        let Some(q) = fts_query(query) else { return Ok(Vec::new()) };
        let mut hits = Vec::new();
        let mut seen: HashMap<i64, usize> = HashMap::new();
        let episode_hits: Vec<(i64, String)> = {
            let conn = self.conn.lock().unwrap();
            let mut st = conn.prepare(
                "SELECT rowid, snippet(episode_fts, -1, '[', ']', '…', 14) FROM episode_fts
                 WHERE episode_fts MATCH ?1 ORDER BY bm25(episode_fts, 10.0, 3.0, 1.0) LIMIT 60",
            )?;
            let v = st.query_map([&q], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
            v
        };
        for (id, snippet) in episode_hits {
            if let Ok(e) = self.episode(id) {
                seen.insert(id, 1);
                hits.push(EpisodeHit { episode: e, snippet, at_ms: None });
            }
        }
        let line_hits: Vec<(i64, i64, String)> = {
            let conn = self.conn.lock().unwrap();
            let mut st = conn.prepare(
                "SELECT t.episode_id, t.start_ms, snippet(line_fts, 0, '[', ']', '…', 18) FROM line_fts
                 JOIN transcript_lines t ON t.id = line_fts.rowid
                 WHERE line_fts MATCH ?1 ORDER BY rank LIMIT 200",
            )?;
            let v = st.query_map([&q], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
            v
        };
        for (id, at, snippet) in line_hits {
            let n = seen.entry(id).or_insert(0);
            // A few places per episode is enough.
            if *n >= 3 {
                continue;
            }
            *n += 1;
            if let Ok(e) = self.episode(id) {
                hits.push(EpisodeHit { episode: e, snippet, at_ms: Some(at) });
            }
            if hits.len() >= 150 {
                break;
            }
        }
        Ok(hits)
    }

    // ------------------------------------------------------------ OPML

    pub fn import_opml(&self, path: &Path) -> Result<OpmlImport> {
        let text = std::fs::read_to_string(path).context("reading the file")?;
        let feeds = feed::parse_opml(&text)?;
        let mut result = OpmlImport { found: feeds.len() as i64, added: 0, failed: Vec::new() };
        for f in feeds {
            if self.show_id_for_feed(&f.url).is_some() {
                continue;
            }
            match self.subscribe(&f.url, false) {
                Ok(_) => result.added += 1,
                Err(e) => result.failed.push(format!(
                    "{}: {}",
                    if f.title.is_empty() { &f.url } else { &f.title },
                    friendly_error(&e)
                )),
            }
        }
        self.changed(None, None);
        Ok(result)
    }

    pub fn export_opml(&self, path: &Path) -> Result<()> {
        let feeds: Vec<OpmlFeed> = self
            .shows()?
            .into_iter()
            .map(|s| OpmlFeed { title: s.title, url: s.feed_url })
            .collect();
        std::fs::write(path, feed::write_opml(&feeds))?;
        Ok(())
    }

    // ------------------------------------------------------------ transcripts

    pub fn transcript(&self, episode_id: i64) -> Result<Vec<TranscriptLine>> {
        let conn = self.conn.lock().unwrap();
        let mut st = conn.prepare(
            "SELECT start_ms, end_ms, text FROM transcript_lines WHERE episode_id = ?1 ORDER BY start_ms, id",
        )?;
        let rows = st
            .query_map([episode_id], |r| Ok(TranscriptLine { start_ms: r.get(0)?, end_ms: r.get(1)?, text: r.get(2)? }))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// Queue an episode for transcription (it must be downloaded).
    pub fn transcribe(&self, episode_id: i64) -> Result<()> {
        let ep = self.episode(episode_id)?;
        if ep.file_path.is_none() {
            bail!("download the episode first");
        }
        {
            let conn = self.conn.lock().unwrap();
            conn.execute(
                "UPDATE episodes SET transcript = 'waiting', transcript_error = NULL, transcript_queued = ?2 WHERE id = ?1",
                params![episode_id, now_millis()],
            )?;
        }
        self.changed(Some(ep.show_id), Some(episode_id));
        self.wake_worker();
        Ok(())
    }

    /// Stop or un-queue a transcription.
    pub fn cancel_transcription(&self, episode_id: i64) -> Result<()> {
        {
            let conn = self.conn.lock().unwrap();
            conn.execute(
                "UPDATE episodes SET transcript = CASE WHEN EXISTS (SELECT 1 FROM transcript_lines WHERE episode_id = ?1)
                    THEN 'done' ELSE '' END WHERE id = ?1 AND transcript IN ('waiting', 'working')",
                [episode_id],
            )?;
        }
        let running = *self.transcribing.lock().unwrap();
        if let Some((id, Some(pid))) = running {
            if id == episode_id {
                kill_tree(pid);
            }
        }
        self.changed(None, Some(episode_id));
        Ok(())
    }

    pub fn transcriber_status(&self) -> TranscriberStatus {
        let waiting = {
            let conn = self.conn.lock().unwrap();
            conn.query_row("SELECT COUNT(*) FROM episodes WHERE transcript IN ('waiting','working')", [], |r| r.get(0))
                .unwrap_or(0)
        };
        let installed = transcriber_installed();
        TranscriberStatus {
            installed,
            download_bytes: if installed { 0 } else { WHISPER_ZIP.2 + WHISPER_MODEL.2 },
            waiting,
        }
    }

    fn wake_worker(&self) {
        let (lock, cv) = &self.work;
        *lock.lock().unwrap() = true;
        cv.notify_all();
    }

    fn next_transcription(&self) -> Option<i64> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT id FROM episodes WHERE transcript = 'waiting' ORDER BY transcript_queued, id LIMIT 1",
            [],
            |r| r.get(0),
        )
        .optional()
        .ok()
        .flatten()
    }

    fn transcription_worker(&'static self) {
        loop {
            if transcriber_installed() {
                while let Some(id) = self.next_transcription() {
                    self.run_transcription(id);
                }
            }
            let (lock, cv) = &self.work;
            let mut woken = lock.lock().unwrap();
            if !*woken {
                woken = cv.wait_timeout(woken, Duration::from_secs(60)).unwrap().0;
            }
            *woken = false;
        }
    }

    fn run_transcription(&self, id: i64) {
        {
            let conn = self.conn.lock().unwrap();
            let _ = conn.execute("UPDATE episodes SET transcript = 'working' WHERE id = ?1", [id]);
        }
        *self.transcribing.lock().unwrap() = Some((id, None));
        self.progress.lock().unwrap().insert(id, 0.0);
        self.changed(None, Some(id));
        let result = self.transcribe_now(id);
        *self.transcribing.lock().unwrap() = None;
        self.progress.lock().unwrap().remove(&id);
        // Cancelled meanwhile: the state was already put back.
        let still_working = {
            let conn = self.conn.lock().unwrap();
            conn.query_row("SELECT transcript FROM episodes WHERE id = ?1", [id], |r| r.get::<_, String>(0))
                .map(|s| s == "working")
                .unwrap_or(false)
        };
        if still_working {
            let conn = self.conn.lock().unwrap();
            let _ = match &result {
                Ok(()) => conn.execute("UPDATE episodes SET transcript = 'done', transcript_error = NULL WHERE id = ?1", [id]),
                Err(e) => conn.execute(
                    "UPDATE episodes SET transcript = 'failed', transcript_error = ?2 WHERE id = ?1",
                    params![id, format!("{e:#}")],
                ),
            };
        }
        self.changed(None, Some(id));
    }

    fn transcribe_now(&self, id: i64) -> Result<()> {
        let ep = self.episode(id)?;
        let Some(file) = ep.file_path.clone() else { bail!("the episode's file is gone") };
        let wav = jobs_dir().join(format!("transcribe-{id}.wav"));
        let out_base = jobs_dir().join(format!("transcribe-{id}"));
        let srt = out_base.with_extension("srt");
        let _ = std::fs::remove_file(&srt);
        struct Cleanup(PathBuf, PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = std::fs::remove_file(&self.0);
                let _ = std::fs::remove_file(&self.1);
            }
        }
        let _cleanup = Cleanup(wav.clone(), srt.clone());

        // 16 kHz mono, what whisper reads.
        let mut conv = hidden_command(exe("ffmpeg"))
            .args(["-hide_banner", "-v", "error", "-y", "-i"])
            .arg(&file)
            .args(["-vn", "-ar", "16000", "-ac", "1", "-c:a", "pcm_s16le"])
            .arg(&wav)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .context("starting ffmpeg")?;
        *self.transcribing.lock().unwrap() = Some((id, Some(conv.id())));
        let mut err = String::new();
        if let Some(mut e) = conv.stderr.take() {
            let _ = e.read_to_string(&mut err);
        }
        if !conv.wait()?.success() {
            bail!("could not read the audio: {}", err.lines().last().unwrap_or("").trim());
        }
        if !self.is_working(id) {
            bail!("cancelled");
        }

        let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).clamp(1, 8);
        let lang = self.show_language(ep.show_id);
        let mut child = hidden_command(whisper_exe())
            .arg("-m")
            .arg(whisper_model())
            .arg("-f")
            .arg(&wav)
            .args(["-l", &lang, "-t", &threads.to_string(), "-bs", "1", "-bo", "1", "-osrt", "-pp", "-of"])
            .arg(&out_base)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .context("starting the transcriber")?;
        *self.transcribing.lock().unwrap() = Some((id, Some(child.id())));
        let mut last_lines = Vec::new();
        if let Some(stderr) = child.stderr.take() {
            let mut last_pct = -1i64;
            for line in BufReader::new(stderr).split(b'\n').map_while(|l| l.ok()) {
                let line = String::from_utf8_lossy(&line).trim().to_string();
                if let Some(pct) = line
                    .split("progress =")
                    .nth(1)
                    .and_then(|p| p.trim().trim_end_matches('%').trim().parse::<i64>().ok())
                {
                    if pct != last_pct {
                        last_pct = pct;
                        let p = (pct as f64 / 100.0).clamp(0.0, 1.0);
                        self.progress.lock().unwrap().insert(id, p);
                        self.emit("transcribing", Some(ep.show_id), Some(id), p, None);
                    }
                } else if !line.is_empty() {
                    last_lines.push(line);
                    if last_lines.len() > 4 {
                        last_lines.remove(0);
                    }
                }
            }
        }
        let status = child.wait()?;
        if !self.is_working(id) {
            bail!("cancelled");
        }
        if !status.success() || !srt.exists() {
            bail!("the transcriber stopped: {}", last_lines.join(" "));
        }
        let lines = parse_srt(&std::fs::read_to_string(&srt)?);
        if lines.is_empty() {
            bail!("no speech was found");
        }
        {
            let mut conn = self.conn.lock().unwrap();
            let tx = conn.transaction()?;
            tx.execute(
                "DELETE FROM line_fts WHERE rowid IN (SELECT id FROM transcript_lines WHERE episode_id = ?1)",
                [id],
            )?;
            tx.execute("DELETE FROM transcript_lines WHERE episode_id = ?1", [id])?;
            for l in &lines {
                tx.execute(
                    "INSERT INTO transcript_lines (episode_id, start_ms, end_ms, text) VALUES (?1, ?2, ?3, ?4)",
                    params![id, l.start_ms, l.end_ms, l.text],
                )?;
                let rowid = tx.last_insert_rowid();
                tx.execute("INSERT INTO line_fts (rowid, text) VALUES (?1, ?2)", params![rowid, l.text])?;
            }
            tx.commit()?;
        }
        // A readable copy beside the episode.
        let _ = std::fs::write(transcript_path(Path::new(&file)), transcript_text(&ep, &lines));
        Ok(())
    }

    fn is_working(&self, id: i64) -> bool {
        let conn = self.conn.lock().unwrap();
        conn.query_row("SELECT transcript FROM episodes WHERE id = ?1", [id], |r| r.get::<_, String>(0))
            .map(|s| s == "working")
            .unwrap_or(false)
    }
}

/// Start the background work (checks for new episodes, transcriptions). Safe to call twice.
pub fn start() -> Result<()> {
    let p = get()?;
    if STARTED.swap(true, Ordering::SeqCst) {
        return Ok(());
    }
    std::thread::Builder::new()
        .name("reelstow-transcribe".into())
        .spawn(move || p.transcription_worker())?;
    std::thread::Builder::new().name("reelstow-podcast-check".into()).spawn(move || {
        std::thread::sleep(Duration::from_secs(5));
        loop {
            let hours = manager::get().map(|m| m.settings().podcast_check_hours).unwrap_or(0);
            if hours > 0 && tools::all_installed() {
                let due = now_millis() - hours as i64 * 3_600_000;
                let stale = p.shows().map(|s| s.iter().any(|s| s.last_checked < due)).unwrap_or(false);
                if stale {
                    let _ = p.check(None);
                }
            }
            std::thread::sleep(Duration::from_secs(600));
        }
    })?;
    Ok(())
}

fn friendly_error(e: &anyhow::Error) -> String {
    let s = format!("{e:#}");
    if s.contains("dns error") || s.contains("error sending request") || s.contains("connect") {
        "Could not reach the podcast's website. Check your connection.".into()
    } else if s.contains("404") || s.contains("410") {
        "The feed is gone (the podcast may have moved or ended).".into()
    } else {
        s
    }
}

fn remove_episode_files(path: &Path) {
    let _ = std::fs::remove_file(path);
    let _ = std::fs::remove_file(transcript_path(path));
}

fn transcript_path(audio: &Path) -> PathBuf {
    let stem = audio.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    audio.with_file_name(format!("{stem} (transcript).txt"))
}

fn clock(ms: i64) -> String {
    let s = ms / 1000;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, (s % 3600) / 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

fn transcript_text(ep: &PodcastEpisode, lines: &[TranscriptLine]) -> String {
    let mut s = format!("{}\n{}\n", ep.title, ep.show_title);
    if let Some(d) = date_text(ep.published) {
        s.push_str(&d);
        s.push('\n');
    }
    s.push_str("\nTranscribed on this computer by Reelstow (whisper.cpp); it may contain mistakes.\n\n");
    // A paragraph about every minute, each with its time.
    let mut next_mark = 0;
    for l in lines {
        if l.start_ms >= next_mark {
            s.push_str(&format!("\n\n[{}] ", clock(l.start_ms)));
            next_mark = l.start_ms + 60_000;
        } else {
            s.push(' ');
        }
        s.push_str(l.text.trim());
    }
    s.push('\n');
    s
}

/// SRT -> lines, with whisper's filler ("[Music]", repeated lines) left out.
pub fn parse_srt(text: &str) -> Vec<TranscriptLine> {
    let parse_time = |t: &str| -> Option<i64> {
        let t = t.trim().replace(',', ".");
        let mut parts = t.split(':');
        let h: f64 = parts.next()?.parse().ok()?;
        let m: f64 = parts.next()?.parse().ok()?;
        let s: f64 = parts.next()?.parse().ok()?;
        Some(((h * 3600.0 + m * 60.0 + s) * 1000.0).round() as i64)
    };
    let mut out: Vec<TranscriptLine> = Vec::new();
    let text = text.replace("\r\n", "\n");
    for block in text.split("\n\n") {
        let mut lines = block.lines().filter(|l| !l.trim().is_empty());
        let Some(mut first) = lines.next() else { continue };
        if !first.contains("-->") {
            match lines.next() {
                Some(l) => first = l,
                None => continue,
            }
        }
        let Some((a, b)) = first.split_once("-->") else { continue };
        let (Some(start), Some(end)) = (parse_time(a), parse_time(b)) else { continue };
        let words = lines.collect::<Vec<_>>().join(" ").trim().to_string();
        let bare = words.trim_matches(|c: char| c == '[' || c == ']' || c == '(' || c == ')' || c == '*').to_lowercase();
        let filler = words.is_empty()
            || ((words.starts_with('[') || words.starts_with('(')) && words.len() < 30)
            || ["music", "blank_audio", "silence", "applause", "laughter"].contains(&bare.as_str());
        if filler || out.last().is_some_and(|l| l.text == words) {
            continue;
        }
        out.push(TranscriptLine { start_ms: start, end_ms: end, text: words });
    }
    out
}

// ---------------------------------------------------------------- network

struct Fetched {
    /// None when the feed has not changed since the given ETag / date.
    feed: Option<Feed>,
    final_url: Option<String>,
    etag: Option<String>,
    last_modified: Option<String>,
}

fn fetch_feed(url: &str, etag: Option<&str>, modified: Option<&str>) -> Result<Fetched> {
    // YouTube's feeds fail now and then with a server error that clears in seconds.
    // Then the channel's own page is read with yt-dlp instead.
    let youtube = url.contains("youtube.com/feeds/");
    let tries = if youtube { 2 } else { 1 };
    let mut attempt = 0;
    loop {
        attempt += 1;
        match fetch_feed_once(url, etag, modified) {
            Err(_) if attempt < tries => std::thread::sleep(Duration::from_secs(3)),
            Err(e) if youtube => {
                return youtube_feed_via_ytdlp(url)
                    .map(|feed| Fetched { feed: Some(feed), final_url: None, etag: None, last_modified: None })
                    .map_err(|e2| e.context(format!("{e2:#}")))
            }
            r => return r,
        }
    }
}

/// A YouTube channel's or playlist's latest videos, listed by yt-dlp, as a feed.
fn youtube_feed_via_ytdlp(feed_url: &str) -> Result<Feed> {
    use super::ytdlp;
    let u = reqwest::Url::parse(feed_url)?;
    let q = |k: &str| u.query_pairs().find(|(n, _)| n == k).map(|(_, v)| v.to_string());
    let list_url = match (q("channel_id"), q("playlist_id")) {
        (Some(c), _) => format!("https://www.youtube.com/channel/{c}/videos"),
        (None, Some(p)) => format!("https://www.youtube.com/playlist?list={p}"),
        _ => bail!("not a YouTube channel or playlist"),
    };
    let settings = manager::get()?.settings();
    let mut args = ytdlp::base_args(&settings);
    args.extend(
        [
            "--flat-playlist", "-J", "--playlist-end", "20",
            // Dates from "3 days ago"; enough to tell new videos from old ones.
            "--extractor-args", "youtubetab:approximate_date", "--",
        ]
        .map(String::from),
    );
    args.push(list_url.clone());
    let v = ytdlp::run_json(&args)?;
    let s = |v: &serde_json::Value, k: &str| v.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string();
    let last_thumb = |v: &serde_json::Value| {
        v.get("thumbnails")
            .and_then(|t| t.as_array())
            .and_then(|a| a.last())
            .map(|t| s(t, "url"))
            .unwrap_or_default()
    };
    let channel = [s(&v, "channel"), s(&v, "uploader"), s(&v, "title")]
        .into_iter()
        .find(|x| !x.is_empty())
        .unwrap_or_default();
    let episodes = v
        .get("entries")
        .and_then(|e| e.as_array())
        .map(|a| a.as_slice())
        .unwrap_or_default()
        .iter()
        .filter_map(|e| {
            let id = s(e, "id");
            if id.is_empty() || s(e, "url").contains("/shorts/") {
                return None;
            }
            let url = format!("https://www.youtube.com/watch?v={id}");
            Some(feed::FeedEpisode {
                // The same id the feed uses, so both ways find the same episodes.
                guid: format!("yt:video:{id}"),
                title: s(e, "title"),
                description: s(e, "description"),
                published: e.get("timestamp").and_then(|t| t.as_i64()).unwrap_or(0) * 1000,
                duration_secs: e.get("duration").and_then(|d| d.as_f64()).unwrap_or(0.0) as i64,
                link: url.clone(),
                url,
                mime: feed::WEB_VIDEO.into(),
                size: 0,
                image: last_thumb(e),
                season: 0,
                number: 0,
            })
        })
        .collect();
    Ok(Feed {
        title: channel.clone(),
        author: channel,
        description: s(&v, "description"),
        link: [s(&v, "channel_url"), s(&v, "webpage_url")].into_iter().find(|x| !x.is_empty()).unwrap_or(list_url),
        image: String::new(),
        language: String::new(),
        episodes,
    })
}

fn fetch_feed_once(url: &str, etag: Option<&str>, modified: Option<&str>) -> Result<Fetched> {
    let c = client(45)?;
    let mut req = c.get(url).header("Accept", "application/rss+xml, application/atom+xml, application/xml, text/xml, */*");
    if let Some(e) = etag {
        req = req.header("If-None-Match", e);
    }
    if let Some(m) = modified {
        req = req.header("If-Modified-Since", m);
    }
    let resp = req.send().with_context(|| format!("fetching {url}"))?;
    let header = |name: &str| resp.headers().get(name).and_then(|v| v.to_str().ok()).map(str::to_string);
    let etag = header("etag");
    let last_modified = header("last-modified");
    let final_url = Some(resp.url().to_string()).filter(|u| u != url);
    if resp.status().as_u16() == 304 {
        return Ok(Fetched { feed: None, final_url, etag, last_modified });
    }
    let resp = resp.error_for_status()?;
    let bytes = resp.bytes()?;
    let text = String::from_utf8_lossy(&bytes);
    let feed = feed::parse(&text).context("reading the feed")?;
    Ok(Fetched { feed: Some(feed), final_url, etag, last_modified })
}

/// A feed, or a web page whose head links to one. Returns the feed's address and the feed.
fn fetch_feed_or_page(url: &str) -> Result<(String, Feed)> {
    let c = client(45)?;
    let resp = c.get(url).send().and_then(|r| r.error_for_status()).with_context(|| format!("opening {url}"))?;
    let final_url = resp.url().to_string();
    let text = resp.text()?;
    if let Ok(f) = feed::parse(&text) {
        return Ok((final_url, f));
    }
    let Some(link) = feed::find_feed_link(&text, &final_url) else {
        bail!("no podcast was found at this address. Try the podcast's feed (RSS) address, or search by name.");
    };
    let fetched = fetch_feed(&link, None, None)?;
    let feed = fetched.feed.ok_or_else(|| anyhow!("the feed is empty"))?;
    if feed.episodes.is_empty() {
        bail!("this site's feed has no episodes (it may be a blog, not a podcast)");
    }
    Ok((fetched.final_url.unwrap_or(link), feed))
}

fn apple_id(url: &str) -> Option<String> {
    let i = url.find("/id")?;
    let id: String = url[i + 3..].chars().take_while(|c| c.is_ascii_digit()).collect();
    (!id.is_empty()).then_some(id)
}

fn itunes_results(url: reqwest::Url) -> Result<Vec<PodcastFound>> {
    let bytes = client(30)?
        .get(url)
        .send()
        .and_then(|r| r.error_for_status())
        .context("searching the podcast directory")?
        .bytes()?;
    let v: serde_json::Value = serde_json::from_slice(&bytes)?;
    let s = |r: &serde_json::Value, k: &str| r.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string();
    Ok(v.get("results")
        .and_then(|r| r.as_array())
        .map(|a| a.as_slice())
        .unwrap_or_default()
        .iter()
        .filter(|r| r.get("feedUrl").and_then(|f| f.as_str()).is_some())
        .map(|r| PodcastFound {
            title: s(r, "collectionName"),
            author: s(r, "artistName"),
            feed_url: s(r, "feedUrl"),
            image_url: [s(r, "artworkUrl600"), s(r, "artworkUrl100")]
                .into_iter()
                .find(|x| !x.is_empty())
                .unwrap_or_default(),
            genre: s(r, "primaryGenreName"),
            episode_count: r.get("trackCount").and_then(|x| x.as_i64()).unwrap_or(0),
            subscribed_id: None,
        })
        .collect())
}

fn itunes_search(term: &str) -> Result<Vec<PodcastFound>> {
    let url = reqwest::Url::parse_with_params(
        "https://itunes.apple.com/search",
        &[("media", "podcast"), ("entity", "podcast"), ("limit", "25"), ("term", term)],
    )?;
    itunes_results(url)
}

fn itunes_lookup(id: &str) -> Result<PodcastFound> {
    let url = reqwest::Url::parse_with_params("https://itunes.apple.com/lookup", &[("id", id), ("entity", "podcast")])?;
    itunes_results(url)?
        .into_iter()
        .next()
        .ok_or_else(|| anyhow!("Apple's directory has no feed for this podcast"))
}

// ---------------------------------------------------------------- episode download

/// Download one episode for the queue: resumes a partial file, then writes the tags
/// (title, show, artist, date, number, notes, cover art). Returns the saved file.
pub fn download_job(
    url: &str,
    output_dir: &str,
    episode_id: i64,
    progress: &dyn Fn(i64, i64, f64, i64),
    stop: &dyn Fn() -> bool,
) -> Result<Option<String>> {
    let p = get()?;
    let ep = p.episode(episode_id).ok();
    let show = ep.as_ref().and_then(|e| p.show(e.show_id).ok());
    let folder = PathBuf::from(show.as_ref().map(|s| s.folder.clone()).unwrap_or_else(|| output_dir.to_string()));
    std::fs::create_dir_all(&folder).with_context(|| format!("creating {}", folder.display()))?;

    let mime = {
        let conn = p.conn.lock().unwrap();
        conn.query_row("SELECT mime FROM episodes WHERE id = ?1", [episode_id], |r| r.get::<_, String>(0))
            .unwrap_or_default()
    };
    let web_video = mime == feed::WEB_VIDEO;
    let ext = if web_video { "m4a".to_string() } else { extension_for(url, &mime) };
    let title = ep.as_ref().map(|e| e.title.clone()).unwrap_or_else(|| "Episode".into());
    let stem = match ep.as_ref().and_then(|e| date_text(e.published)) {
        Some(d) => format!("{d} {}", safe_name(&title, 110)),
        None => safe_name(&title, 120),
    };
    let mut target = folder.join(format!("{stem}.{ext}"));
    let mut n = 2;
    while target.exists() && ep.as_ref().and_then(|e| e.file_path.as_deref()) != Some(&target.to_string_lossy()) {
        target = folder.join(format!("{stem} ({n}).{ext}"));
        n += 1;
    }
    let mut part = PathBuf::from(format!("{}.part", target.to_string_lossy()));
    let mut ext = ext;

    if web_video {
        // yt-dlp picks the file type; the name follows it (normally M4A).
        part = fetch_web_audio(url, &target.with_extension("download"), progress, stop)?;
        let got = part.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
        if !got.is_empty() && got != ext {
            ext = got;
            target = target.with_extension(&ext);
        }
    } else {
        fetch_resumable(url, &part, progress, stop)?;
    }

    let tagged = match (&ep, &show) {
        (Some(e), Some(s)) => tag_file(&part, &target, &ext, e, s).is_ok(),
        _ => false,
    };
    if !tagged {
        if target.exists() {
            let _ = std::fs::remove_file(&target);
        }
        std::fs::rename(&part, &target).context("saving the episode")?;
    } else {
        let _ = std::fs::remove_file(&part);
    }
    if let Some(e) = &ep {
        p.set_file(e.id, &target);
        if show.as_ref().is_some_and(|s| s.transcribe) && transcriber_installed() {
            let _ = p.transcribe(e.id);
        }
        p.prune(e.show_id);
        p.changed(Some(e.show_id), Some(e.id));
    }
    Ok(Some(target.to_string_lossy().to_string()))
}

/// A web video's sound (YouTube), saved with yt-dlp as `<base>.<type>` (normally M4A).
/// yt-dlp continues a partial download by itself. Returns the saved file.
fn fetch_web_audio(
    url: &str,
    base: &Path,
    progress: &dyn Fn(i64, i64, f64, i64),
    stop: &dyn Fn() -> bool,
) -> Result<PathBuf> {
    use super::ytdlp;
    let ytdlp_exe = exe("yt-dlp");
    if !ytdlp_exe.exists() {
        bail!("yt-dlp is not installed yet");
    }
    let settings = manager::get()?.settings();
    let mut args = ytdlp::base_args(&settings);
    if settings.speed_limit_kbps > 0 {
        args.push("--limit-rate".into());
        args.push(format!("{}K", settings.speed_limit_kbps));
    }
    args.extend(
        [
            "--newline", "--no-warnings", "--progress", "--no-mtime", "--no-playlist",
            "--socket-timeout", "30", "--retries", "10",
            // M4A sound when offered, else the small MP4 (its sound is kept when tagging).
            "-f", "bestaudio[ext=m4a]/18/best[ext=mp4]/bestaudio/best",
            "--progress-template",
        ]
        .map(String::from),
    );
    args.push(format!(
        "download:{}%(progress.status)s|%(progress.downloaded_bytes)s|%(progress.total_bytes)s|%(progress.total_bytes_estimate)s|%(progress.speed)s|%(progress.eta)s|NA|NA|NA|NA|NA",
        ytdlp::PROGRESS_TAG
    ));
    args.push("-o".into());
    // yt-dlp reads '%' in the output name as a template field.
    args.push(format!("{}.%(ext)s", base.to_string_lossy().replace('%', "%%")));
    args.push("--print".into());
    args.push("after_move:SAVED|%(filepath)s".into());
    args.push("--".into());
    args.push(url.to_string());

    let mut child = hidden_command(&ytdlp_exe)
        .args(&args)
        .env("PYTHONIOENCODING", "utf-8")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("starting yt-dlp")?;
    let pid = child.id();
    let (tx, rx) = std::sync::mpsc::channel::<(bool, String)>();
    for (is_err, pipe) in [
        (false, child.stdout.take().map(|s| Box::new(s) as Box<dyn Read + Send>)),
        (true, child.stderr.take().map(|s| Box::new(s) as Box<dyn Read + Send>)),
    ] {
        let Some(pipe) = pipe else { continue };
        let tx = tx.clone();
        std::thread::spawn(move || {
            // Read bytes: a message in another code page must not end the reading.
            let mut reader = BufReader::new(pipe);
            let mut buf = Vec::new();
            while reader.read_until(b'\n', &mut buf).map(|n| n > 0).unwrap_or(false) {
                let line = String::from_utf8_lossy(&buf).trim_end().to_string();
                buf.clear();
                if tx.send((is_err, line)).is_err() {
                    break;
                }
            }
        });
    }
    drop(tx);
    let mut errors: Vec<String> = Vec::new();
    let mut saved: Option<PathBuf> = None;
    loop {
        if stop() {
            kill_tree(pid);
            let _ = child.wait();
            bail!("stopped");
        }
        match rx.recv_timeout(Duration::from_millis(250)) {
            Ok((is_err, line)) => {
                if let Some(p) = ytdlp::parse_progress(&line) {
                    progress(p.downloaded, p.total, p.speed, p.eta.max(-1));
                } else if let Some(f) = line.strip_prefix("SAVED|").filter(|_| !is_err) {
                    saved = Some(PathBuf::from(f.trim()));
                } else if line.starts_with("ERROR:") || (is_err && line.contains("ERROR")) {
                    errors.push(line.trim_start_matches("ERROR:").trim().to_string());
                }
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    let status = child.wait()?;
    let saved = saved.filter(|p| p.is_file());
    let (true, Some(saved)) = (status.success(), saved) else {
        let msg = errors.join("\n");
        bail!("{}", ytdlp::friendly_error(if msg.is_empty() { "yt-dlp could not download this video" } else { &msg }));
    };
    let size = std::fs::metadata(&saved).map(|m| m.len() as i64).unwrap_or(0);
    progress(size, size, 0.0, 0);
    Ok(saved)
}

/// The sharing picture of a web page (a YouTube channel's avatar, for example).
fn page_image(url: &str) -> Option<String> {
    let html = client(20).ok()?.get(url).send().ok()?.error_for_status().ok()?.text().ok()?;
    feed::find_page_image(&html)
}

fn fetch_resumable(
    url: &str,
    part: &Path,
    progress: &dyn Fn(i64, i64, f64, i64),
    stop: &dyn Fn() -> bool,
) -> Result<()> {
    let c = client(60)?;
    let have = std::fs::metadata(part).map(|m| m.len()).unwrap_or(0);
    let mut req = c.get(url);
    if have > 0 {
        req = req.header("Range", format!("bytes={have}-"));
    }
    let mut resp = req.send().with_context(|| "could not reach the podcast's server".to_string())?;
    if resp.status().as_u16() == 416 && have > 0 {
        // Already complete.
        return Ok(());
    }
    let resp_status = resp.status();
    if !resp_status.is_success() {
        bail!("the podcast's server answered {resp_status}");
    }
    let resumed = resp_status.as_u16() == 206;
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .append(resumed)
        .truncate(!resumed)
        .open(part)?;
    let mut done = if resumed { have as i64 } else { 0 };
    let total = resp.content_length().map(|l| l as i64 + done).unwrap_or(0);
    let mut buf = vec![0u8; 128 * 1024];
    let started = Instant::now();
    let start_done = done;
    let mut last = Instant::now() - Duration::from_secs(1);
    loop {
        if stop() {
            bail!("stopped");
        }
        let n = resp.read(&mut buf).context("the download was interrupted")?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n])?;
        done += n as i64;
        if last.elapsed() > Duration::from_millis(250) {
            last = Instant::now();
            let secs = started.elapsed().as_secs_f64().max(0.1);
            let speed = (done - start_done) as f64 / secs;
            let eta = if total > 0 && speed > 0.0 { ((total - done) as f64 / speed) as i64 } else { -1 };
            progress(done, total, speed, eta);
        }
    }
    file.flush()?;
    if total > 0 && done < total {
        bail!("the download stopped early. Try again to continue it.");
    }
    progress(done, done.max(total), 0.0, 0);
    Ok(())
}

fn tag_file(input: &Path, target: &Path, ext: &str, ep: &PodcastEpisode, show: &PodcastShow) -> Result<()> {
    let tmp = target.with_file_name(format!(
        "{}.tagging.{ext}",
        target.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default()
    ));
    let audio_only = AUDIO_EXTS.contains(&ext);
    let can_hold_cover = ["mp3", "m4a", "m4b", "flac"].contains(&ext);
    // The episode's own picture, else the show's.
    let cover = if can_hold_cover { cover_for(ep, show) } else { None };

    let mut cmd = hidden_command(exe("ffmpeg"));
    cmd.args(["-hide_banner", "-v", "error", "-y", "-i"]).arg(input);
    if let Some(c) = &cover {
        cmd.arg("-i").arg(c);
        cmd.args(["-map", "0:a", "-map", "1:v:0", "-c:a", "copy", "-c:v", "mjpeg", "-q:v", "3"]);
        cmd.args(["-vf", "scale='min(1000,iw)':-1", "-disposition:v:0", "attached_pic"]);
    } else if audio_only {
        cmd.args(["-map", "0:a", "-c", "copy"]);
    } else {
        cmd.args(["-map", "0", "-c", "copy"]);
    }
    let artist = if show.author.is_empty() { show.title.clone() } else { show.author.clone() };
    let mut meta: Vec<(&str, String)> = vec![
        ("title", ep.title.clone()),
        ("album", show.title.clone()),
        ("artist", artist.clone()),
        ("album_artist", artist),
        ("genre", "Podcast".into()),
    ];
    if let Some(d) = date_text(ep.published) {
        meta.push(("date", if ext == "mp3" { d[..4].to_string() } else { d }));
    }
    if ep.number > 0 {
        meta.push(("track", ep.number.to_string()));
    }
    if ep.season > 0 {
        meta.push(("disc", ep.season.to_string()));
    }
    if !ep.description.is_empty() {
        let notes: String = ep.description.chars().take(2000).collect();
        meta.push(("comment", notes.clone()));
        if !["mp3"].contains(&ext) {
            meta.push(("description", notes));
        }
    }
    if !ep.link.is_empty() {
        meta.push(("website", ep.link.clone()));
    }
    for (k, v) in meta {
        cmd.arg("-metadata").arg(format!("{k}={v}"));
    }
    if ext == "mp3" {
        cmd.args(["-id3v2_version", "3", "-write_id3v1", "0"]);
    }
    cmd.arg(&tmp);
    let out = cmd.stdin(Stdio::null()).output().context("starting ffmpeg")?;
    if !out.status.success() || std::fs::metadata(&tmp).map(|m| m.len()).unwrap_or(0) == 0 {
        let _ = std::fs::remove_file(&tmp);
        bail!("tagging failed: {}", String::from_utf8_lossy(&out.stderr).trim());
    }
    if target.exists() {
        std::fs::remove_file(target)?;
    }
    std::fs::rename(&tmp, target)?;
    Ok(())
}

fn cover_for(ep: &PodcastEpisode, show: &PodcastShow) -> Option<PathBuf> {
    if !ep.image_url.is_empty() && ep.image_url != show.image_url {
        let path = jobs_dir().join(format!("cover-{}.img", ep.id));
        let ok = client(30)
            .ok()
            .and_then(|c| c.get(&ep.image_url).send().ok())
            .filter(|r| r.status().is_success())
            .and_then(|r| r.bytes().ok())
            .filter(|b| b.len() > 200)
            .map(|b| std::fs::write(&path, &b).is_ok())
            .unwrap_or(false);
        if ok {
            return Some(path);
        }
    }
    show.image_path.as_ref().map(PathBuf::from)
}

// ---------------------------------------------------------------- the transcriber

/// whisper.cpp for Windows (x64, CPU), pinned: (address, sha256, size).
const WHISPER_ZIP: (&str, &str, i64) = (
    "https://github.com/ggml-org/whisper.cpp/releases/download/b5907/whisper-bin-x64.zip",
    "ecca07b277d943e9b9f4712856a144b857271a6b333104e511e1988e80db582b",
    9_168_428,
);
/// The multilingual "base" model, quantized: quick on an ordinary CPU, good enough to search.
const WHISPER_MODEL: (&str, &str, i64) = (
    "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-base-q5_1.bin",
    "422f1ae452ade6f30a004d7e5c6a43195e4433bc370bf23fac9cc591f01a8898",
    59_707_625,
);

fn whisper_dir() -> PathBuf {
    bin_dir().join("whisper")
}

fn whisper_exe() -> PathBuf {
    whisper_dir().join("whisper-cli.exe")
}

fn whisper_model() -> PathBuf {
    whisper_dir().join("ggml-base-q5_1.bin")
}

pub fn transcriber_installed() -> bool {
    whisper_exe().exists() && whisper_model().exists()
}

/// Download and check the transcriber (about 70 MB, once).
pub fn install_transcriber(report: &dyn Fn(ToolProgress)) -> Result<()> {
    let dir = whisper_dir();
    std::fs::create_dir_all(&dir)?;
    let c = tools::client()?;
    let step = |tool: &str, stage: &str, done: i64, total: i64, message: Option<String>| {
        report(ToolProgress { tool: tool.into(), stage: stage.into(), downloaded: done, total, message })
    };
    let result = (|| -> Result<()> {
        if !whisper_exe().exists() {
            let tmp = dir.join("whisper.zip.download");
            let hash = tools::download_to(&c, WHISPER_ZIP.0, &tmp, |d, t| step("transcriber", "download", d, t, None))?;
            step("transcriber", "verify", 0, 0, None);
            if !hash.eq_ignore_ascii_case(WHISPER_ZIP.1) {
                let _ = std::fs::remove_file(&tmp);
                bail!("the transcriber's download did not match its checksum");
            }
            step("transcriber", "extract", 0, 0, None);
            let file = std::fs::File::open(&tmp)?;
            let mut zip = zip::ZipArchive::new(file)?;
            for i in 0..zip.len() {
                let mut entry = zip.by_index(i)?;
                let Some(name) = entry.enclosed_name().and_then(|p| p.file_name().map(|f| f.to_string_lossy().to_string())) else {
                    continue;
                };
                let lower = name.to_ascii_lowercase();
                if lower == "whisper-cli.exe" || (lower.ends_with(".dll") && lower != "sdl2.dll") {
                    let out_path = dir.join(&name);
                    let mut out = std::fs::File::create(&out_path)?;
                    std::io::copy(&mut entry, &mut out)?;
                }
            }
            let _ = std::fs::remove_file(&tmp);
            if !whisper_exe().exists() {
                bail!("the transcriber's archive did not contain the program");
            }
        }
        if !whisper_model().exists() {
            let tmp = dir.join("model.download");
            let hash = tools::download_to(&c, WHISPER_MODEL.0, &tmp, |d, t| step("speech model", "download", d, t, None))?;
            step("speech model", "verify", 0, 0, None);
            if !hash.eq_ignore_ascii_case(WHISPER_MODEL.1) {
                let _ = std::fs::remove_file(&tmp);
                bail!("the speech model's download did not match its checksum");
            }
            tools::replace_file(&tmp, &whisper_model())?;
        }
        Ok(())
    })();
    match &result {
        Ok(()) => step("", "all_done", 0, 0, None),
        Err(e) => step("", "all_done", 0, 0, Some(format!("{e:#}"))),
    }
    if let Ok(p) = get() {
        p.wake_worker();
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_queries() {
        assert_eq!(safe_name("What? A \"show\": part 1/2...", 80), "What A show part 1 2");
        assert_eq!(safe_name("con", 10), "_con");
        assert_eq!(safe_name("   ", 10), "Untitled");
        assert_eq!(fts_query("rust's ownership"), Some("\"rust's\" \"ownership\"*".into()));
        assert_eq!(fts_query("  -- "), None);
        assert_eq!(extension_for("https://x.org/a/b.M4A?x=1", ""), "m4a");
        assert_eq!(extension_for("https://x.org/play?id=1", "audio/mpeg"), "mp3");
        assert_eq!(extension_for("https://x.org/play", "video/mp4"), "mp4");
        assert_eq!(date_text(feed::parse_date("Wed, 23 Dec 2026 14:40:04 +0000")).as_deref(), Some("2026-12-23"));
        assert_eq!(date_text(0), None);
        assert_eq!(apple_id("https://podcasts.apple.com/us/podcast/up-first/id1222114325?i=1"), Some("1222114325".into()));
    }

    #[test]
    fn reads_srt() {
        let srt = "1\n00:00:00,000 --> 00:00:02,500\n [Music]\n\n2\n00:00:02,500 --> 00:00:06,000\n Hello and welcome.\n\n3\n00:00:06,000 --> 00:00:07,000\n Hello and welcome.\n\n4\n01:00:00,000 --> 01:00:01,250\n Bye now.\n";
        let lines = parse_srt(srt);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].text, "Hello and welcome.");
        assert_eq!(lines[0].start_ms, 2500);
        assert_eq!(lines[1].start_ms, 3_600_000);
        assert_eq!(lines[1].end_ms, 3_601_250);
        assert_eq!(clock(3_725_000), "1:02:05");
    }

    #[test]
    fn library_without_network() {
        let path = std::env::temp_dir().join(format!("reelstow-pod-{}.db", now_millis()));
        let conn = open_db(&path).unwrap();
        let p = Podcasts {
            conn: Mutex::new(conn),
            emitter: Mutex::new(None),
            checking: AtomicBool::new(false),
            work: (Mutex::new(false), Condvar::new()),
            transcribing: Mutex::new(None),
            progress: Mutex::new(HashMap::new()),
        };
        {
            let c = p.conn.lock().unwrap();
            c.execute(
                "INSERT INTO shows (feed_url, title, folder, added_at) VALUES ('https://x.org/f', 'Show', 'C:/x', 1000)",
                [],
            )
            .unwrap();
        }
        let feed = feed::parse(
            r#"<rss><channel><title>Show</title>
            <item><guid>a</guid><title>Old one</title><pubDate>1 Jan 1970 00:00:00 GMT</pubDate><description>about cats</description><enclosure url="https://x.org/a.mp3"/></item>
            <item><guid>b</guid><title>New one</title><pubDate>Wed, 23 Dec 2026 14:40:04 +0000</pubDate><description>about dogs</description><enclosure url="https://x.org/b.mp3"/></item>
            </channel></rss>"#,
        )
        .unwrap();
        let added = p.store_episodes(1, "Show", &feed);
        assert_eq!(added.len(), 2);
        // Newest first.
        assert_eq!(p.episode(added[0]).unwrap().title, "New one");
        assert!(p.store_episodes(1, "Show", &feed).is_empty());
        let all = p.episodes(None, EpisodeView::Latest, 0).unwrap();
        assert_eq!(all.len(), 2);
        let new = p.episodes(Some(1), EpisodeView::New, 0).unwrap();
        assert_eq!(new.len(), 1);
        assert!(new[0].is_new);
        let shows = p.shows().unwrap();
        assert_eq!((shows[0].episode_count, shows[0].unplayed), (2, 1));
        p.set_played(&[new[0].id], true).unwrap();
        assert!(p.episodes(None, EpisodeView::New, 0).unwrap().is_empty());
        let hits = p.search("dog").unwrap();
        assert_eq!(hits.len(), 1);
        assert!(hits[0].snippet.contains("[dogs]"));
        // A transcript line is found too, with its time.
        {
            let c = p.conn.lock().unwrap();
            c.execute("INSERT INTO transcript_lines (episode_id, start_ms, end_ms, text) VALUES (?1, 61000, 63000, 'the zebra crossing')", [added[1]]).unwrap();
            let rid = c.last_insert_rowid();
            c.execute("INSERT INTO line_fts (rowid, text) VALUES (?1, 'the zebra crossing')", [rid]).unwrap();
        }
        let hits = p.search("zebra").unwrap();
        assert_eq!(hits[0].at_ms, Some(61000));
        assert_eq!(p.transcript(added[1]).unwrap().len(), 1);
        drop(p);
        let _ = std::fs::remove_file(&path);
    }
}
