//! Downloads and verifies the external tools: yt-dlp, ffmpeg/ffprobe, deno.

use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use anyhow::{anyhow, bail, Context, Result};
use sha2::{Digest, Sha256};

use super::paths::{bin_dir, exe, hidden_command};
use crate::api::types::{ToolProgress, ToolStatus};

const UA: &str = concat!("Grabwell/", env!("CARGO_PKG_VERSION"));

struct ToolSpec {
    name: &'static str,
    url: &'static str,
    checksum_url: &'static str,
    /// File name as listed in the checksum file.
    checksum_name: &'static str,
    /// For zip archives: entries (by file name) to extract into bin/.
    extract: &'static [&'static str],
}

#[cfg(windows)]
const TOOLS: &[ToolSpec] = &[
    ToolSpec {
        name: "yt-dlp",
        url: "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp.exe",
        checksum_url: "https://github.com/yt-dlp/yt-dlp/releases/latest/download/SHA2-256SUMS",
        checksum_name: "yt-dlp.exe",
        extract: &[],
    },
    ToolSpec {
        name: "ffmpeg",
        url: "https://github.com/yt-dlp/FFmpeg-Builds/releases/download/latest/ffmpeg-master-latest-win64-gpl.zip",
        checksum_url: "https://github.com/yt-dlp/FFmpeg-Builds/releases/download/latest/checksums.sha256",
        checksum_name: "ffmpeg-master-latest-win64-gpl.zip",
        extract: &["ffmpeg.exe", "ffprobe.exe"],
    },
    ToolSpec {
        name: "deno",
        url: "https://github.com/denoland/deno/releases/latest/download/deno-x86_64-pc-windows-msvc.zip",
        checksum_url: "https://github.com/denoland/deno/releases/latest/download/deno-x86_64-pc-windows-msvc.zip.sha256sum",
        checksum_name: "deno-x86_64-pc-windows-msvc.zip",
        extract: &["deno.exe"],
    },
];

#[cfg(not(windows))]
const TOOLS: &[ToolSpec] = &[];

fn client() -> Result<reqwest::blocking::Client> {
    Ok(reqwest::blocking::Client::builder()
        .user_agent(UA)
        .timeout(None)
        .connect_timeout(std::time::Duration::from_secs(20))
        .build()?)
}

pub fn status() -> Vec<ToolStatus> {
    ["yt-dlp", "ffmpeg", "deno"]
        .iter()
        .map(|name| {
            let path = exe(name);
            let installed = path.exists();
            ToolStatus {
                name: name.to_string(),
                installed,
                version: if installed { version_of(name, &path) } else { None },
                path: path.to_string_lossy().to_string(),
            }
        })
        .collect()
}

pub fn all_installed() -> bool {
    ["yt-dlp", "ffmpeg", "ffprobe", "deno"]
        .iter()
        .all(|n| exe(n).exists())
}

fn version_of(name: &str, path: &Path) -> Option<String> {
    let arg = match name {
        "ffmpeg" => "-version",
        _ => "--version",
    };
    let out = hidden_command(path).arg(arg).output().ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    let line = text.lines().next()?.trim().to_string();
    let line = match name {
        // "ffmpeg version N-12345-gabc... Copyright"
        "ffmpeg" => line
            .strip_prefix("ffmpeg version ")
            .unwrap_or(&line)
            .split_whitespace()
            .next()
            .unwrap_or("")
            .to_string(),
        // "deno 2.1.4 (stable, release, x86_64-pc-windows-msvc)"
        "deno" => line.split_whitespace().nth(1).unwrap_or(&line).to_string(),
        _ => line,
    };
    if line.is_empty() {
        None
    } else {
        Some(line)
    }
}

/// Install any missing tool (or all tools when `force` is set), reporting progress.
pub fn install(force: bool, report: &dyn Fn(ToolProgress)) -> Result<()> {
    let client = client()?;
    let mut failures = Vec::new();
    for spec in TOOLS {
        let have_all = if spec.extract.is_empty() {
            exe(spec.name).exists()
        } else {
            spec.extract.iter().all(|f| bin_dir().join(f).exists())
        };
        if have_all && !force {
            continue;
        }
        if let Err(e) = install_one(&client, spec, report) {
            report(ToolProgress {
                tool: spec.name.into(),
                stage: "error".into(),
                downloaded: 0,
                total: 0,
                message: Some(format!("{e:#}")),
            });
            failures.push(format!("{}: {e:#}", spec.name));
        } else {
            report(ToolProgress {
                tool: spec.name.into(),
                stage: "done".into(),
                downloaded: 0,
                total: 0,
                message: None,
            });
        }
    }
    report(ToolProgress {
        tool: String::new(),
        stage: "all_done".into(),
        downloaded: 0,
        total: 0,
        message: if failures.is_empty() {
            None
        } else {
            Some(failures.join("\n"))
        },
    });
    if failures.is_empty() {
        Ok(())
    } else {
        bail!(failures.join("; "))
    }
}

fn install_one(
    client: &reqwest::blocking::Client,
    spec: &ToolSpec,
    report: &dyn Fn(ToolProgress),
) -> Result<()> {
    let expected = fetch_checksum(client, spec)?;

    let tmp = bin_dir().join(format!("{}.download", spec.name));
    let actual = download_to(client, spec.url, &tmp, |done, total| {
        report(ToolProgress {
            tool: spec.name.into(),
            stage: "download".into(),
            downloaded: done,
            total,
            message: None,
        })
    })?;

    report(ToolProgress {
        tool: spec.name.into(),
        stage: "verify".into(),
        downloaded: 0,
        total: 0,
        message: None,
    });
    if !actual.eq_ignore_ascii_case(&expected) {
        let _ = std::fs::remove_file(&tmp);
        bail!("checksum mismatch (expected {expected}, got {actual})");
    }

    if spec.extract.is_empty() {
        replace_file(&tmp, &exe(spec.name))?;
    } else {
        report(ToolProgress {
            tool: spec.name.into(),
            stage: "extract".into(),
            downloaded: 0,
            total: 0,
            message: None,
        });
        extract_entries(&tmp, spec.extract)?;
        let _ = std::fs::remove_file(&tmp);
    }
    Ok(())
}

/// Download the checksum file and find the hash for this tool's file.
fn fetch_checksum(client: &reqwest::blocking::Client, spec: &ToolSpec) -> Result<String> {
    let text = client
        .get(spec.checksum_url)
        .send()
        .and_then(|r| r.error_for_status())
        .with_context(|| format!("fetching checksums for {}", spec.name))?
        .text()?;
    let is_hash = |t: &str| t.len() == 64 && t.chars().all(|c| c.is_ascii_hexdigit());
    // Standard "<hash>  <name>" lines.
    for line in text.lines() {
        let mut parts = line.split_whitespace();
        if let (Some(h), Some(n)) = (parts.next(), parts.next()) {
            if is_hash(h) && n.trim_start_matches('*') == spec.checksum_name {
                return Ok(h.to_lowercase());
            }
        }
    }
    // Single-file checksum files (any format): take the first hash-looking token.
    text.split(|c: char| !c.is_ascii_hexdigit())
        .find(|t| is_hash(t))
        .map(|h| h.to_lowercase())
        .ok_or_else(|| anyhow!("no checksum for {} found", spec.checksum_name))
}

fn download_to(
    client: &reqwest::blocking::Client,
    url: &str,
    dest: &Path,
    progress: impl Fn(i64, i64),
) -> Result<String> {
    let mut resp = client
        .get(url)
        .send()
        .and_then(|r| r.error_for_status())
        .with_context(|| format!("downloading {url}"))?;
    let total = resp.content_length().map(|v| v as i64).unwrap_or(0);
    let mut file = File::create(dest).with_context(|| format!("creating {}", dest.display()))?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 256 * 1024];
    let mut done: i64 = 0;
    let mut last_report = std::time::Instant::now();
    loop {
        let n = resp.read(&mut buf)?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n])?;
        hasher.update(&buf[..n]);
        done += n as i64;
        if last_report.elapsed().as_millis() > 150 {
            progress(done, total);
            last_report = std::time::Instant::now();
        }
    }
    file.flush()?;
    progress(done, total);
    Ok(hex::encode(hasher.finalize()))
}

fn extract_entries(zip_path: &Path, wanted: &[&str]) -> Result<()> {
    let file = File::open(zip_path)?;
    let mut archive = zip::ZipArchive::new(file).context("opening archive")?;
    let mut found = 0;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i)?;
        if entry.is_dir() {
            continue;
        }
        let file_name = entry
            .enclosed_name()
            .and_then(|p| p.file_name().map(|f| f.to_string_lossy().to_string()));
        let Some(file_name) = file_name else { continue };
        if !wanted.iter().any(|w| w.eq_ignore_ascii_case(&file_name)) {
            continue;
        }
        let tmp = bin_dir().join(format!("{file_name}.extract"));
        {
            let mut out = File::create(&tmp)?;
            std::io::copy(&mut entry, &mut out)?;
        }
        replace_file(&tmp, &bin_dir().join(&file_name))?;
        found += 1;
    }
    if found != wanted.len() {
        bail!("archive is missing expected files {wanted:?}");
    }
    Ok(())
}

fn replace_file(from: &Path, to: &PathBuf) -> Result<()> {
    if to.exists() {
        std::fs::remove_file(to)
            .with_context(|| format!("replacing {} (is it in use?)", to.display()))?;
    }
    std::fs::rename(from, to)?;
    Ok(())
}
