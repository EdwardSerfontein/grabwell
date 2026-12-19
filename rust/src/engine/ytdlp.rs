//! yt-dlp invocation: analysing URLs and building download command lines.

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::{anyhow, bail, Result};
use serde_json::Value;

use super::paths::{bin_dir, exe, hidden_command};
use crate::api::types::{MediaInfo, PresetKind, QualityPreset};

/// Prefix of our machine-readable progress lines.
pub const PROGRESS_TAG: &str = "GWP|";

/// Arguments every yt-dlp call gets.
pub fn base_args() -> Vec<String> {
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

pub fn analyze(url: &str, allow_playlist: bool) -> Result<MediaInfo> {
    let ytdlp = exe("yt-dlp");
    if !ytdlp.exists() {
        bail!("yt-dlp is not installed yet");
    }
    let mut cmd = hidden_command(&ytdlp);
    cmd.args(base_args())
        .args(["-J", "--no-warnings", "--flat-playlist", "--socket-timeout", "20"])
        .arg(if allow_playlist { "--yes-playlist" } else { "--no-playlist" })
        .arg("--")
        .arg(url);
    let out = cmd.output()?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        bail!("{}", clean_error(&err));
    }
    let json: Value = serde_json::from_slice(&out.stdout)
        .map_err(|e| anyhow!("could not read yt-dlp output: {e}"))?;
    Ok(media_info_from_json(url, &json))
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

    let thumbnail = str_of(v, "thumbnail").or_else(|| {
        // Playlists: use the last (largest) listed thumbnail, else the first entry's.
        v.get("thumbnails")
            .and_then(|t| t.as_array())
            .and_then(|a| a.last())
            .and_then(|t| str_of(t, "url"))
            .or_else(|| {
                v.get("entries")
                    .and_then(|e| e.as_array())
                    .and_then(|a| a.first())
                    .and_then(|e| e.get("thumbnails"))
                    .and_then(|t| t.as_array())
                    .and_then(|a| a.last())
                    .and_then(|t| str_of(t, "url"))
            })
    });

    let presets = if is_playlist {
        standard_presets()
    } else {
        presets_from_formats(v)
    };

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
        entry_count,
        presets,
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
    vec![
        QualityPreset {
            key: "a:mp3".into(),
            label: "MP3 audio".into(),
            kind: PresetKind::Audio,
            height: None,
            approx_bytes: audio_bytes,
        },
        QualityPreset {
            key: "a:m4a".into(),
            label: "M4A audio".into(),
            kind: PresetKind::Audio,
            height: None,
            approx_bytes: audio_bytes,
        },
    ]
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
pub fn download_args(
    url: &str,
    preset_key: &str,
    output_dir: &Path,
    is_playlist: bool,
    filepath_log: &Path,
) -> Vec<String> {
    let mut a = base_args();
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
        "download:{PROGRESS_TAG}%(progress.status)s|%(progress.downloaded_bytes)s|%(progress.total_bytes)s|%(progress.total_bytes_estimate)s|%(progress.speed)s|%(progress.eta)s|%(info.playlist_index)s|%(info.n_entries)s|%(info.vcodec)s"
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
    } else {
        a.push("%(title).150B [%(id)s].%(ext)s".into());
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
    // Cover art in every file (shown by Explorer and music players).
    a.extend(["--embed-thumbnail", "--convert-thumbnails", "jpg"].map(String::from));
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
        assert_eq!(keys, ["v:1080", "v:720", "a:mp3", "a:m4a"]);
        assert_eq!(info.presets[0].approx_bytes, Some(6000));
    }
}
