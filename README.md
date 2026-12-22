# Reelstow

A desktop video/audio downloader: Flutter UI + Rust core, driving yt-dlp, ffmpeg and Deno.

## Features

**Find and grab**
- Paste a link from YouTube or [any site yt-dlp supports](https://github.com/yt-dlp/yt-dlp/blob/master/supportedsites.md) and see the title, thumbnail and size of every quality.
- Or type a few words to **search YouTube** inside the app, with one-click MP3 or video downloads.
- Paste **several links at once** and queue them all with one quality.
- Copy a link anywhere: Reelstow offers to analyze it.

**Choose exactly what you get**
- Video from 8K down to 144p (MP4); audio as MP3, M4A, Opus, FLAC or WAV.
- **Clips**: download just a part of a video (from 1:30 to 2:45).
- **Subtitles** embedded in the video, in any language the video offers.
- **Skip sponsor segments** on YouTube (SponsorBlock).
- **Playlists**: tick which videos you want; saved in a folder per playlist with numbered files.

**A queue that behaves**
- Parallel downloads with progress, speed and time left, plus taskbar progress.
- **Pause and resume** any download or all of them; downloads continue after a restart.
- Speed limit, so downloads leave room for browsing and calls.
- A Windows notification when a download finishes.
- History with filters (in progress, done, failed) and search; open, show in folder, download again.

**Good files, fewer failures**
- Files are tagged for Windows Explorer and music players: title, artist, album, track number, year, genre, cover art.
- Clear advice when something goes wrong (sign-in needed, age limit, network, disk full).
- Sign-in from your browser for age-restricted or members-only videos.
- Downloads and verifies its own tools on first run and keeps yt-dlp up to date automatically.

## Download

Windows 10/11 (x64): get `Reelstow-windows-x64.zip` from the
[latest release](../../releases/latest), unzip it anywhere and run `reelstow.exe`.

## Architecture

```
Flutter (lib/)                         Rust (rust/src/)
  main.dart                              api/app.rs     ← functions exposed to Dart
  src/app_state.dart  ── FRB bridge ──►  api/types.rs   ← shared data types
  src/ui/*                               engine/
                                           tools.rs     download + SHA-256 verify yt-dlp, ffmpeg, deno
                                           ytdlp.rs     analyse URLs (-J), build download args, parse progress
                                           manager.rs   queue: N parallel jobs, pause/resume/cancel/retry, events
                                           store.rs     SQLite history + settings
                                           paths.rs     data dirs, hidden child processes, kill tree
```

- Data and tools live in `%LOCALAPPDATA%\Reelstow\` (`bin\`, `reelstow.db`). Set `REELSTOW_HOME`
  to keep them in another folder (portable use, tests).
- Earlier versions were called Grabwell; their data, history and `Downloads\Grabwell` folder
  move over on first start.
- Downloads go to `Downloads\Reelstow` by default (changeable in Settings).
- On first launch the app fetches the latest yt-dlp, ffmpeg (yt-dlp's FFmpeg build) and
  Deno from their GitHub releases and checks each against the published SHA-256.

## File tags

Every download gets tags Windows Explorer and music players read (`METADATA_RULES` in
`rust/src/engine/ytdlp.rs`), plus embedded cover art:

| Tag | Source, in order of preference |
|---|---|
| Title | site's track name → song part of "Artist - Song" titles → video title; "(Official Video)", "[Lyrics]", "(HD)"… removed |
| Contributing artists | site's artist → artist part of "Artist - Song" → channel name (minus " - Topic"/"VEVO") |
| Album | site's album → playlist name |
| # (track) | site's track number → position in the playlist |
| Year | release year → upload year |
| Genre | site's genre/category |

MP3s use ID3v2.3, the version Explorer reads most reliably.

## Build

Requirements: Flutter (stable), Rust (MSVC toolchain), Visual Studio 2022 Build Tools with
the "Desktop development with C++" workload.

```powershell
cargo install flutter_rust_bridge_codegen   # once
flutter_rust_bridge_codegen generate        # after changing rust/src/api/*
flutter run -d windows                      # debug
flutter build windows --release             # build\windows\x64\runner\Release\
```

Rust unit tests: `cd rust; cargo test`.

Install the build on this PC with Desktop and Start menu shortcuts:
`powershell -ExecutionPolicy Bypass -File scripts\install-windows.ps1`.

## Roadmap ideas

Tray icon, drag-and-drop, built-in player (media_kit), channel subscriptions,
scheduled downloads, in-app browser media detection.

## License

Reelstow is free software under the [GNU General Public License v3.0](LICENSE).

It downloads and runs these separate programs, which keep their own licenses:
[yt-dlp](https://github.com/yt-dlp/yt-dlp) (Unlicense),
[FFmpeg](https://ffmpeg.org/) (GPL build from [yt-dlp/FFmpeg-Builds](https://github.com/yt-dlp/FFmpeg-Builds)) and
[Deno](https://deno.com/) (MIT).

## Legal

Users are responsible for complying with the terms of the sites they download from and
with copyright law. Reelstow does not circumvent DRM.
