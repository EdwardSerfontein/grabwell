import 'package:material_ui/material_ui.dart';

import '../../app_state.dart';
import '../../format.dart';
import '../../podcast_state.dart';
import '../../rust/api/app.dart' as core;
import '../../rust/api/types.dart';
import 'podcast_dialogs.dart';
import 'podcast_widgets.dart';

/// One episode: artwork, title, notes, and what can be done with it now.
class EpisodeTile extends StatelessWidget {
  const EpisodeTile({
    super.key,
    required this.app,
    required this.episode,
    this.withShow = false,
    this.snippet,
    this.atMs,
    this.query,
  });

  final AppState app;
  final PodcastEpisode episode;
  final bool withShow;

  /// A search hit's words, shown in place of the notes.
  final String? snippet;
  final int? atMs;
  final String? query;

  PodcastState get pods => app.podcasts;

  bool get _downloading {
    final d = app.downloadById(episode.downloadId);
    return d != null &&
        episode.filePath == null &&
        (isActiveStatus(d.status) || d.status == DownloadStatus.paused);
  }

  Future<void> _play(BuildContext context) async {
    final f = episode.filePath;
    if (f == null) return;
    await app.open(f);
    if (!episode.played) await pods.setPlayed([episode], true);
  }

  Future<void> _download(BuildContext context) async {
    if (!app.toolsReady) {
      ScaffoldMessenger.of(context).showSnackBar(
        const SnackBar(content: Text('Still setting up the download tools. Try again in a moment.')),
      );
      return;
    }
    try {
      await pods.download(episode);
    } catch (e) {
      if (context.mounted) {
        ScaffoldMessenger.of(context).showSnackBar(SnackBar(content: Text(cleanError(e))));
      }
    }
  }

  Future<void> _transcribe(BuildContext context) async {
    if (!await ensureTranscriber(context, pods)) return;
    try {
      await pods.transcribe(episode);
    } catch (e) {
      if (context.mounted) {
        ScaffoldMessenger.of(context).showSnackBar(SnackBar(content: Text(cleanError(e))));
      }
    }
  }

  @override
  Widget build(BuildContext context) {
    final scheme = Theme.of(context).colorScheme;
    final text = Theme.of(context).textTheme;
    final e = episode;
    final show = pods.showById(e.showId);
    final download = app.downloadById(e.downloadId);
    final failed = e.filePath == null && download?.status == DownloadStatus.failed;
    final working = e.transcript == TranscriptState.working;
    final progress = pods.transcribing[e.id] ?? e.transcriptProgress;

    return InkWell(
      onTap: () => snippet != null && atMs != null
          ? showTranscript(context, app, e, atMs: atMs, find: query)
          : showNotesDialog(context, e),
      onDoubleTap: e.filePath != null ? () => _play(context) : null,
      child: Padding(
        padding: const EdgeInsets.symmetric(horizontal: 20, vertical: 10),
        child: Row(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            episodeArtwork(e, show, 56),
            const SizedBox(width: 14),
            Expanded(
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Row(
                    children: [
                      if (e.isNew)
                        Container(
                          margin: const EdgeInsets.only(right: 8),
                          padding: const EdgeInsets.symmetric(horizontal: 6, vertical: 1),
                          decoration: BoxDecoration(
                            color: scheme.primary,
                            borderRadius: BorderRadius.circular(4),
                          ),
                          child: Text(
                            'NEW',
                            style: text.labelSmall?.copyWith(
                              color: scheme.onPrimary,
                              fontWeight: FontWeight.bold,
                            ),
                          ),
                        ),
                      Expanded(
                        child: Text(
                          e.title,
                          maxLines: 2,
                          overflow: TextOverflow.ellipsis,
                          style: text.titleSmall?.copyWith(color: e.played ? scheme.onSurfaceVariant : null),
                        ),
                      ),
                    ],
                  ),
                  const SizedBox(height: 2),
                  Text(
                    [
                      episodeMeta(e, withShow: withShow),
                      if (e.played) 'Played',
                    ].where((s) => s.isNotEmpty).join(' · '),
                    style: text.bodySmall?.copyWith(color: scheme.onSurfaceVariant),
                  ),
                  const SizedBox(height: 4),
                  if (snippet != null)
                    Row(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        if (atMs != null)
                          Padding(
                            padding: const EdgeInsets.only(right: 8, top: 1),
                            child: Text(
                              '${formatAt(atMs!)} ›',
                              style: text.bodySmall?.copyWith(color: scheme.primary),
                            ),
                          ),
                        Expanded(child: snippetText(context, snippet!, style: text.bodySmall, maxLines: 2)),
                      ],
                    )
                  else if (e.description.isNotEmpty)
                    Text(
                      e.description.replaceAll('\n', ' '),
                      maxLines: 2,
                      overflow: TextOverflow.ellipsis,
                      style: text.bodySmall,
                    ),
                  if (_downloading && download != null) ...[
                    const SizedBox(height: 6),
                    Row(
                      children: [
                        Expanded(
                          child: LinearProgressIndicator(
                            value: download.totalBytes > 0 ? download.progress : null,
                          ),
                        ),
                        const SizedBox(width: 10),
                        Text(
                          download.status == DownloadStatus.paused
                              ? 'Paused'
                              : download.status == DownloadStatus.queued
                              ? 'Waiting'
                              : [
                                  if (download.totalBytes > 0) '${(download.progress * 100).round()}%',
                                  formatSpeed(download.speedBps),
                                ].where((s) => s.isNotEmpty).join(' · '),
                          style: text.bodySmall,
                        ),
                      ],
                    ),
                  ],
                  if (failed) ...[
                    const SizedBox(height: 4),
                    Text(
                      'Download failed: ${download?.error ?? ''}',
                      maxLines: 2,
                      overflow: TextOverflow.ellipsis,
                      style: text.bodySmall?.copyWith(color: scheme.error),
                    ),
                  ],
                  if (e.transcript == TranscriptState.waiting || working) ...[
                    const SizedBox(height: 6),
                    Row(
                      children: [
                        Icon(Icons.subtitles_outlined, size: 16, color: scheme.primary),
                        const SizedBox(width: 6),
                        Text(
                          working ? 'Transcribing ${(progress * 100).round()}%' : 'Waiting to transcribe',
                          style: text.bodySmall,
                        ),
                        const SizedBox(width: 10),
                        if (working)
                          SizedBox(
                            width: 120,
                            child: LinearProgressIndicator(value: progress > 0 ? progress : null),
                          ),
                      ],
                    ),
                  ],
                  if (e.transcript == TranscriptState.failed) ...[
                    const SizedBox(height: 4),
                    Text(
                      'Transcript failed: ${e.transcriptError ?? ''}',
                      maxLines: 2,
                      overflow: TextOverflow.ellipsis,
                      style: text.bodySmall?.copyWith(color: scheme.error),
                    ),
                  ],
                ],
              ),
            ),
            const SizedBox(width: 12),
            _actions(context, scheme, download),
          ],
        ),
      ),
    );
  }

  Widget _actions(BuildContext context, ColorScheme scheme, DownloadItem? download) {
    final e = episode;
    final Widget main;
    if (e.filePath != null) {
      main = FilledButton.tonalIcon(
        onPressed: () => _play(context),
        icon: const Icon(Icons.play_arrow),
        label: const Text('Play'),
      );
    } else if (_downloading) {
      main = IconButton(
        tooltip: 'Stop downloading',
        onPressed: () => app.cancel(download!),
        icon: const Icon(Icons.stop_circle_outlined),
      );
    } else {
      main = IconButton.filledTonal(
        tooltip: failed(download) ? 'Try again' : 'Download',
        onPressed: () => _download(context),
        icon: Icon(failed(download) ? Icons.refresh : Icons.download),
      );
    }
    return Row(
      mainAxisSize: MainAxisSize.min,
      children: [
        if (e.transcript == TranscriptState.done)
          IconButton(
            tooltip: 'Transcript',
            onPressed: () => showTranscript(context, app, e, atMs: atMs, find: query),
            icon: const Icon(Icons.subtitles_outlined),
          ),
        main,
        PopupMenuButton<String>(
          tooltip: 'More',
          onSelected: (v) async {
            switch (v) {
              case 'played':
                await pods.setPlayed([e], !e.played);
              case 'notes':
                await showNotesDialog(context, e);
              case 'folder':
                await app.reveal(e.filePath!);
              case 'transcribe':
                await _transcribe(context);
              case 'stop-transcribe':
                await pods.cancelTranscription(e);
              case 'transcript':
                await showTranscript(context, app, e);
              case 'page':
                await core.openUrl(url: e.link);
              case 'delete':
                await pods.deleteFile(e);
            }
          },
          itemBuilder: (_) => [
            PopupMenuItem(value: 'played', child: Text(e.played ? 'Mark as not played' : 'Mark as played')),
            const PopupMenuItem(value: 'notes', child: Text('Show notes')),
            if (e.filePath != null) const PopupMenuItem(value: 'folder', child: Text('Show in folder')),
            if (e.filePath != null &&
                (e.transcript == TranscriptState.none || e.transcript == TranscriptState.failed))
              const PopupMenuItem(value: 'transcribe', child: Text('Transcribe')),
            if (e.filePath != null && e.transcript == TranscriptState.done)
              const PopupMenuItem(value: 'transcribe', child: Text('Transcribe again')),
            if (e.transcript == TranscriptState.waiting || e.transcript == TranscriptState.working)
              const PopupMenuItem(value: 'stop-transcribe', child: Text('Stop transcribing')),
            if (e.transcript == TranscriptState.done)
              const PopupMenuItem(value: 'transcript', child: Text('Read the transcript')),
            if (e.link.isNotEmpty)
              const PopupMenuItem(value: 'page', child: Text('Open the episode\'s page')),
            if (e.filePath != null) const PopupMenuItem(value: 'delete', child: Text('Delete the download')),
          ],
        ),
      ],
    );
  }

  bool failed(DownloadItem? d) => episode.filePath == null && d?.status == DownloadStatus.failed;
}
