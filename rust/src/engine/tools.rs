//! Downloads and verifies the external tools: yt-dlp, ffmpeg/ffprobe, deno.

use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{anyhow, bail, Context, Result};
use sha2::{Digest, Sha256};

use super::paths::{bin_dir, exe, hidden_command, now_millis};
use crate::api::types::{ToolProgress, ToolStatus};

const UA: &str = concat!("Reelstow/", env!("CARGO_PKG_VERSION"));

#[allow(dead_code)]
enum Pack {
    /// A single executable, saved as bin/<name>.exe.
    Exe,
    /// A zip; these entries (by file name) are extracted into bin/.
    Entries(&'static [&'static str]),
    /// A zip holding a whole program folder, unpacked as bin/<name>/.
    Folder,
}

struct ToolSpec {
    name: &'static str,
    url: &'static str,
    checksum_url: &'static str,
    /// File name as listed in the checksum file.
    checksum_name: &'static str,
    pack: Pack,
}

/// Set while tools are being installed or updated; no download starts meanwhile.
static BUSY: AtomicBool = AtomicBool::new(false);

pub fn busy() -> bool {
    BUSY.load(Ordering::SeqCst)
}

struct BusyGuard;
impl Drop for BusyGuard {
    fn drop(&mut self) {
        BUSY.store(false, Ordering::SeqCst);
    }
}

#[cfg(windows)]
const TOOLS: &[ToolSpec] = &[
    ToolSpec {
        name: "yt-dlp",
        // The folder build starts several seconds faster than the one-file .exe,
        // which unpacks itself to a temp folder on every run.
        url: "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp_win.zip",
        checksum_url: "https://github.com/yt-dlp/yt-dlp/releases/latest/download/SHA2-256SUMS",
        checksum_name: "yt-dlp_win.zip",
        pack: Pack::Folder,
    },
    ToolSpec {
        name: "ffmpeg",
        url: "https://github.com/yt-dlp/FFmpeg-Builds/releases/download/latest/ffmpeg-master-latest-win64-gpl.zip",
        checksum_url: "https://github.com/yt-dlp/FFmpeg-Builds/releases/download/latest/checksums.sha256",
        checksum_name: "ffmpeg-master-latest-win64-gpl.zip",
        pack: Pack::Entries(&["ffmpeg.exe", "ffprobe.exe"]),
    },
    ToolSpec {
        name: "deno",
        url: "https://github.com/denoland/deno/releases/latest/download/deno-x86_64-pc-windows-msvc.zip",
        checksum_url: "https://github.com/denoland/deno/releases/latest/download/deno-x86_64-pc-windows-msvc.zip.sha256sum",
        checksum_name: "deno-x86_64-pc-windows-msvc.zip",
        pack: Pack::Entries(&["deno.exe"]),
    },
];

#[cfg(not(windows))]
const TOOLS: &[ToolSpec] = &[];

pub(crate) fn client() -> Result<reqwest::blocking::Client> {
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
    install_some(force, None, report)
}

/// Like [install], limited to one tool when `only` is set.
pub fn install_some(force: bool, only: Option<&str>, report: &dyn Fn(ToolProgress)) -> Result<()> {
    BUSY.store(true, Ordering::SeqCst);
    let _guard = BusyGuard;
    cleanup_legacy();
    let client = client()?;
    let mut failures = Vec::new();
    for spec in TOOLS {
        if only.is_some_and(|o| o != spec.name) {
            continue;
        }
        let have_all = match spec.pack {
            Pack::Exe | Pack::Folder => exe(spec.name).exists(),
            Pack::Entries(files) => files.iter().all(|f| bin_dir().join(f).exists()),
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

    if !matches!(spec.pack, Pack::Exe) {
        report(ToolProgress {
            tool: spec.name.into(),
            stage: "extract".into(),
            downloaded: 0,
            total: 0,
            message: None,
        });
    }
    let result = match spec.pack {
        Pack::Exe => replace_file(&tmp, &exe(spec.name)),
        Pack::Entries(files) => extract_entries(&tmp, files),
        Pack::Folder => extract_folder(&tmp, &bin_dir().join(spec.name)),
    };
    if !matches!(spec.pack, Pack::Exe) {
        let _ = std::fs::remove_file(&tmp);
    }
    result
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

pub(crate) fn download_to(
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

/// Unpack a whole zip into `dest`, replacing the previous folder only once all went well.
fn extract_folder(zip_path: &Path, dest: &Path) -> Result<()> {
    let staging = dest.with_extension("new");
    let _ = std::fs::remove_dir_all(&staging);
    std::fs::create_dir_all(&staging)?;
    let file = File::open(zip_path)?;
    let mut archive = zip::ZipArchive::new(file).context("opening archive")?;
    archive.extract(&staging).context("unpacking archive")?;
    let name = dest.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    if !staging.join(format!("{name}.exe")).exists() {
        bail!("archive does not contain the program");
    }
    if dest.exists() {
        let old = dest.with_extension("old");
        let _ = std::fs::remove_dir_all(&old);
        std::fs::rename(dest, &old)
            .with_context(|| format!("replacing {} (is it in use?)", dest.display()))?;
        let _ = std::fs::remove_dir_all(&old);
    }
    std::fs::rename(&staging, dest)?;
    Ok(())
}

/// Earlier versions kept yt-dlp as one file; the folder build replaces it.
/// Also removes tools set aside while they were running (see [replace_file]).
fn cleanup_legacy() {
    let old = bin_dir().join("yt-dlp.exe");
    if old.is_file() {
        let _ = std::fs::remove_file(old);
    }
    if let Ok(entries) = std::fs::read_dir(bin_dir()) {
        for e in entries.flatten() {
            if e.file_name().to_string_lossy().ends_with(".old") && e.path().is_file() {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
}

// ---------------------------------------------------------------- updates

const UPDATE_STAMP: &str = "last_update_check";

/// Latest release tag of a GitHub project, read from the "latest" redirect (no API quota).
fn latest_release(repo: &str) -> Result<String> {
    let c = reqwest::blocking::Client::builder()
        .user_agent(UA)
        .redirect(reqwest::redirect::Policy::none())
        .timeout(std::time::Duration::from_secs(20))
        .build()?;
    let resp = c
        .head(format!("https://github.com/{repo}/releases/latest"))
        .send()?;
    let loc = resp
        .headers()
        .get(reqwest::header::LOCATION)
        .and_then(|v| v.to_str().ok())
        .ok_or_else(|| anyhow!("no release redirect for {repo}"))?;
    let tag = loc.rsplit('/').next().unwrap_or("").trim().to_string();
    if tag.is_empty() || tag == "latest" {
        bail!("no release tag for {repo}");
    }
    Ok(tag)
}

/// Is version `a` newer than `b`? Compares the numbers in order (2.9.10 > 2.9.9);
/// a leading "v" is ignored.
fn is_newer(a: &str, b: &str) -> bool {
    let nums = |v: &str| -> Vec<u64> {
        v.trim()
            .trim_start_matches('v')
            .split(|c: char| !c.is_ascii_digit())
            .filter(|p| !p.is_empty())
            .map(|p| p.parse().unwrap_or(0))
            .collect()
    };
    nums(a) > nums(b)
}

/// The tools kept up to date: name, GitHub project.
const UPDATED_TOOLS: &[(&str, &str)] = &[("yt-dlp", "yt-dlp/yt-dlp"), ("deno", "denoland/deno")];

/// Update yt-dlp and Deno when newer releases exist (both are needed for YouTube,
/// and old copies break as YouTube changes). Checks at most every `min_hours`.
/// Each update is downloaded and checked against its published SHA-256 before it
/// replaces the old copy. Returns what was updated ("deno 2.9.10"), if anything.
pub fn auto_update(min_hours: u64, report: &dyn Fn(ToolProgress)) -> Result<Option<String>> {
    let stamp = bin_dir().join(UPDATE_STAMP);
    let last: i64 = std::fs::read_to_string(&stamp)
        .ok()
        .and_then(|s| s.trim().parse().ok())
        .unwrap_or(0);
    if now_millis() - last < (min_hours as i64) * 3_600_000 {
        return Ok(None);
    }
    let mut updated = Vec::new();
    let mut failures = Vec::new();
    let mut checked = 0;
    for (name, repo) in UPDATED_TOOLS {
        report(ToolProgress {
            tool: name.to_string(),
            stage: "check".into(),
            downloaded: 0,
            total: 0,
            message: None,
        });
        let latest = match latest_release(repo) {
            Ok(v) => v,
            Err(e) => {
                failures.push(format!("{name}: {e:#}"));
                continue;
            }
        };
        checked += 1;
        let installed = version_of(name, &exe(name)).unwrap_or_default();
        let wanted = match *name {
            // yt-dlp: any other release than the installed one (its tags are dates).
            "yt-dlp" => installed != latest,
            _ => installed.is_empty() || is_newer(&latest, &installed),
        };
        if !wanted {
            continue;
        }
        match install_some(true, Some(name), report) {
            Ok(()) => updated.push(format!("{name} {}", latest.trim_start_matches('v'))),
            Err(e) => failures.push(format!("{e:#}")),
        }
    }
    // Only a check that reached GitHub counts; otherwise try again next start.
    if checked > 0 {
        let _ = std::fs::write(&stamp, now_millis().to_string());
    }
    if updated.is_empty() && !failures.is_empty() {
        bail!(failures.join("; "));
    }
    Ok(if updated.is_empty() { None } else { Some(updated.join(", ")) })
}

/// Move `from` over `to`. A program that is running can't be deleted on Windows,
/// but it can be renamed: it is set aside as <name>.old and removed on a later start.
pub(crate) fn replace_file(from: &Path, to: &PathBuf) -> Result<()> {
    if to.exists() && std::fs::remove_file(to).is_err() {
        let aside = PathBuf::from(format!("{}.old", to.display()));
        let _ = std::fs::remove_file(&aside);
        std::fs::rename(to, &aside)
            .with_context(|| format!("replacing {} (is it in use?)", to.display()))?;
    }
    std::fs::rename(from, to)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_versions() {
        assert!(is_newer("v2.9.10", "2.9.9"));
        assert!(is_newer("v3.0.0", "2.10.1"));
        assert!(!is_newer("v2.9.9", "2.9.9"));
        assert!(!is_newer("v2.9.8", "2.9.9"));
        assert!(is_newer("2026.12.01", "2026.11.30"));
    }

    #[test]
    fn replaces_files() {
        let dir = std::env::temp_dir().join(format!("reelstow-replace-{}", now_millis()));
        std::fs::create_dir_all(&dir).unwrap();
        let to = dir.join("tool.exe");
        let from = dir.join("tool.new");
        std::fs::write(&to, b"old").unwrap();
        std::fs::write(&from, b"new").unwrap();
        replace_file(&from, &to).unwrap();
        assert_eq!(std::fs::read(&to).unwrap(), b"new");
        assert!(!from.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
