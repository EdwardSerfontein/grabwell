use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Once;

pub const APP_DIR_NAME: &str = "Reelstow";
/// The app's name before it was renamed to Reelstow.
pub const LEGACY_DIR_NAME: &str = "Grabwell";

static MIGRATE: Once = Once::new();

pub fn data_dir() -> PathBuf {
    // A fixed folder (portable use, tests) instead of %LOCALAPPDATA%\Reelstow.
    if let Some(home) = std::env::var_os("REELSTOW_HOME").filter(|h| !h.is_empty()) {
        let dir = PathBuf::from(home);
        let _ = std::fs::create_dir_all(&dir);
        return dir;
    }
    let base = dirs::data_local_dir().unwrap_or_else(std::env::temp_dir);
    MIGRATE.call_once(|| migrate_legacy_data(&base));
    let dir = base.join(APP_DIR_NAME);
    let _ = std::fs::create_dir_all(&dir);
    dir
}

pub fn bin_dir() -> PathBuf {
    let dir = data_dir().join("bin");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

pub fn jobs_dir() -> PathBuf {
    let dir = data_dir().join("jobs");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

pub fn exe(name: &str) -> PathBuf {
    if cfg!(windows) && name == "yt-dlp" {
        // yt-dlp is installed as a program folder (faster start-up than the one-file build).
        bin_dir().join("yt-dlp").join("yt-dlp.exe")
    } else if cfg!(windows) {
        bin_dir().join(format!("{name}.exe"))
    } else {
        bin_dir().join(name)
    }
}

fn downloads_base() -> PathBuf {
    dirs::download_dir()
        .or_else(dirs::home_dir)
        .unwrap_or_else(std::env::temp_dir)
}

pub fn default_download_dir() -> PathBuf {
    downloads_base().join(APP_DIR_NAME)
}

pub fn legacy_download_dir() -> PathBuf {
    downloads_base().join(LEGACY_DIR_NAME)
}

/// Move data kept under the old app name (tools, history, settings) to the new folder.
fn migrate_legacy_data(base: &Path) {
    let old = base.join(LEGACY_DIR_NAME);
    let new = base.join(APP_DIR_NAME);
    if !old.is_dir() || new.exists() {
        return;
    }
    if std::fs::rename(&old, &new).is_err() {
        // The old app is still open: copy history and tools instead of moving them.
        let _ = std::fs::create_dir_all(&new);
        for ext in ["", "-wal", "-shm"] {
            let _ = std::fs::copy(old.join(format!("grabwell.db{ext}")), new.join(format!("reelstow.db{ext}")));
        }
        let _ = copy_tree(&old.join("bin"), &new.join("bin"));
        // The one-file yt-dlp of older versions is replaced by the folder build later.
        return;
    }
    for ext in ["", "-wal", "-shm"] {
        let from = new.join(format!("grabwell.db{ext}"));
        if from.exists() {
            let _ = std::fs::rename(from, new.join(format!("reelstow.db{ext}")));
        }
    }
}

fn copy_tree(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_tree(&entry.path(), &target)?;
        } else {
            std::fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

/// A Command that never flashes a console window on Windows.
pub fn hidden_command(program: impl AsRef<std::ffi::OsStr>) -> Command {
    #[allow(unused_mut)]
    let mut cmd = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// Kill a process and all its children (yt-dlp spawns ffmpeg).
pub fn kill_tree(pid: u32) {
    #[cfg(windows)]
    {
        let _ = hidden_command("taskkill")
            .args(["/PID", &pid.to_string(), "/T", "/F"])
            .output();
    }
    #[cfg(not(windows))]
    {
        let _ = Command::new("kill").args(["-9", &pid.to_string()]).output();
    }
}

pub fn now_millis() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moves_grabwell_data_to_reelstow() {
        let base = std::env::temp_dir().join(format!("reelstow-migrate-{}", now_millis()));
        let old = base.join(LEGACY_DIR_NAME);
        std::fs::create_dir_all(old.join("bin")).unwrap();
        std::fs::write(old.join("grabwell.db"), b"db").unwrap();
        std::fs::write(old.join("bin").join("ffmpeg.exe"), b"x").unwrap();

        migrate_legacy_data(&base);

        let new = base.join(APP_DIR_NAME);
        assert!(!old.exists());
        assert_eq!(std::fs::read(new.join("reelstow.db")).unwrap(), b"db");
        assert!(new.join("bin").join("ffmpeg.exe").exists());
        // Second run does nothing.
        migrate_legacy_data(&base);
        assert!(new.join("reelstow.db").exists());
        let _ = std::fs::remove_dir_all(&base);
    }
}
