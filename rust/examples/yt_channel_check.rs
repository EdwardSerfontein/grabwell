//! Follows a YouTube channel like a podcast in a throwaway library, downloads one video's
//! sound, then checks "keep only the latest".
//!   $env:REELSTOW_HOME = "C:\temp\yt"   (with the tools copied into its bin\ folder)
//!   cargo run --release --example yt_channel_check -- [channel address]
use std::time::Instant;

use rust_lib_reelstow::api::types::EpisodeView;
use rust_lib_reelstow::engine::{manager, podcasts};

fn main() -> anyhow::Result<()> {
    let home = std::env::var("REELSTOW_HOME").expect("set REELSTOW_HOME");
    let channel = std::env::args().nth(1).unwrap_or_else(|| "https://www.youtube.com/@3blue1brown".into());
    let m = manager::get()?;
    let mut s = m.settings();
    s.output_dir = format!("{home}\\out");
    m.save_settings(s)?;
    let p = podcasts::get()?;

    let t = Instant::now();
    let found = p.find(&channel)?;
    let f = found.first().expect("a result");
    println!("found {} | by {} | {} videos | art {} | {} in {:?}", f.title, f.author, f.episode_count, f.image_url, f.feed_url, t.elapsed());
    let show = p.subscribe(&f.feed_url, false)?;
    println!("subscribed {} (video channel: {}, art saved: {})", show.title, show.is_video_channel, show.image_path.is_some());
    let eps = p.episodes(Some(show.id), EpisodeView::Latest, 50)?;
    for e in eps.iter().take(5) {
        println!("  {} | {} | {}", e.title, e.url, e.image_url);
    }
    // The shortest-looking one: the last in the feed.
    let mut done = Vec::new();
    for ep in eps.iter().take(2) {
        let t = Instant::now();
        match podcasts::download_job(&ep.url, &show.folder, ep.id, &|d, total, _, _| {
            if total > 0 && d == total { println!("   got {d} bytes"); }
        }, &|| false) {
            Ok(path) => {
                println!("saved {path:?} in {:?}", t.elapsed());
                done.push(path.unwrap());
            }
            Err(e) => println!("download {}: ERROR {e:#}", ep.url),
        }
    }
    let probe = std::process::Command::new(format!("{home}\\bin\\ffprobe.exe"))
        .args(["-v", "error", "-show_entries", "format_tags:stream=codec_name,codec_type:stream_disposition=attached_pic", "-of", "compact"])
        .arg(done.first().expect("one download worked"))
        .output()?;
    println!("{}", String::from_utf8_lossy(&probe.stdout));

    p.set_options(show.id, false, false, 1)?;
    for d in &done {
        println!("after keep 1: {} exists {}", d, std::path::Path::new(d).exists());
    }
    println!("show now has {} downloaded", p.show(show.id)?.downloaded);
    Ok(())
}
