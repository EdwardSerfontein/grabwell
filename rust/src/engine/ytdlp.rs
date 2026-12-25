//! yt-dlp invocation: analysing URLs and building download command lines.

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::{anyhow, bail, Result};
use serde_json::Value;

use super::paths::{bin_dir, exe, hidden_command};
use crate::api::types::{
    AppSettings, DownloadItem, MediaInfo, PlaylistEntry, PresetKind, QualityPreset, SearchResult,
};

/// Prefix of our machine-readable progress lines.
pub const PROGRESS_TAG: &str = "GWP|";

/// Arguments every yt-dlp call gets, including the user's network settings.
pub fn base_args(settings: &AppSettings) -> Vec<String> {
    let mut args = tool_args();
    if !settings.cookies_browser.trim().is_empty() {
        args.push("--cookies-from-browser".into());
        args.push(settings.cookies_browser.trim().to_lowercase());
    }
    args
}

fn tool_args() -> Vec<String> {
    let mut args = vec![
        "--ignore-config".to_string(),
        "--no-colors".to_string(),
        "--ffmpeg-location".to_string(),
        bin_dir().to_string_lossy().to_string(),
    ];
    let deno = exe("deno");
    if deno.exists() {
        args.push("--js-runtimes".into());
        args.push(format!("deno:{}", deno.to_string_lossy()));
    }
    args
}

pub(crate) fn run_json(args: &[String]) -> Result<Value> {
    let ytdlp = exe("yt-dlp");
    if !ytdlp.exists() {
        bail!("yt-dlp is not installed yet");
    }
    let out = hidden_command(&ytdlp)
        .args(args)
        .env("PYTHONIOENCODING", "utf-8")
        .output()?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        bail!("{}", friendly_error(&clean_error(&err)));
    }
    serde_json::from_slice(&out.stdout).map_err(|e| anyhow!("could not read yt-dlp output: {e}"))
}

pub fn analyze(url: &str, allow_playlist: bool, settings: &AppSettings) -> Result<MediaInfo> {
    let mut args = base_args(settings);
    args.extend(
        [
            "-J", "--no-warnings", "--flat-playlist", "--socket-timeout", "20",
        ]
        .map(String::from),
    );
    args.push(if allow_playlist { "--yes-playlist" } else { "--no-playlist" }.into());
    args.push("--".into());
    args.push(url.to_string());
    Ok(media_info_from_json(url, &run_json(&args)?))
}

/// Search YouTube; returns up to `limit` videos.
pub fn search(query: &str, limit: u32, settings: &AppSettings) -> Result<Vec<SearchResult>> {
    let mut args = base_args(settings);
    args.extend(["-J", "--no-warnings", "--flat-playlist", "--socket-timeout", "20"].map(String::from));
    args.push("--".into());
    args.push(format!("ytsearch{}:{}", limit.clamp(1, 50), query.trim()));
    let v = run_json(&args)?;
    let entries = v.get("entries").and_then(|e| e.as_array()).cloned().unwrap_or_default();
    Ok(entries
        .iter()
        .filter_map(|e| {
            let url = str_of(e, "url").or_else(|| str_of(e, "webpage_url"))?;
            Some(SearchResult {
                url,
                title: str_of(e, "title").unwrap_or_default(),
                uploader: str_of(e, "channel").or_else(|| str_of(e, "uploader")),
                duration_secs: e.get("duration").and_then(|d| d.as_f64()),
                view_count: e.get("view_count").and_then(|d| d.as_i64()),
                thumbnail: best_thumbnail(e),
            })
        })
        .collect())
}

fn best_thumbnail(v: &Value) -> Option<String> {
    str_of(v, "thumbnail").or_else(|| {
        v.get("thumbnails")
            .and_then(|t| t.as_array())
            .and_then(|a| a.last())
            .and_then(|t| str_of(t, "url"))
    })
}

/// Turn yt-dlp's technical messages into advice a user can act on.
pub fn friendly_error(msg: &str) -> String {
    let l = msg.to_lowercase();
    let hint = if l.contains("not a bot") || l.contains("sign in to confirm") {
        "YouTube wants a signed-in browser. In Settings, choose a browser under \"Use sign-in from\" (Firefox works best), then retry."
    } else if l.contains("age") && (l.contains("restricted") || l.contains("confirm your age") || l.contains("inappropriate")) {
        "This video is age-restricted. In Settings, choose a browser you're signed in with under \"Use sign-in from\", then retry."
    } else if l.contains("private video") || l.contains("members-only") || l.contains("join this channel") {
        "This video is private or for members only. Sign in with an account that can watch it and choose that browser in Settings."
    } else if l.contains("could not copy") && l.contains("cookie") || l.contains("failed to decrypt") {
        "Couldn't read that browser's sign-in. Close the browser completely, or pick Firefox in Settings."
    } else if l.contains("unsupported url") {
        "This site or link isn't supported. Check the link is a page with a video on it."
    } else if l.contains("http error 403") || l.contains("forbidden") {
        "The site refused the download. Try again; if it keeps failing, use Settings > Update all to get the newest yt-dlp."
    } else if l.contains("video unavailable") || l.contains("is unavailable") || l.contains("has been removed") || l.contains("not available") {
        "The video is unavailable: removed, region-blocked or not public."
    } else if l.contains("getaddrinfo") || l.contains("timed out") || l.contains("connection") && l.contains("refused") || l.contains("network is unreachable") {
        "Network problem. Check your internet connection and retry."
    } else if l.contains("no space left") || l.contains("disk full") {
        "The disk is full. Free some space or choose another download folder in Settings."
    } else if l.contains("is live") && l.contains("will begin") || l.contains("premieres in") {
        "This live stream or premiere hasn't started yet."
    } else {
        return msg.to_string();
    };
    format!("{hint}\n\nDetails: {msg}")
}

/// Keep the useful "ERROR: ..." line(s) of yt-dlp's stderr.
pub fn clean_error(stderr: &str) -> String {
    let errors: Vec<&str> = stderr
        .lines()
        .filter(|l| l.starts_with("ERROR:"))
        .map(|l| l.trim_start_matches("ERROR:").trim())
        .collect();
    if errors.is_empty() {
        stderr.trim().lines().last().unwrap_or("yt-dlp failed").to_string()
    } else {
        errors.join("\n")
    }
}

fn str_of(v: &Value, key: &str) -> Option<String> {
    v.get(key).and_then(|x| x.as_str()).map(|s| s.to_string())
}

fn media_info_from_json(url: &str, v: &Value) -> MediaInfo {
    let is_playlist = v.get("_type").and_then(|t| t.as_str()) == Some("playlist");
    let entry_count = v
        .get("entries")
        .and_then(|e| e.as_array())
        .map(|a| a.len() as u32)
        .or_else(|| v.get("playlist_count").and_then(|c| c.as_u64()).map(|c| c as u32))
        .unwrap_or(if is_playlist { 0 } else { 1 });

    // Playlists without their own picture use the first entry's.
    let thumbnail = best_thumbnail(v).or_else(|| {
        v.get("entries")
            .and_then(|e| e.as_array())
            .and_then(|a| a.first())
            .and_then(best_thumbnail)
    });

    let presets = if is_playlist {
        standard_presets()
    } else {
        presets_from_formats(v)
    };

    let entries = if is_playlist {
        v.get("entries")
            .and_then(|e| e.as_array())
            .map(|a| {
                a.iter()
                    .enumerate()
                    .map(|(i, e)| PlaylistEntry {
                        index: i as u32 + 1,
                        title: str_of(e, "title").unwrap_or_else(|| format!("Item {}", i + 1)),
                        url: str_of(e, "url").or_else(|| str_of(e, "webpage_url")).unwrap_or_default(),
                        duration_secs: e.get("duration").and_then(|d| d.as_f64()),
                        uploader: str_of(e, "channel").or_else(|| str_of(e, "uploader")),
                    })
                    .collect()
            })
            .unwrap_or_default()
    } else {
        Vec::new()
    };

    // The video's own subtitles first, then its automatic captions in the spoken language
    // (listed as "<lang>-orig"; the other automatic ones are machine translations).
    let mut subtitle_langs: Vec<String> = Vec::new();
    let keys = |key: &str| -> Vec<String> {
        v.get(key)
            .and_then(|s| s.as_object())
            .map(|m| m.keys().cloned().collect())
            .unwrap_or_default()
    };
    for lang in keys("subtitles") {
        if lang != "live_chat" && !subtitle_langs.contains(&lang) {
            subtitle_langs.push(lang);
        }
    }
    for lang in keys("automatic_captions") {
        if let Some(orig) = lang.strip_suffix("-orig") {
            if !subtitle_langs.iter().any(|l| l == orig) {
                subtitle_langs.push(orig.to_string());
            }
        }
    }

    MediaInfo {
        url: url.to_string(),
        id: str_of(v, "id").unwrap_or_default(),
        title: str_of(v, "title").unwrap_or_else(|| url.to_string()),
        uploader: str_of(v, "uploader").or_else(|| str_of(v, "channel")),
        duration_secs: v.get("duration").and_then(|d| d.as_f64()),
        thumbnail,
        extractor: str_of(v, "extractor_key")
            .or_else(|| str_of(v, "extractor"))
            .unwrap_or_default(),
        is_playlist,
        is_live: v.get("is_live").and_then(|b| b.as_bool()).unwrap_or(false),
        entry_count,
        entries,
        presets,
        subtitle_langs,
    }
}

fn height_label(h: u32) -> String {
    match h {
        4320 => "4320p (8K)".into(),
        2160 => "2160p (4K)".into(),
        1440 => "1440p (2K)".into(),
        1080 => "1080p (Full HD)".into(),
        720 => "720p (HD)".into(),
        _ => format!("{h}p"),
    }
}

fn audio_presets(audio_bytes: Option<i64>) -> Vec<QualityPreset> {
    [
        ("a:mp3", "MP3 audio"),
        ("a:m4a", "M4A audio"),
        ("a:opus", "Opus audio"),
        ("a:flac", "FLAC (lossless container)"),
        ("a:wav", "WAV"),
    ]
    .into_iter()
    .map(|(key, label)| QualityPreset {
        key: key.into(),
        label: label.into(),
        kind: PresetKind::Audio,
        height: None,
        // FLAC/WAV are re-encoded uncompressed-ish: no honest estimate.
        approx_bytes: if key == "a:flac" || key == "a:wav" { None } else { audio_bytes },
    })
    .collect()
}

fn standard_presets() -> Vec<QualityPreset> {
    let mut v = vec![QualityPreset {
        key: "v:best".into(),
        label: "Best available".into(),
        kind: PresetKind::Video,
        height: None,
        approx_bytes: None,
    }];
    for h in [2160u32, 1440, 1080, 720, 480, 360] {
        v.push(QualityPreset {
            key: format!("v:{h}"),
            label: height_label(h),
            kind: PresetKind::Video,
            height: Some(h),
            approx_bytes: None,
        });
    }
    v.extend(audio_presets(None));
    v
}

fn size_of(f: &Value) -> Option<i64> {
    f.get("filesize")
        .and_then(|s| s.as_f64())
        .or_else(|| f.get("filesize_approx").and_then(|s| s.as_f64()))
        .map(|s| s as i64)
}

fn presets_from_formats(v: &Value) -> Vec<QualityPreset> {
    let Some(formats) = v.get("formats").and_then(|f| f.as_array()) else {
        // Single-format sites (direct files): one generic choice plus audio.
        let mut p = vec![QualityPreset {
            key: "v:best".into(),
            label: "Best available".into(),
            kind: PresetKind::Video,
            height: None,
            approx_bytes: size_of(v),
        }];
        p.extend(audio_presets(None));
        return p;
    };

    let has_video = |f: &Value| {
        f.get("vcodec").and_then(|c| c.as_str()).map_or(true, |c| c != "none")
            && f.get("height").and_then(|h| h.as_u64()).is_some()
    };
    let is_audio_only = |f: &Value| {
        f.get("vcodec").and_then(|c| c.as_str()) == Some("none")
            && f.get("acodec").and_then(|c| c.as_str()).map_or(false, |c| c != "none")
    };

    let best_audio = formats
        .iter()
        .filter(|f| is_audio_only(f))
        .filter_map(size_of)
        .max();

    // Largest known video size per height (video-only or muxed).
    let mut by_height: BTreeMap<u32, Option<i64>> = BTreeMap::new();
    for f in formats.iter().filter(|f| has_video(f)) {
        let h = f["height"].as_u64().unwrap_or(0) as u32;
        if h < 144 {
            continue;
        }
        let entry = by_height.entry(h).or_insert(None);
        if let Some(s) = size_of(f) {
            *entry = Some(entry.map_or(s, |e| e.max(s)));
        }
    }

    let mut presets = Vec::new();
    for (&h, &size) in by_height.iter().rev() {
        presets.push(QualityPreset {
            key: format!("v:{h}"),
            label: height_label(h),
            kind: PresetKind::Video,
            height: Some(h),
            approx_bytes: size.map(|s| s + best_audio.unwrap_or(0)),
        });
    }
    if presets.is_empty() {
        presets.push(QualityPreset {
            key: "v:best".into(),
            label: "Best available".into(),
            kind: PresetKind::Video,
            height: None,
            approx_bytes: None,
        });
    }
    if best_audio.is_some() || formats.iter().any(|f| f.get("acodec").is_some()) {
        presets.extend(audio_presets(best_audio));
    }
    presets
}

/// Full argument list for a download job.
pub fn download_args(item: &DownloadItem, settings: &AppSettings, filepath_log: &Path) -> Vec<String> {
    let url = item.url.as_str();
    let preset_key = item.preset_key.as_str();
    let output_dir = Path::new(&item.output_dir);
    let is_playlist = item.is_playlist;
    let opts = &item.options;
    let mut a = base_args(settings);
    if settings.speed_limit_kbps > 0 {
        a.push("--limit-rate".into());
        a.push(format!("{}K", settings.speed_limit_kbps));
    }
    a.extend(
        [
            "--newline",
            "--no-warnings",
            "--progress",
            "--no-mtime",
            "--socket-timeout",
            "30",
            "--retries",
            "10",
            "--fragment-retries",
            "10",
            "--concurrent-fragments",
            "4",
        ]
        .map(String::from),
    );
    a.push("--progress-template".into());
    a.push(format!(
        "download:{PROGRESS_TAG}%(progress.status)s|%(progress.downloaded_bytes)s|%(progress.total_bytes)s|%(progress.total_bytes_estimate)s|%(progress.speed)s|%(progress.eta)s|%(info.playlist_index)s|%(info.n_entries)s|%(info.vcodec)s|%(info.thumbnail)s|%(info.title)s"
    ));
    a.push("--print-to-file".into());
    a.push("after_move:%(filepath)s".into());
    a.push(filepath_log.to_string_lossy().to_string());

    a.push("-P".into());
    a.push(output_dir.to_string_lossy().to_string());
    a.push("-o".into());
    if is_playlist {
        a.push("%(playlist_title|Playlist).100B/%(playlist_index)03d - %(title).150B.%(ext)s".into());
        a.push("--yes-playlist".into());
        if !opts.playlist_items.trim().is_empty() {
            a.push("--playlist-items".into());
            a.push(opts.playlist_items.trim().replace(' ', ""));
        }
        // A video that fails (private, removed) shouldn't stop the rest.
        a.push("--ignore-errors".into());
    } else {
        // A clip gets its own name so it never replaces the full video.
        let clip = match (opts.section_start, opts.section_end) {
            (None, None) => String::new(),
            (start, end) => format!(
                " (clip {}-{})",
                clock_for_name(start.unwrap_or(0.0)),
                end.map(clock_for_name).unwrap_or_else(|| "end".into())
            ),
        };
        a.push(format!("%(title).150B [%(id)s]{clip}.%(ext)s"));
        a.push("--no-playlist".into());
    }

    match preset_key {
        "a:mp3" => a.extend(
            [
                "-f", "ba/b", "-x", "--audio-format", "mp3", "--audio-quality", "0",
                // ID3v2.3 is the tag version Windows Explorer reads most reliably.
                "--ppa", "Metadata+ffmpeg_o:-id3v2_version 3",
            ]
            .map(String::from),
        ),
        "a:m4a" => a.extend(
            ["-f", "ba[ext=m4a]/ba/b", "-x", "--audio-format", "m4a"].map(String::from),
        ),
        "a:opus" => a.extend(
            ["-f", "ba[acodec=opus]/ba/b", "-x", "--audio-format", "opus"].map(String::from),
        ),
        "a:flac" => a.extend(["-f", "ba/b", "-x", "--audio-format", "flac"].map(String::from)),
        "a:wav" => a.extend(["-f", "ba/b", "-x", "--audio-format", "wav"].map(String::from)),
        key => {
            let sort = match key.strip_prefix("v:").and_then(|h| h.parse::<u32>().ok()) {
                Some(h) => format!("res:{h},ext:mp4:m4a"),
                None => "ext:mp4:m4a".to_string(),
            };
            a.extend(
                ["-f", "bv*+ba/b", "-S", &sort, "--merge-output-format", "mp4"].map(String::from),
            );
        }
    }
    let is_audio = preset_key.starts_with("a:");
    // Cover art in every file (shown by Explorer and music players). WAV can't hold it.
    if preset_key != "a:wav" {
        a.extend(["--embed-thumbnail", "--convert-thumbnails", "jpg"].map(String::from));
    }
    if !is_audio && !opts.subtitle_lang.trim().is_empty() {
        let lang = opts.subtitle_lang.trim();
        a.extend(
            [
                "--write-subs", "--write-auto-subs", "--sub-langs", lang,
                "--embed-subs", "--convert-subs", "srt",
            ]
            .map(String::from),
        );
    }
    if let (Some(_), _) | (_, Some(_)) = (opts.section_start, opts.section_end) {
        let start = opts.section_start.unwrap_or(0.0).max(0.0);
        let end = opts.section_end.map(|e| format!("{e:.2}")).unwrap_or_else(|| "inf".into());
        a.push("--download-sections".into());
        a.push(format!("*{start:.2}-{end}"));
        a.push("--force-keyframes-at-cuts".into());
    }
    if opts.remove_sponsors {
        a.push("--sponsorblock-remove".into());
        a.push("sponsor,selfpromo,interaction".into());
    }
    a.extend(metadata_args());
    a.push("--".into());
    a.push(url.to_string());
    a
}

/// `--parse-metadata` rules that fill the tags Windows shows (Title, Contributing artists,
/// Album, #, Year) when the site doesn't supply them. They run in order; a rule whose
/// pattern doesn't match is skipped. `meta_*` fields only change the embedded tags.
pub const METADATA_RULES: &[&str] = &[
    // "Artist - Song (Official Video)" titles: remember both halves as guesses.
    r"title:^(?P<title_artist_guess>.+?)\s+[-–—]\s+(?P<title_track_guess>.+)$",
    // Artist: the site's own artist field first, then the title guess, then the channel
    // (without YouTube's " - Topic" / "VEVO" suffixes).
    r"%(artist,creator,title_artist_guess,uploader|)s:^(?P<meta_artist>.+?)(?:VEVO|\s+-\s+Topic)?$",
    // Title: the track name, cleaned of "(Official Video)", "[Lyrics]", "(HD)" and similar.
    r"%(track,title_track_guess,title|)s:(?i)^(?P<meta_title>.+?)(?:\s*[(\[][^)\]]*\b(?:official|video|audio|lyrics?|visuali[sz]er|hd|hq|4k|mv|clip)\b[^)\]]*[)\]])*\s*$",
    // Album: the site's album, else the playlist the file came from.
    r"%(album,playlist_title|)s:^(?P<meta_album>.+)$",
    r"%(album_artist|)s:^(?P<meta_album_artist>.+)$",
    // Track number: the site's, else the position in the playlist.
    r"%(track_number,playlist_index|)s:^(?P<meta_track>\d+)$",
    // Year: release year, else the upload year.
    r"%(release_year,release_date>%Y,upload_date>%Y|)s:^(?P<meta_date>\d{4})$",
    r"%(genre,genres|)s:^(?P<meta_genre>.+)$",
];

/// 75.0 -> "1m15s", 3725.0 -> "1h02m05s" (no ':' — not allowed in Windows file names).
fn clock_for_name(secs: f64) -> String {
    let t = secs.max(0.0).round() as u64;
    let (h, m, s) = (t / 3600, (t % 3600) / 60, t % 60);
    if h > 0 {
        format!("{h}h{m:02}m{s:02}s")
    } else {
        format!("{m}m{s:02}s")
    }
}

pub fn metadata_args() -> Vec<String> {
    let mut a = vec!["--embed-metadata".to_string()];
    for rule in METADATA_RULES {
        a.push("--parse-metadata".into());
        a.push((*rule).to_string());
    }
    a
}

#[derive(Debug, Default, Clone)]
pub struct ProgressLine {
    pub status: String,
    pub downloaded: i64,
    pub total: i64,
    pub speed: f64,
    pub eta: i64,
    pub playlist_index: Option<u32>,
    pub n_entries: Option<u32>,
    pub is_audio_part: bool,
    /// Empty when yt-dlp reports none ("NA").
    pub thumbnail: String,
    pub title: String,
}

fn num(s: &str) -> Option<f64> {
    s.trim().parse::<f64>().ok().filter(|v| v.is_finite())
}

pub fn parse_progress(line: &str) -> Option<ProgressLine> {
    let rest = line.trim().strip_prefix(PROGRESS_TAG)?;
    let p: Vec<&str> = rest.split('|').collect();
    if p.len() < 9 {
        return None;
    }
    let total = num(p[2]).or_else(|| num(p[3])).unwrap_or(0.0);
    Some(ProgressLine {
        status: p[0].to_string(),
        downloaded: num(p[1]).unwrap_or(0.0) as i64,
        total: total as i64,
        speed: num(p[4]).unwrap_or(0.0),
        eta: num(p[5]).unwrap_or(-1.0) as i64,
        playlist_index: num(p[6]).map(|v| v as u32),
        n_entries: num(p[7]).map(|v| v as u32),
        is_audio_part: p[8].trim() == "none",
        thumbnail: p.get(9).map(|t| t.trim()).filter(|t| *t != "NA").unwrap_or("").to_string(),
        // The title is last and may itself contain '|'.
        title: match p.get(10..).map(|t| t.join("|").trim().to_string()) {
            Some(t) if t != "NA" => t,
            _ => String::new(),
        },
    })
}

/// Post-processing steps announce themselves as "[Merger] ...", "[ExtractAudio] ..." etc.
pub fn postprocess_stage(line: &str) -> Option<&'static str> {
    let l = line.trim_start();
    if l.starts_with("[Merger]") {
        Some("Merging video and audio")
    } else if l.starts_with("[ExtractAudio]") {
        Some("Converting audio")
    } else if l.starts_with("[EmbedThumbnail]") || l.starts_with("[ThumbnailsConvertor]") {
        Some("Adding cover art")
    } else if l.starts_with("[Metadata]") {
        Some("Writing metadata")
    } else if l.starts_with("[Fixup") || l.starts_with("[VideoRemuxer]") || l.starts_with("[VideoConvertor]") {
        Some("Finishing file")
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::types::DownloadOptions;

    #[test]
    fn parses_progress_line() {
        let p = parse_progress("GWP|downloading|1048576|10485760|NA|524288.5|17|NA|NA|avc1.640028").unwrap();
        assert_eq!(p.downloaded, 1_048_576);
        assert_eq!(p.total, 10_485_760);
        assert_eq!(p.eta, 17);
        assert!(p.playlist_index.is_none());
        assert!(!p.is_audio_part);
    }

    #[test]
    fn progress_carries_title_with_pipes() {
        let p = parse_progress("GWP|downloading|1|2|NA|1|1|NA|NA|avc1|https://i/x.jpg|A | B").unwrap();
        assert_eq!(p.thumbnail, "https://i/x.jpg");
        assert_eq!(p.title, "A | B");
    }

    #[test]
    fn uses_estimate_when_total_missing() {
        let p = parse_progress("GWP|downloading|10|NA|200.0|NA|NA|2|5|none").unwrap();
        assert_eq!(p.total, 200);
        assert_eq!(p.playlist_index, Some(2));
        assert_eq!(p.n_entries, Some(5));
        assert!(p.is_audio_part);
    }

    #[test]
    fn presets_from_youtube_like_json() {
        let v: Value = serde_json::json!({
            "id": "x", "title": "T",
            "formats": [
                {"format_id":"140","vcodec":"none","acodec":"mp4a","filesize":1000},
                {"format_id":"137","vcodec":"avc1","acodec":"none","height":1080,"filesize":5000},
                {"format_id":"136","vcodec":"avc1","acodec":"none","height":720,"filesize":3000},
            ]
        });
        let info = media_info_from_json("u", &v);
        let keys: Vec<_> = info.presets.iter().map(|p| p.key.as_str()).collect();
        assert_eq!(keys, ["v:1080", "v:720", "a:mp3", "a:m4a", "a:opus", "a:flac", "a:wav"]);
        assert_eq!(info.presets[0].approx_bytes, Some(6000));
    }

    fn settings() -> AppSettings {
        AppSettings {
            output_dir: "C:/out".into(),
            max_concurrent: 3,
            speed_limit_kbps: 0,
            cookies_browser: String::new(),
            subtitle_lang: String::new(),
            remove_sponsors: false,
            notify_on_finish: true,
            watch_clipboard: true,
            auto_update_tools: true,
            last_preset_key: String::new(),
            podcast_check_hours: 3,
        }
    }

    fn item(preset: &str, options: DownloadOptions, playlist: bool) -> DownloadItem {
        DownloadItem {
            id: 1,
            url: "https://example.com/v".into(),
            title: "T".into(),
            thumbnail: None,
            preset_key: preset.into(),
            preset_label: String::new(),
            output_dir: "C:/out".into(),
            is_playlist: playlist,
            options,
            file_path: None,
            status: crate::api::types::DownloadStatus::Queued,
            progress: 0.0,
            downloaded_bytes: 0,
            total_bytes: 0,
            speed_bps: 0.0,
            eta_secs: -1,
            stage: String::new(),
            error: None,
            created_at: 0,
            finished_at: None,
            removed: false,
        }
    }

    fn has_pair(a: &[String], k: &str, v: &str) -> bool {
        a.windows(2).any(|w| w[0] == k && w[1] == v)
    }

    #[test]
    fn download_args_apply_options() {
        let opts = DownloadOptions {
            subtitle_lang: "en".into(),
            section_start: Some(30.0),
            section_end: Some(90.5),
            remove_sponsors: true,
            ..Default::default()
        };
        let mut st = settings();
        st.speed_limit_kbps = 500;
        st.cookies_browser = "Firefox".into();
        let a = download_args(&item("v:720", opts, false), &st, Path::new("C:/log"));
        assert!(has_pair(&a, "--limit-rate", "500K"));
        assert!(has_pair(&a, "--cookies-from-browser", "firefox"));
        assert!(has_pair(&a, "--sub-langs", "en"));
        assert!(has_pair(&a, "--download-sections", "*30.00-90.50"));
        assert!(a.iter().any(|x| x.ends_with("(clip 0m30s-1m31s).%(ext)s")));
        assert!(has_pair(&a, "--sponsorblock-remove", "sponsor,selfpromo,interaction"));
        assert!(has_pair(&a, "-S", "res:720,ext:mp4:m4a"));
        assert_eq!(a.last().unwrap(), "https://example.com/v");
    }

    #[test]
    fn audio_ignores_subtitles_and_playlist_selection_applies() {
        let opts = DownloadOptions {
            subtitle_lang: "en".into(),
            playlist_items: "1, 3-5".into(),
            ..Default::default()
        };
        let a = download_args(&item("a:mp3", opts, true), &settings(), Path::new("C:/log"));
        assert!(!a.iter().any(|x| x == "--write-subs"));
        assert!(has_pair(&a, "--playlist-items", "1,3-5"));
        assert!(has_pair(&a, "--audio-format", "mp3"));
        assert!(!a.iter().any(|x| x == "--download-sections"));
    }

    #[test]
    fn friendly_errors_explain_bot_check() {
        let m = friendly_error("[youtube] abc: Sign in to confirm you're not a bot.");
        assert!(m.starts_with("YouTube wants a signed-in browser"));
        assert_eq!(friendly_error("weird"), "weird");
    }
}
