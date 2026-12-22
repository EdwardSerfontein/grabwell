import 'package:material_ui/material_ui.dart';
import 'package:flutter/services.dart';

import '../app_state.dart';
import '../format.dart';
import '../rust/api/types.dart';

class DownloadTile extends StatelessWidget {
  const DownloadTile({
    super.key,
    required this.item,
    required this.state,
    this.highlighted = false,
  });

  final DownloadItem item;
  final AppState state;
  final bool highlighted;

  bool get _active => isActiveStatus(item.status);

  /// Open a finished file, or explain that it has gone.
  Future<void> _open(BuildContext context, {bool reveal = false}) async {
    final path = item.filePath;
    if (path == null) return;
    if (!await state.exists(path)) {
      if (!context.mounted) return;
      ScaffoldMessenger.of(context).showSnackBar(SnackBar(
        content: const Text('The file was moved or deleted.'),
        action: SnackBarAction(label: 'Download again', onPressed: () => state.retry(item)),
      ));
      return;
    }
    reveal ? await state.reveal(path) : await state.open(path);
  }

  @override
  Widget build(BuildContext context) {
    final scheme = Theme.of(context).colorScheme;
    final text = Theme.of(context).textTheme;

    return Padding(
      padding: const EdgeInsets.symmetric(horizontal: 12),
      child: Card(
        margin: const EdgeInsets.symmetric(vertical: 3),
        clipBehavior: Clip.antiAlias,
        shape: highlighted
            ? RoundedRectangleBorder(
                borderRadius: BorderRadius.circular(12),
                side: BorderSide(color: scheme.primary, width: 2))
            : null,
        child: InkWell(
          onDoubleTap: item.filePath != null ? () => _open(context) : null,
          child: Padding(
            padding: const EdgeInsets.all(10),
            child: Row(
              children: [
                _thumb(scheme),
                const SizedBox(width: 14),
                Expanded(
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Text(item.title,
                          maxLines: 1,
                          overflow: TextOverflow.ellipsis,
                          style: text.titleSmall),
                      const SizedBox(height: 4),
                      Row(
                        children: [
                          _statusChip(scheme),
                          const SizedBox(width: 8),
                          Expanded(
                            child: Text(_detail(),
                                maxLines: 2,
                                overflow: TextOverflow.ellipsis,
                                style: text.bodySmall?.copyWith(
                                    color: item.status == DownloadStatus.failed
                                        ? scheme.error
                                        : null)),
                          ),
                        ],
                      ),
                      if (_active) ...[
                        const SizedBox(height: 8),
                        LinearProgressIndicator(
                          value: item.status == DownloadStatus.queued
                              ? 0
                              : item.status == DownloadStatus.downloading &&
                                  item.totalBytes > 0
                              ? item.progress
                              : null,
                          borderRadius: BorderRadius.circular(4),
                        ),
                      ],
                    ],
                  ),
                ),
                const SizedBox(width: 8),
                ..._actions(context),
              ],
            ),
          ),
        ),
      ),
    );
  }

  Widget _thumb(ColorScheme scheme) {
    final placeholder = Container(
      color: scheme.surfaceContainerHighest,
      child: Icon(
          item.presetKey.startsWith('a:') ? Icons.music_note : Icons.movie_outlined),
    );
    return ClipRRect(
      borderRadius: BorderRadius.circular(6),
      child: SizedBox(
        width: 96,
        height: 54,
        child: item.thumbnail == null
            ? placeholder
            : Image.network(item.thumbnail!,
                fit: BoxFit.cover, errorBuilder: (_, _, _) => placeholder),
      ),
    );
  }

  Widget _statusChip(ColorScheme scheme) {
    final (label, color) = switch (item.status) {
      DownloadStatus.queued => ('Queued', scheme.outline),
      DownloadStatus.paused => ('Paused', scheme.secondary),
      DownloadStatus.downloading => ('${(item.progress * 100).toStringAsFixed(0)}%', scheme.primary),
      DownloadStatus.processing => ('Processing', scheme.tertiary),
      DownloadStatus.completed => ('Done', Colors.green),
      DownloadStatus.failed => ('Failed', scheme.error),
      DownloadStatus.cancelled => ('Cancelled', scheme.outline),
    };
    return Container(
      padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 2),
      decoration: BoxDecoration(
        color: color.withValues(alpha: 0.15),
        borderRadius: BorderRadius.circular(10),
      ),
      child: Text(label,
          style: TextStyle(color: color, fontSize: 12, fontWeight: FontWeight.w600)),
    );
  }

  String _detail() {
    switch (item.status) {
      case DownloadStatus.failed:
        return item.error ?? 'Failed';
      case DownloadStatus.completed:
        return [
          item.presetLabel,
          ..._optionNotes(),
          if (item.totalBytes > 0) formatBytes(item.totalBytes),
          if (item.finishedAt != null) formatWhen(item.finishedAt),
          if (item.filePath != null) item.filePath!,
        ].join(' · ');
      case DownloadStatus.paused:
        return [
          item.presetLabel,
          if (item.totalBytes > 0)
            '${formatBytes(item.downloadedBytes)} of ${formatBytes(item.totalBytes)}',
          'continues where it stopped',
        ].join(' · ');
      case DownloadStatus.downloading:
        return [
          item.presetLabel,
          if (item.stage.isNotEmpty) item.stage,
          if (item.totalBytes > 0)
            '${formatBytes(item.downloadedBytes)} / ${formatBytes(item.totalBytes)}',
          formatSpeed(item.speedBps),
          formatEta(item.etaSecs),
        ].where((s) => s.isNotEmpty).join(' · ');
      default:
        return [item.presetLabel, ..._optionNotes(), if (item.stage.isNotEmpty) item.stage]
            .join(' · ');
    }
  }

  List<String> _optionNotes() {
    final o = item.options;
    return [
      if (o.sectionStart != null || o.sectionEnd != null)
        'clip ${formatDuration(o.sectionStart ?? 0)}–${o.sectionEnd != null ? formatDuration(o.sectionEnd) : 'end'}',
      if (o.subtitleLang.isNotEmpty) '${languageName(o.subtitleLang)} subtitles',
      if (o.removeSponsors) 'no sponsors',
      if (o.playlistItems.isNotEmpty) 'videos ${o.playlistItems}',
    ];
  }

  List<Widget> _actions(BuildContext context) {
    final path = item.filePath;
    return [
      if (item.status == DownloadStatus.completed && path != null) ...[
        IconButton(
            tooltip: item.isPlaylist ? 'Open folder' : 'Play',
            icon: Icon(item.isPlaylist ? Icons.folder_outlined : Icons.play_circle_outline),
            onPressed: () => _open(context)),
        IconButton(
            tooltip: 'Show in folder',
            icon: const Icon(Icons.folder_open_outlined),
            onPressed: () => _open(context, reveal: true)),
      ],
      if (_active)
        IconButton(
            tooltip: 'Pause',
            icon: const Icon(Icons.pause_circle_outline),
            onPressed: () => state.pause(item)),
      if (item.status == DownloadStatus.paused)
        IconButton(
            tooltip: 'Resume',
            icon: const Icon(Icons.play_circle_outline),
            onPressed: () => state.resume(item)),
      if (_active || item.status == DownloadStatus.paused)
        IconButton(
            tooltip: 'Cancel',
            icon: const Icon(Icons.stop_circle_outlined),
            onPressed: () => state.cancel(item)),
      if (item.status == DownloadStatus.failed ||
          item.status == DownloadStatus.cancelled)
        IconButton(
            tooltip: 'Retry',
            icon: const Icon(Icons.refresh),
            onPressed: () => state.retry(item)),
      PopupMenuButton<String>(
        tooltip: 'More',
        onSelected: (v) async {
          switch (v) {
            case 'copy':
              await Clipboard.setData(ClipboardData(text: item.url));
              if (context.mounted) {
                ScaffoldMessenger.of(context)
                    .showSnackBar(const SnackBar(content: Text('Link copied')));
              }
            case 'page':
              await state.open(item.url);
            case 'again':
              await state.retry(item);
            case 'remove':
              await state.remove(item);
            case 'delete':
              final ok = await showDialog<bool>(
                context: context,
                builder: (c) => AlertDialog(
                  title: const Text('Delete file?'),
                  content: Text('This deletes "${item.filePath}" from disk.'),
                  actions: [
                    TextButton(
                        onPressed: () => Navigator.pop(c, false),
                        child: const Text('Keep')),
                    FilledButton(
                        onPressed: () => Navigator.pop(c, true),
                        child: const Text('Delete')),
                  ],
                ),
              );
              if (ok == true) await state.remove(item, deleteFile: true);
          }
        },
        itemBuilder: (_) => [
          const PopupMenuItem(value: 'copy', child: Text('Copy link')),
          const PopupMenuItem(value: 'page', child: Text('Open web page')),
          if (item.status == DownloadStatus.completed)
            const PopupMenuItem(value: 'again', child: Text('Download again')),
          const PopupMenuDivider(),
          const PopupMenuItem(value: 'remove', child: Text('Remove from list')),
          if (item.status == DownloadStatus.completed &&
              path != null &&
              !item.isPlaylist)
            const PopupMenuItem(value: 'delete', child: Text('Delete file')),
        ],
      ),
    ];
  }
}
