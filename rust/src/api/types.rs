//! Plain data types shared with Dart (generated into Dart classes by flutter_rust_bridge).

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DownloadStatus {
    Queued,
    Downloading,
    Processing,
    Paused,
    Completed,
    Failed,
    Cancelled,
}

impl DownloadStatus {
    pub(crate) fn as_str(&self) -> &'static str {
        match self {
            DownloadStatus::Queued => "queued",
            DownloadStatus::Downloading => "downloading",
            DownloadStatus::Processing => "processing",
            DownloadStatus::Paused => "paused",
            DownloadStatus::Completed => "completed",
            DownloadStatus::Failed => "failed",
            DownloadStatus::Cancelled => "cancelled",
        }
    }

    pub(crate) fn parse(s: &str) -> DownloadStatus {
        match s {
            "downloading" => DownloadStatus::Downloading,
            "processing" => DownloadStatus::Processing,
            "paused" => DownloadStatus::Paused,
            "completed" => DownloadStatus::Completed,
            "failed" => DownloadStatus::Failed,
            "cancelled" => DownloadStatus::Cancelled,
            _ => DownloadStatus::Queued,
        }
    }

    /// Waiting for or using a download slot.
    pub(crate) fn is_active(&self) -> bool {
        matches!(
            self,
            DownloadStatus::Queued | DownloadStatus::Downloading | DownloadStatus::Processing
        )
    }

    /// Done one way or another (what "Clear finished" removes).
    pub(crate) fn is_finished(&self) -> bool {
        matches!(
            self,
            DownloadStatus::Completed | DownloadStatus::Failed | DownloadStatus::Cancelled
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PresetKind {
    Video,
    Audio,
}

/// A user-facing quality choice ("1080p", "MP3 audio"...).
#[derive(Debug, Clone)]
pub struct QualityPreset {
    pub key: String,
    pub label: String,
    pub kind: PresetKind,
    pub height: Option<u32>,
    /// Rough size estimate in bytes, when the site reports sizes.
    pub approx_bytes: Option<i64>,
}

/// One video of a playlist or channel, as listed before downloading.
#[derive(Debug, Clone)]
pub struct PlaylistEntry {
    /// 1-based position in the playlist.
    pub index: u32,
    pub title: String,
    pub url: String,
    pub duration_secs: Option<f64>,
    pub uploader: Option<String>,
}

/// Result of analysing a URL with yt-dlp.
#[derive(Debug, Clone)]
pub struct MediaInfo {
    pub url: String,
    pub id: String,
    pub title: String,
    pub uploader: Option<String>,
    pub duration_secs: Option<f64>,
    pub thumbnail: Option<String>,
    pub extractor: String,
    pub is_playlist: bool,
    pub is_live: bool,
    pub entry_count: u32,
    pub entries: Vec<PlaylistEntry>,
    pub presets: Vec<QualityPreset>,
    /// Subtitle languages the video offers (language codes, own captions first).
    pub subtitle_langs: Vec<String>,
}

/// A YouTube search hit.
#[derive(Debug, Clone)]
pub struct SearchResult {
    pub url: String,
    pub title: String,
    pub uploader: Option<String>,
    pub duration_secs: Option<f64>,
    pub view_count: Option<i64>,
    pub thumbnail: Option<String>,
}

/// Extra choices for one download.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DownloadOptions {
    /// Subtitle language to embed ("" = none).
    #[serde(default)]
    pub subtitle_lang: String,
    /// Only download this part of the video, in seconds.
    #[serde(default)]
    pub section_start: Option<f64>,
    #[serde(default)]
    pub section_end: Option<f64>,
    /// Cut sponsor, self-promotion and "like and subscribe" segments (YouTube).
    #[serde(default)]
    pub remove_sponsors: bool,
    /// Playlist positions to download, e.g. "1,3,5-9" ("" = all).
    #[serde(default)]
    pub playlist_items: String,
}

#[derive(Debug, Clone)]
pub struct DownloadRequest {
    pub url: String,
    pub title: String,
    pub thumbnail: Option<String>,
    pub preset_key: String,
    pub preset_label: String,
    pub output_dir: String,
    pub is_playlist: bool,
    pub options: DownloadOptions,
}

#[derive(Debug, Clone)]
pub struct DownloadItem {
    pub id: i64,
    pub url: String,
    pub title: String,
    pub thumbnail: Option<String>,
    pub preset_key: String,
    pub preset_label: String,
    pub output_dir: String,
    pub is_playlist: bool,
    pub options: DownloadOptions,
    pub file_path: Option<String>,
    pub status: DownloadStatus,
    /// 0.0 – 1.0 for the current part.
    pub progress: f64,
    pub downloaded_bytes: i64,
    pub total_bytes: i64,
    pub speed_bps: f64,
    pub eta_secs: i64,
    /// Short human text: "Downloading video", "Merging", "Item 3 of 20"...
    pub stage: String,
    pub error: Option<String>,
    pub created_at: i64,
    pub finished_at: Option<i64>,
    /// True when the item was removed from the list (sent once so the UI can drop it).
    pub removed: bool,
}

#[derive(Debug, Clone)]
pub struct ToolStatus {
    pub name: String,
    pub installed: bool,
    pub version: Option<String>,
    pub path: String,
}

#[derive(Debug, Clone)]
pub struct ToolProgress {
    pub tool: String,
    /// "check", "download", "verify", "extract", "done", "error", "all_done"
    pub stage: String,
    pub downloaded: i64,
    pub total: i64,
    pub message: Option<String>,
}

#[derive(Debug, Clone)]
pub struct AppSettings {
    pub output_dir: String,
    pub max_concurrent: u32,
    /// Download speed cap per download in KB/s (0 = unlimited).
    pub speed_limit_kbps: u32,
    /// Browser to borrow sign-in cookies from ("" = none): firefox, chrome, edge, brave...
    pub cookies_browser: String,
    /// Default subtitle language for new downloads ("" = none).
    pub subtitle_lang: String,
    /// Default for "Skip sponsor segments".
    pub remove_sponsors: bool,
    /// Show a Windows notification when a download finishes.
    pub notify_on_finish: bool,
    /// Offer to analyze links found on the clipboard.
    pub watch_clipboard: bool,
    /// Keep yt-dlp up to date automatically.
    pub auto_update_tools: bool,
    /// Last quality the user picked, preselected next time.
    pub last_preset_key: String,
}
