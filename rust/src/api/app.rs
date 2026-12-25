//! Functions callable from Dart. Each one is exposed by flutter_rust_bridge.

use anyhow::Result;

use crate::api::types::*;
use crate::engine::{manager, paths, podcasts, tools, ytdlp};
use crate::frb_generated::StreamSink;

#[flutter_rust_bridge::frb(init)]
pub fn init_app() {
    flutter_rust_bridge::setup_default_user_utils();
}

/// Open the database and start the queue. Call once at startup.
pub fn init_core() -> Result<AppSettings> {
    Ok(manager::get()?.settings())
}

pub fn data_dir() -> String {
    paths::data_dir().to_string_lossy().to_string()
}

// ---------------------------------------------------------------- tools

pub fn tools_status() -> Vec<ToolStatus> {
    tools::status()
}

pub fn tools_ready() -> bool {
    tools::all_installed()
}

/// Download missing tools (or all, with `force`), streaming progress.
pub fn install_tools(force: bool, sink: StreamSink<ToolProgress>) {
    std::thread::spawn(move || {
        let _ = tools::install(force, &|p| {
            let _ = sink.add(p);
        });
        if let Ok(m) = manager::get() {
            m.wake();
        }
    });
}

// ---------------------------------------------------------------- analysis

pub fn analyze_url(url: String, allow_playlist: bool) -> Result<MediaInfo> {
    let settings = manager::get()?.settings();
    ytdlp::analyze(url.trim(), allow_playlist, &settings)
}

/// Search YouTube for videos.
pub fn search_videos(query: String, limit: u32) -> Result<Vec<SearchResult>> {
    let settings = manager::get()?.settings();
    ytdlp::search(&query, limit, &settings)
}

/// Update yt-dlp in the background if a newer release is out (checked at most twice a day).
/// Sites change often; an old yt-dlp is the most common reason downloads break.
pub fn auto_update_tools(sink: StreamSink<ToolProgress>) {
    std::thread::spawn(move || {
        if !tools::all_installed() {
            return;
        }
        let result = tools::auto_update(12, &|p| {
            let _ = sink.add(p);
        });
        if let Err(e) = result {
            let _ = sink.add(ToolProgress {
                tool: "yt-dlp".into(),
                stage: "error".into(),
                downloaded: 0,
                total: 0,
                message: Some(format!("{e:#}")),
            });
        }
        if let Ok(m) = manager::get() {
            m.wake();
        }
    });
}

// ---------------------------------------------------------------- downloads

/// Stream of item updates (whole item each time). Subscribe once.
pub fn watch_downloads(sink: StreamSink<DownloadItem>) -> Result<()> {
    manager::get()?.set_emitter(Box::new(move |item| {
        let _ = sink.add(item);
    }));
    Ok(())
}

pub fn list_downloads() -> Result<Vec<DownloadItem>> {
    Ok(manager::get()?.list())
}

pub fn enqueue_download(req: DownloadRequest) -> Result<i64> {
    manager::get()?.enqueue(req)
}

pub fn cancel_download(id: i64) -> Result<()> {
    manager::get()?.cancel(id);
    Ok(())
}

pub fn pause_download(id: i64) -> Result<()> {
    manager::get()?.pause(id);
    Ok(())
}

pub fn resume_download(id: i64) -> Result<()> {
    manager::get()?.resume(id);
    Ok(())
}

pub fn pause_all() -> Result<()> {
    manager::get()?.pause_all();
    Ok(())
}

pub fn resume_all() -> Result<()> {
    manager::get()?.resume_all();
    Ok(())
}

pub fn retry_download(id: i64) -> Result<()> {
    manager::get()?.retry(id);
    Ok(())
}

pub fn remove_download(id: i64, delete_file: bool) -> Result<()> {
    manager::get()?.remove(id, delete_file);
    Ok(())
}

pub fn clear_finished() -> Result<()> {
    manager::get()?.clear_finished();
    Ok(())
}

// ---------------------------------------------------------------- settings

pub fn get_settings() -> Result<AppSettings> {
    Ok(manager::get()?.settings())
}

pub fn save_settings(settings: AppSettings) -> Result<()> {
    manager::get()?.save_settings(settings)
}

// ---------------------------------------------------------------- desktop helpers

pub fn pick_folder(initial: Option<String>) -> Option<String> {
    let mut dialog = rfd::FileDialog::new().set_title("Choose download folder");
    if let Some(dir) = initial.filter(|d| std::path::Path::new(d).is_dir()) {
        dialog = dialog.set_directory(dir);
    }
    dialog.pick_folder().map(|p| p.to_string_lossy().to_string())
}

/// Whether a downloaded file or folder is still on disk.
pub fn path_exists(path: String) -> bool {
    std::path::Path::new(&path).exists()
}

/// Open a file with its default app, or a folder in the file manager.
pub fn open_path(path: String) -> Result<()> {
    #[cfg(windows)]
    {
        paths::hidden_command("explorer").arg(&path).spawn()?;
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open").arg(&path).spawn()?;
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        std::process::Command::new("xdg-open").arg(&path).spawn()?;
    }
    Ok(())
}

/// Show a file selected in its folder.
pub fn reveal_path(path: String) -> Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // explorer needs the raw `/select,"path"` argument, unquoted by Rust.
        std::process::Command::new("explorer")
            .raw_arg(format!("/select,\"{}\"", path))
            .spawn()?;
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let parent = std::path::Path::new(&path)
            .parent()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or(path);
        open_path(parent)
    }
}

// ---------------------------------------------------------------- podcasts

/// Open the podcast library and start checking for new episodes. Call once at startup.
pub fn podcasts_start() -> Result<()> {
    podcasts::start()
}

/// Stream of podcast changes (subscribe once).
pub fn watch_podcasts(sink: StreamSink<PodcastEvent>) -> Result<()> {
    podcasts::get()?.set_emitter(Box::new(move |e| {
        let _ = sink.add(e);
    }));
    Ok(())
}

/// Search the podcast directory by name, or read the podcast at an address.
pub fn find_podcasts(query: String) -> Result<Vec<PodcastFound>> {
    podcasts::get()?.find(&query)
}

pub fn subscribe_podcast(feed_url: String) -> Result<PodcastShow> {
    podcasts::get()?.subscribe(&feed_url, true)
}

pub fn unsubscribe_podcast(show_id: i64, delete_files: bool) -> Result<()> {
    podcasts::get()?.unsubscribe(show_id, delete_files)
}

pub fn podcast_shows() -> Result<Vec<PodcastShow>> {
    podcasts::get()?.shows()
}

/// Episodes of one show (or of all shows), newest first. `limit` 0 = all.
pub fn podcast_episodes(show_id: Option<i64>, view: EpisodeView, limit: u32) -> Result<Vec<PodcastEpisode>> {
    podcasts::get()?.episodes(show_id, view, limit)
}

pub fn podcast_episode(id: i64) -> Result<PodcastEpisode> {
    podcasts::get()?.episode(id)
}

pub fn set_podcast_options(show_id: i64, auto_download: bool, transcribe: bool, keep_latest: i64) -> Result<()> {
    podcasts::get()?.set_options(show_id, auto_download, transcribe, keep_latest)
}

/// Free space, in bytes, on the drive holding `path` (or its nearest existing parent).
#[flutter_rust_bridge::frb(sync)]
pub fn free_space(path: String) -> Option<u64> {
    let mut p = std::path::PathBuf::from(path);
    loop {
        if p.exists() {
            return fs2::available_space(&p).ok();
        }
        if !p.pop() {
            return None;
        }
    }
}

/// Look for new episodes now (one show, or all). Returns how many were found.
pub fn check_podcasts(show_id: Option<i64>) -> Result<u32> {
    Ok(podcasts::get()?.check(show_id)? as u32)
}

/// Queue an episode download; returns its id in the Downloads list.
pub fn download_episode(id: i64) -> Result<i64> {
    podcasts::get()?.download(id)
}

pub fn set_episodes_played(ids: Vec<i64>, played: bool) -> Result<()> {
    podcasts::get()?.set_played(&ids, played)
}

pub fn set_show_played(show_id: i64) -> Result<()> {
    podcasts::get()?.set_show_played(show_id)
}

pub fn delete_episode_file(id: i64) -> Result<()> {
    podcasts::get()?.delete_file(id)
}

pub fn search_episodes(query: String) -> Result<Vec<EpisodeHit>> {
    podcasts::get()?.search(&query)
}

pub fn episode_transcript(id: i64) -> Result<Vec<TranscriptLine>> {
    podcasts::get()?.transcript(id)
}

pub fn transcribe_episode(id: i64) -> Result<()> {
    podcasts::get()?.transcribe(id)
}

pub fn cancel_transcription(id: i64) -> Result<()> {
    podcasts::get()?.cancel_transcription(id)
}

pub fn transcriber_status() -> Result<TranscriberStatus> {
    Ok(podcasts::get()?.transcriber_status())
}

/// Download the transcriber (once), streaming progress.
pub fn install_transcriber(sink: StreamSink<ToolProgress>) {
    std::thread::spawn(move || {
        let _ = podcasts::install_transcriber(&|p| {
            let _ = sink.add(p);
        });
    });
}

/// Ask for an OPML file and subscribe to its podcasts. None when no file was chosen.
pub fn import_podcasts() -> Result<Option<OpmlImport>> {
    let Some(path) = rfd::FileDialog::new()
        .set_title("Import podcasts (OPML)")
        .add_filter("Podcast lists", &["opml", "xml", "txt"])
        .pick_file()
    else {
        return Ok(None);
    };
    Ok(Some(podcasts::get()?.import_opml(&path)?))
}

/// Ask where to save the subscription list (OPML). Returns the file, None when cancelled.
pub fn export_podcasts() -> Result<Option<String>> {
    let Some(path) = rfd::FileDialog::new()
        .set_title("Export podcasts (OPML)")
        .set_file_name("Reelstow podcasts.opml")
        .add_filter("OPML", &["opml"])
        .save_file()
    else {
        return Ok(None);
    };
    podcasts::get()?.export_opml(&path)?;
    Ok(Some(path.to_string_lossy().to_string()))
}

/// Open a web address in the default browser.
pub fn open_url(url: String) -> Result<()> {
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        anyhow::bail!("not a web address");
    }
    open_path(url)
}
