//! Functions callable from Dart. Each one is exposed by flutter_rust_bridge.

use anyhow::Result;

use crate::api::types::*;
use crate::engine::{manager, paths, tools, ytdlp};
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
    ytdlp::analyze(url.trim(), allow_playlist)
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
