# Grabwell

A desktop video/audio downloader: Flutter UI + Rust core, driving yt-dlp, ffmpeg and Deno.

## Features

- Paste a link from YouTube or [any site yt-dlp supports](https://github.com/yt-dlp/yt-dlp/blob/master/supportedsites.md), see the title, thumbnail and size of each quality.
- Video from 8K down to 144p (MP4), or audio as MP3 / M4A.
- Whole playlists, saved into a folder per playlist with numbered files.
- Download queue with parallel downloads, progress, speed and time left; cancel, retry, resume after restart.
- Files are tagged for Windows Explorer and music players: title, artist, album, track number, year, cover art.
- Downloads and verifies its own tools on first run; one click updates them.

## Download

Windows 10/11 (x64): get `Grabwell-windows-x64.zip` from the
[latest release](../../releases/latest), unzip it anywhere and run `grabwell.exe`.

## Architecture

```
Flutter (lib/)                         Rust (rust/src/)
  main.dart                              api/app.rs     ← functions exposed to Dart
  src/app_state.dart  ── FRB bridge ──►  api/types.rs   ← shared data types
  src/ui/*                               engine/
                                           tools.rs     download + SHA-256 verify yt-dlp, ffmpeg, deno
                                           ytdlp.rs     analyse URLs (-J), build download args, parse progress
                                           manager.rs   queue: N parallel jobs, cancel/retry, events
                                           store.rs     SQLite history + settings
                                           paths.rs     data dirs, hidden child processes, kill tree
```

- Data and tools live in `%LOCALAPPDATA%\Grabwell\` (`bin\`, `grabwell.db`).
- Downloads go to `Downloads\Grabwell` by default (changeable in Settings).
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

## Roadmap ideas

Clipboard watcher, tray icon, drag-and-drop, subtitles, trimming (section downloads),
built-in player (media_kit), channel subscriptions, in-app browser media detection.

## License

Grabwell is free software under the [GNU General Public License v3.0](LICENSE).

It downloads and runs these separate programs, which keep their own licenses:
[yt-dlp](https://github.com/yt-dlp/yt-dlp) (Unlicense),
[FFmpeg](https://ffmpeg.org/) (GPL build from [yt-dlp/FFmpeg-Builds](https://github.com/yt-dlp/FFmpeg-Builds)) and
[Deno](https://deno.com/) (MIT).

## Legal

Users are responsible for complying with the terms of the sites they download from and
with copyright law. Grabwell does not circumvent DRM.
