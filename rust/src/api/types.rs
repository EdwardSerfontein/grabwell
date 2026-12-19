//! Plain data types shared with Dart (generated into Dart classes by flutter_rust_bridge).

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DownloadStatus {
    Queued,
    Downloading,
    Processing,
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
            DownloadStatus::Completed => "completed",
            DownloadStatus::Failed => "failed",
            DownloadStatus::Cancelled => "cancelled",
        }
    }

    pub(crate) fn parse(s: &str) -> DownloadStatus {
        match s {
            "downloading" => DownloadStatus::Downloading,
            "processing" => DownloadStatus::Processing,
            "completed" => DownloadStatus::Completed,
            "failed" => DownloadStatus::Failed,
            "cancelled" => DownloadStatus::Cancelled,
            _ => DownloadStatus::Queued,
        }
    }

    pub(crate) fn is_active(&self) -> bool {
        matches!(
            self,
            DownloadStatus::Queued | DownloadStatus::Downloading | DownloadStatus::Processing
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
    pub entry_count: u32,
    pub presets: Vec<QualityPreset>,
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
    /// "download", "verify", "extract", "done", "error", "all_done"
    pub stage: String,
    pub downloaded: i64,
    pub total: i64,
    pub message: Option<String>,
}

#[derive(Debug, Clone)]
pub struct AppSettings {
    pub output_dir: String,
    pub max_concurrent: u32,
}
