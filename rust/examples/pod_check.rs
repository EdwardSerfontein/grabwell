//! Tries the podcast engine on real feeds, in a throwaway library.
//!   set REELSTOW_HOME=C:\temp\pods   (with bin\ffmpeg.exe, and bin\whisper\ to transcribe)
//!   cargo run --release --example pod_check -- [transcribe]
use std::time::{Duration, Instant};

use rust_lib_reelstow::api::types::{EpisodeView, TranscriptState};
use rust_lib_reelstow::engine::{manager, podcasts};

fn main() -> anyhow::Result<()> {
    let transcribe = std::env::args().any(|a| a == "transcribe");
    let home = std::env::var("REELSTOW_HOME").expect("set REELSTOW_HOME");
    let m = manager::get()?;
    let mut s = m.settings();
    s.output_dir = format!("{home}\\out");
    s.podcast_check_hours = 0;
    m.save_settings(s)?;
    let p = podcasts::get()?;

    for q in ["up first", "https://podcasts.apple.com/us/podcast/up-first/id1222114325", "https://changelog.com/podcast"] {
        let t = Instant::now();
        match p.find(q) {
            Ok(found) => {
                println!("find {q:?}: {} results in {:?}", found.len(), t.elapsed());
                for f in found.iter().take(3) {
                    println!("   {} | {} | {} eps | {}", f.title, f.author, f.episode_count, f.feed_url);
                }
            }
            Err(e) => println!("find {q:?}: ERROR {e:#}"),
        }
    }

    let feeds = [
        "https://feeds.npr.org/510318/podcast.xml",
        "https://feeds.99percentinvisible.org/99percentinvisible",
        "https://lexfridman.com/feed/podcast/",
        "https://feeds.twit.tv/twit.xml",
        "https://changelog.com/podcast/feed",
    ];
    for f in feeds {
        let t = Instant::now();
        match p.subscribe(f, false) {
            Ok(show) => println!(
                "subscribed {} ({} eps, art: {}, by {:?}) in {:?}",
                show.title,
                show.episode_count,
                show.image_path.is_some(),
                show.author,
                t.elapsed()
            ),
            Err(e) => println!("subscribe {f}: ERROR {e:#}"),
        }
    }
    println!("check: {} new", p.check(None)?);
    for s in p.shows()? {
        println!("  {} | checked {} | error {:?}", s.title, s.last_checked, s.last_error);
    }
    let latest = p.episodes(None, EpisodeView::Latest, 5)?;
    for e in &latest {
        println!("  latest: [{}] {} ({} s, {} bytes)", e.show_title, e.title, e.duration_secs, e.size);
    }

    let npr = p.shows()?.into_iter().find(|s| s.title.contains("Up First")).expect("npr");
    let ep = p.episodes(Some(npr.id), EpisodeView::Latest, 1)?.remove(0);
    println!("downloading {} ...", ep.title);
    let t = Instant::now();
    let path = podcasts::download_job(
        &ep.url,
        &npr.folder,
        ep.id,
        &|d, total, _, _| {
            if total > 0 && d == total {
                println!("   got {d} bytes");
            }
        },
        &|| false,
    )?;
    println!("saved {path:?} in {:?}", t.elapsed());
    let path = path.unwrap();
    let probe = std::process::Command::new(format!("{home}\\bin\\ffprobe.exe"))
        .args(["-v", "error", "-show_entries", "format_tags:stream=codec_name,codec_type:stream_disposition=attached_pic", "-of", "compact"])
        .arg(&path)
        .output()?;
    println!("{}", String::from_utf8_lossy(&probe.stdout));

    std::fs::write(format!("{home}\\subs.opml"), "")?;
    p.export_opml(std::path::Path::new(&format!("{home}\\subs.opml")))?;
    println!("opml: {} bytes", std::fs::metadata(format!("{home}\\subs.opml"))?.len());

    if transcribe {
        podcasts::start()?;
        println!("transcriber installed: {}", podcasts::transcriber_installed());
        p.transcribe(ep.id)?;
        let t = Instant::now();
        loop {
            std::thread::sleep(Duration::from_secs(5));
            let e = p.episode(ep.id)?;
            if matches!(e.transcript, TranscriptState::Done | TranscriptState::Failed) {
                println!("transcript {:?} {:?} after {:?}", e.transcript, e.transcript_error, t.elapsed());
                break;
            }
            println!("   {:?} {:.0}%", e.transcript, e.transcript_progress * 100.0);
        }
        let lines = p.transcript(ep.id)?;
        println!("{} lines; first: {:?}", lines.len(), lines.first().map(|l| &l.text));
        if let Some(word) = lines.get(5).and_then(|l| l.text.split_whitespace().max_by_key(|w| w.len())) {
            for h in p.search(word)?.iter().take(3) {
                println!("   search {word:?}: {} @ {:?}: {}", h.episode.title, h.at_ms, h.snippet);
            }
        }
    }
    for h in p.search("president")?.iter().take(3) {
        println!("   search president: {} @ {:?}: {}", h.episode.title, h.at_ms, h.snippet);
    }
    Ok(())
}
