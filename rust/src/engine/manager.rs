//! The download queue: runs up to N yt-dlp jobs at once, tracks progress, persists state.

use std::collections::{BTreeMap, HashMap};
use std::io::{BufRead, BufReader, Read};
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::{mpsc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

use anyhow::{bail, Result};

use super::paths::{
    data_dir, default_download_dir, exe, hidden_command, jobs_dir, kill_tree, legacy_download_dir,
    now_millis,
};
use super::store::Store;
use super::ytdlp;
use crate::api::types::{AppSettings, DownloadItem, DownloadRequest, DownloadStatus};

type Emitter = Box<dyn Fn(DownloadItem) + Send + Sync>;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Stop {
    No,
    Cancel,
    Pause,
}

struct Running {
    pid: Option<u32>,
    stop: Stop,
}

struct State {
    items: BTreeMap<i64, DownloadItem>,
    running: HashMap<i64, Running>,
    max_concurrent: usize,
}

pub struct Manager {
    store: Mutex<Store>,
    state: Mutex<State>,
    cv: Condvar,
    emitter: Mutex<Option<Emitter>>,
}

static MANAGER: OnceLock<Manager> = OnceLock::new();

pub fn get() -> Result<&'static Manager> {
    if let Some(m) = MANAGER.get() {
        return Ok(m);
    }
    let store = Store::open(&data_dir().join("reelstow.db"))?;
    migrate_download_folder(&store);
    let mut items = BTreeMap::new();
    for mut it in store.all()? {
        // Anything interrupted by the last shutdown goes back in the queue (yt-dlp resumes .part files).
        if it.status.is_active() {
            it.status = DownloadStatus::Queued;
            it.stage = "Waiting".into();
            let _ = store.save(&it);
        }
        items.insert(it.id, it);
    }
    let max_concurrent = store
        .get_setting("max_concurrent")
        .and_then(|v| v.parse().ok())
        .unwrap_or(3usize)
        .clamp(1, 8);
    let mgr = Manager {
        store: Mutex::new(store),
        state: Mutex::new(State {
            items,
            running: HashMap::new(),
            max_concurrent,
        }),
        cv: Condvar::new(),
        emitter: Mutex::new(None),
    };
    if MANAGER.set(mgr).is_ok() {
        std::thread::Builder::new()
            .name("reelstow-dispatcher".into())
            .spawn(|| dispatcher(MANAGER.get().unwrap()))?;
    }
    Ok(MANAGER.get().unwrap())
}

fn dispatcher(mgr: &'static Manager) {
    let mut st = mgr.state.lock().unwrap();
    loop {
        if super::tools::all_installed() && !super::tools::busy() {
            let waiting: Vec<i64> = st
                .items
                .values()
                .filter(|i| i.status == DownloadStatus::Queued && !st.running.contains_key(&i.id))
                .map(|i| i.id)
                .collect();
            for id in waiting {
                if st.running.len() >= st.max_concurrent {
                    break;
                }
                st.running.insert(id, Running { pid: None, stop: Stop::No });
                std::thread::spawn(move || run_job(mgr, id));
            }
        }
        // Wake on changes, and periodically in case tools finished installing.
        st = mgr.cv.wait_timeout(st, Duration::from_secs(2)).unwrap().0;
    }
}

impl Manager {
    pub fn set_emitter(&self, f: Emitter) {
        *self.emitter.lock().unwrap() = Some(f);
    }

    fn emit(&self, item: DownloadItem) {
        if let Some(f) = self.emitter.lock().unwrap().as_ref() {
            f(item);
        }
    }

    pub fn wake(&self) {
        self.cv.notify_all();
    }

    pub fn list(&self) -> Vec<DownloadItem> {
        self.state.lock().unwrap().items.values().cloned().collect()
    }

    pub fn enqueue(&self, req: DownloadRequest) -> Result<i64> {
        if req.url.trim().is_empty() {
            bail!("URL is empty");
        }
        let created_at = now_millis();
        let id = self.store.lock().unwrap().insert(&req, created_at)?;
        let item = DownloadItem {
            id,
            url: req.url,
            title: req.title,
            thumbnail: req.thumbnail,
            preset_key: req.preset_key,
            preset_label: req.preset_label,
            output_dir: req.output_dir,
            is_playlist: req.is_playlist,
            options: req.options,
            file_path: None,
            status: DownloadStatus::Queued,
            progress: 0.0,
            downloaded_bytes: 0,
            total_bytes: 0,
            speed_bps: 0.0,
            eta_secs: -1,
            stage: "Waiting".into(),
            error: None,
            created_at,
            finished_at: None,
            removed: false,
        };
        self.state.lock().unwrap().items.insert(id, item.clone());
        self.emit(item);
        self.wake();
        Ok(id)
    }

    pub fn cancel(&self, id: i64) {
        self.stop(id, Stop::Cancel);
    }

    /// Stop a download but keep its partial file, to continue later.
    pub fn pause(&self, id: i64) {
        self.stop(id, Stop::Pause);
    }

    pub fn resume(&self, id: i64) {
        let item = {
            let mut st = self.state.lock().unwrap();
            let Some(it) = st.items.get_mut(&id) else { return };
            if it.status != DownloadStatus::Paused {
                return;
            }
            it.status = DownloadStatus::Queued;
            it.stage = "Waiting".into();
            it.clone()
        };
        let _ = self.store.lock().unwrap().save(&item);
        self.emit(item);
        self.wake();
    }

    pub fn pause_all(&self) {
        let ids: Vec<i64> = self.ids_where(|i| i.status.is_active());
        for id in ids {
            self.pause(id);
        }
    }

    pub fn resume_all(&self) {
        let ids: Vec<i64> = self.ids_where(|i| i.status == DownloadStatus::Paused);
        for id in ids {
            self.resume(id);
        }
    }

    fn ids_where(&self, f: impl Fn(&DownloadItem) -> bool) -> Vec<i64> {
        self.state.lock().unwrap().items.values().filter(|i| f(i)).map(|i| i.id).collect()
    }

    fn stop(&self, id: i64, how: Stop) {
        let mut pid_to_kill = None;
        let mut changed = None;
        {
            let mut st = self.state.lock().unwrap();
            if let Some(run) = st.running.get_mut(&id) {
                run.stop = how;
                pid_to_kill = run.pid;
            } else if let Some(it) = st.items.get_mut(&id) {
                let applies = match how {
                    Stop::Cancel => it.status.is_active() || it.status == DownloadStatus::Paused,
                    _ => it.status.is_active(),
                };
                if applies {
                    it.status = if how == Stop::Pause {
                        DownloadStatus::Paused
                    } else {
                        DownloadStatus::Cancelled
                    };
                    it.stage = String::new();
                    it.speed_bps = 0.0;
                    it.eta_secs = -1;
                    changed = Some(it.clone());
                }
            }
        }
        if let Some(pid) = pid_to_kill {
            kill_tree(pid);
        }
        if let Some(it) = changed {
            let _ = self.store.lock().unwrap().save(&it);
            self.emit(it);
        }
    }

    pub fn retry(&self, id: i64) {
        let item = {
            let mut st = self.state.lock().unwrap();
            if st.running.contains_key(&id) {
                return;
            }
            let Some(it) = st.items.get_mut(&id) else { return };
            if it.status.is_active() {
                return;
            }
            it.status = DownloadStatus::Queued;
            it.error = None;
            it.finished_at = None;
            it.progress = 0.0;
            it.speed_bps = 0.0;
            it.eta_secs = -1;
            it.stage = "Waiting".into();
            it.clone()
        };
        let _ = self.store.lock().unwrap().save(&item);
        self.emit(item);
        self.wake();
    }

    pub fn remove(&self, id: i64, delete_file: bool) {
        self.cancel(id);
        let removed = self.state.lock().unwrap().items.remove(&id);
        let _ = self.store.lock().unwrap().delete(id);
        if let Some(mut it) = removed {
            if delete_file {
                if let Some(p) = &it.file_path {
                    let path = PathBuf::from(p);
                    if path.is_file() {
                        let _ = std::fs::remove_file(&path);
                    }
                }
            }
            it.removed = true;
            self.emit(it);
        }
    }

    pub fn clear_finished(&self) {
        let ids: Vec<i64> = self
            .state
            .lock()
            .unwrap()
            .items
            .values()
            .filter(|i| i.status.is_finished())
            .map(|i| i.id)
            .collect();
        for id in ids {
            self.remove(id, false);
        }
    }

    pub fn settings(&self) -> AppSettings {
        let store = self.store.lock().unwrap();
        let get = |k: &str| store.get_setting(k);
        let flag = |k: &str, default: bool| get(k).map(|v| v == "1").unwrap_or(default);
        AppSettings {
            output_dir: get("output_dir")
                .unwrap_or_else(|| default_download_dir().to_string_lossy().to_string()),
            max_concurrent: self.state.lock().unwrap().max_concurrent as u32,
            speed_limit_kbps: get("speed_limit_kbps").and_then(|v| v.parse().ok()).unwrap_or(0),
            cookies_browser: get("cookies_browser").unwrap_or_default(),
            subtitle_lang: get("subtitle_lang").unwrap_or_default(),
            remove_sponsors: flag("remove_sponsors", false),
            notify_on_finish: flag("notify_on_finish", true),
            watch_clipboard: flag("watch_clipboard", true),
            auto_update_tools: flag("auto_update_tools", true),
            last_preset_key: get("last_preset_key").unwrap_or_default(),
            podcast_check_hours: get("podcast_check_hours").and_then(|v| v.parse().ok()).unwrap_or(3),
        }
    }

    pub fn save_settings(&self, s: AppSettings) -> Result<()> {
        let n = (s.max_concurrent as usize).clamp(1, 8);
        let b = |v: bool| if v { "1" } else { "0" };
        {
            let store = self.store.lock().unwrap();
            store.set_setting("output_dir", &s.output_dir)?;
            store.set_setting("max_concurrent", &n.to_string())?;
            store.set_setting("speed_limit_kbps", &s.speed_limit_kbps.to_string())?;
            store.set_setting("cookies_browser", s.cookies_browser.trim())?;
            store.set_setting("subtitle_lang", s.subtitle_lang.trim())?;
            store.set_setting("remove_sponsors", b(s.remove_sponsors))?;
            store.set_setting("notify_on_finish", b(s.notify_on_finish))?;
            store.set_setting("watch_clipboard", b(s.watch_clipboard))?;
            store.set_setting("auto_update_tools", b(s.auto_update_tools))?;
            store.set_setting("last_preset_key", &s.last_preset_key)?;
            store.set_setting("podcast_check_hours", &s.podcast_check_hours.to_string())?;
        }
        self.state.lock().unwrap().max_concurrent = n;
        self.wake();
        Ok(())
    }

    /// Update an item in memory, optionally persist, and notify the UI.
    fn update(&self, id: i64, persist: bool, f: impl FnOnce(&mut DownloadItem)) -> Option<DownloadItem> {
        let item = {
            let mut st = self.state.lock().unwrap();
            let it = st.items.get_mut(&id)?;
            f(it);
            it.clone()
        };
        if persist {
            let _ = self.store.lock().unwrap().save(&item);
        }
        self.emit(item.clone());
        Some(item)
    }
}

enum Line {
    Out(String),
    Err(String),
}

fn spawn_reader<R: Read + Send + 'static>(r: R, tx: mpsc::Sender<Line>, is_err: bool) {
    std::thread::spawn(move || {
        let reader = BufReader::new(r);
        // yt-dlp may emit non-UTF-8 bytes on Windows code pages; read raw and decode lossily.
        for line in reader.split(b'\n').map_while(|l| l.ok()) {
            let s = String::from_utf8_lossy(&line).trim_end_matches('\r').to_string();
            let msg = if is_err { Line::Err(s) } else { Line::Out(s) };
            if tx.send(msg).is_err() {
                break;
            }
        }
    });
}

fn run_job(mgr: &'static Manager, id: i64) {
    let result = run_job_inner(mgr, id);
    let stop = mgr
        .state
        .lock()
        .unwrap()
        .running
        .remove(&id)
        .map(|r| r.stop)
        .unwrap_or(Stop::No);

    mgr.update(id, true, |it| {
        it.speed_bps = 0.0;
        it.eta_secs = -1;
        match stop {
            Stop::Cancel => {
                it.status = DownloadStatus::Cancelled;
                it.stage = String::new();
                return;
            }
            Stop::Pause => {
                it.status = DownloadStatus::Paused;
                it.stage = String::new();
                return;
            }
            Stop::No => {}
        }
        it.finished_at = Some(now_millis());
        match &result {
            Ok(path) => {
                it.status = DownloadStatus::Completed;
                it.progress = 1.0;
                // Report the real size of the finished file (not just its last part).
                if let Some(size) = path
                    .as_ref()
                    .and_then(|p| std::fs::metadata(p).ok())
                    .filter(|m| m.is_file())
                    .map(|m| m.len() as i64)
                {
                    it.total_bytes = size;
                    it.downloaded_bytes = size;
                }
                it.stage = String::new();
                it.error = None;
                it.file_path = path.clone();
                // Links added without analysis get their real title from the file name.
                if it.title == it.url && !it.is_playlist {
                    if let Some(stem) = path
                        .as_ref()
                        .and_then(|p| PathBuf::from(p).file_stem().map(|s| s.to_string_lossy().to_string()))
                    {
                        it.title = strip_id_suffix(&stem);
                    }
                }
            }
            Err(e) => {
                it.status = DownloadStatus::Failed;
                it.stage = String::new();
                it.error = Some(ytdlp::friendly_error(&format!("{e:#}")));
            }
        }
    });
    mgr.wake();
}

fn run_job_inner(mgr: &'static Manager, id: i64) -> Result<Option<String>> {
    let Some(item) = mgr.update(id, true, |it| {
        it.status = DownloadStatus::Downloading;
        it.stage = "Starting".into();
        it.error = None;
    }) else {
        bail!("download was removed");
    };

    if item.preset_key == super::podcasts::EPISODE_PRESET {
        return run_episode(mgr, &item);
    }

    let output_dir = PathBuf::from(&item.output_dir);
    std::fs::create_dir_all(&output_dir)?;
    let log_path = jobs_dir().join(format!("{id}.paths.txt"));
    let _ = std::fs::remove_file(&log_path);

    let settings = mgr.settings();
    let args = ytdlp::download_args(&item, &settings, &log_path);
    let mut child = hidden_command(exe("yt-dlp"))
        .args(&args)
        .env("PYTHONIOENCODING", "utf-8")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;

    let cancel_now = {
        let mut st = mgr.state.lock().unwrap();
        match st.running.get_mut(&id) {
            Some(run) => {
                run.pid = Some(child.id());
                run.stop != Stop::No
            }
            None => false,
        }
    };
    if cancel_now {
        kill_tree(child.id());
    }

    let (tx, rx) = mpsc::channel();
    spawn_reader(child.stdout.take().unwrap(), tx.clone(), false);
    spawn_reader(child.stderr.take().unwrap(), tx, true);

    let is_audio_preset = item.preset_key.starts_with("a:");
    let mut errors: Vec<String> = Vec::new();
    let mut last_lines: Vec<String> = Vec::new();
    let mut last_emit = Instant::now() - Duration::from_secs(1);

    for line in rx {
        let (text, is_err) = match line {
            Line::Out(s) => (s, false),
            Line::Err(s) => (s, true),
        };
        if let Some(p) = ytdlp::parse_progress(&text) {
            let finished = p.status == "finished";
            if !finished && last_emit.elapsed() < Duration::from_millis(200) {
                continue;
            }
            last_emit = Instant::now();
            mgr.update(id, false, |it| {
                it.status = DownloadStatus::Downloading;
                it.downloaded_bytes = p.downloaded;
                it.total_bytes = p.total;
                it.progress = if finished {
                    1.0
                } else if p.total > 0 {
                    (p.downloaded as f64 / p.total as f64).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                it.speed_bps = p.speed;
                it.eta_secs = p.eta;
                if !it.is_playlist && it.title == it.url && !p.title.is_empty() {
                    it.title = p.title.clone();
                }
                if !it.is_playlist && it.thumbnail.is_none() && !p.thumbnail.is_empty() {
                    it.thumbnail = Some(p.thumbnail.clone());
                }
                it.stage = match (p.playlist_index, p.n_entries) {
                    (Some(i), Some(n)) if item.is_playlist => format!("Item {i} of {n}"),
                    _ if is_audio_preset || p.is_audio_part => "Downloading audio".into(),
                    _ => "Downloading video".into(),
                };
            });
        } else if let Some(stage) = ytdlp::postprocess_stage(&text) {
            mgr.update(id, false, |it| {
                if !it.is_playlist {
                    it.status = DownloadStatus::Processing;
                }
                it.stage = stage.into();
                it.speed_bps = 0.0;
                it.eta_secs = -1;
            });
        } else if text.starts_with("ERROR:") {
            errors.push(text.trim_start_matches("ERROR:").trim().to_string());
        } else if is_err && !text.trim().is_empty() {
            last_lines.push(text);
            if last_lines.len() > 5 {
                last_lines.remove(0);
            }
        }
    }

    let status = child.wait()?;
    let paths: Vec<String> = std::fs::read_to_string(&log_path)
        .unwrap_or_default()
        .lines()
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty())
        .collect();
    let _ = std::fs::remove_file(&log_path);

    let file_path = if item.is_playlist {
        // Point at the playlist folder rather than one file.
        paths
            .last()
            .and_then(|p| PathBuf::from(p).parent().map(|d| d.to_string_lossy().to_string()))
    } else {
        paths.last().cloned()
    };

    if status.success() {
        if !item.is_playlist && !item.options.subtitle_lang.is_empty() {
            remove_sidecar_subtitles(file_path.as_deref());
        }
        return Ok(file_path);
    }
    // Playlists: some entries may fail (private/removed videos) while others succeed.
    if item.is_playlist && !paths.is_empty() {
        return Ok(file_path);
    }
    if !errors.is_empty() {
        bail!(errors.join("\n"));
    }
    if !last_lines.is_empty() {
        bail!(last_lines.join("\n"));
    }
    bail!("yt-dlp exited with {status}")
}

/// A podcast episode: a plain file download (resumable), then tags.
fn run_episode(mgr: &'static Manager, item: &DownloadItem) -> Result<Option<String>> {
    let id = item.id;
    mgr.update(id, false, |it| it.stage = "Downloading episode".into());
    let progress = |done: i64, total: i64, speed: f64, eta: i64| {
        mgr.update(id, false, |it| {
            it.status = DownloadStatus::Downloading;
            it.downloaded_bytes = done;
            it.total_bytes = total;
            it.progress = if total > 0 { (done as f64 / total as f64).clamp(0.0, 1.0) } else { 0.0 };
            it.speed_bps = speed;
            it.eta_secs = eta;
            if eta == 0 && speed == 0.0 {
                it.status = DownloadStatus::Processing;
                it.stage = "Writing tags".into();
            }
        });
    };
    let stop = || {
        mgr.state
            .lock()
            .unwrap()
            .running
            .get(&id)
            .is_some_and(|r| r.stop != Stop::No)
    };
    super::podcasts::download_job(&item.url, &item.output_dir, item.options.episode_id, &progress, &stop)
}

/// Subtitles are embedded in the video; drop the separate .srt/.vtt files yt-dlp may leave.
fn remove_sidecar_subtitles(file: Option<&str>) {
    let Some(file) = file.map(PathBuf::from) else { return };
    let (Some(dir), Some(stem)) = (file.parent(), file.file_stem().map(|s| s.to_string_lossy().to_string())) else {
        return;
    };
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        let is_sub = [".srt", ".vtt", ".ass"].iter().any(|x| name.to_lowercase().ends_with(x));
        if is_sub && name.starts_with(&format!("{stem}.")) {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

/// "Title [abc123]" -> "Title"
fn strip_id_suffix(stem: &str) -> String {
    match (stem.rfind(" ["), stem.ends_with(']')) {
        (Some(i), true) if i > 0 => stem[..i].to_string(),
        _ => stem.to_string(),
    }
}

/// The app used to be called Grabwell and saved to Downloads\Grabwell. When that is
/// still the download folder, move it to Downloads\Reelstow and update the history.
fn migrate_download_folder(store: &Store) {
    if std::env::var_os("REELSTOW_HOME").is_some() {
        return;
    }
    if store.get_setting("migrated_download_dir").is_some() {
        return;
    }
    let _ = store.set_setting("migrated_download_dir", "1");
    let old = legacy_download_dir();
    let new = default_download_dir();
    let old_s = old.to_string_lossy().to_string();
    let uses_old = store
        .get_setting("output_dir")
        .map(|d| d.trim_end_matches(['\\', '/']).eq_ignore_ascii_case(&old_s))
        .unwrap_or(true);
    if !uses_old || !old.is_dir() || new.exists() {
        return;
    }
    if std::fs::rename(&old, &new).is_ok() {
        let new_s = new.to_string_lossy().to_string();
        let _ = store.rewrite_paths(&old_s, &new_s);
        if store.get_setting("output_dir").is_some() {
            let _ = store.set_setting("output_dir", &new_s);
        }
    }
}
