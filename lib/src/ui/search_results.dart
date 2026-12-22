import 'package:material_ui/material_ui.dart';

import '../format.dart';
import '../rust/api/types.dart';

/// YouTube search hits, each with "Choose quality…" and one-click downloads.
class SearchResults extends StatelessWidget {
  const SearchResults({
    super.key,
    required this.query,
    required this.results,
    required this.onChoose,
    required this.onQuick,
    required this.onClose,
  });

  final String query;
  final List<SearchResult> results;
  final void Function(SearchResult) onChoose;
  final void Function(SearchResult, String key, String label) onQuick;
  final VoidCallback onClose;

  @override
  Widget build(BuildContext context) {
    final text = Theme.of(context).textTheme;
    final scheme = Theme.of(context).colorScheme;
    return Card(
      clipBehavior: Clip.antiAlias,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Padding(
            padding: const EdgeInsets.fromLTRB(16, 8, 4, 0),
            child: Row(
              children: [
                Expanded(
                  child: Text(
                      results.isEmpty
                          ? 'No YouTube results for "$query"'
                          : 'YouTube results for "$query"',
                      style: text.titleSmall),
                ),
                IconButton(
                    tooltip: 'Close', icon: const Icon(Icons.close), onPressed: onClose),
              ],
            ),
          ),
          ConstrainedBox(
            constraints: BoxConstraints(
                maxHeight: (MediaQuery.of(context).size.height * 0.42).clamp(160, 420)),
            child: ListView.builder(
              shrinkWrap: true,
              itemCount: results.length,
              itemBuilder: (_, i) {
                final r = results[i];
                final meta = [
                  if (r.uploader != null) r.uploader!,
                  if (r.durationSecs != null) formatDuration(r.durationSecs),
                  if (r.viewCount != null) '${formatCount(r.viewCount)} views',
                ].join(' · ');
                final placeholder = Container(
                    color: scheme.surfaceContainerHighest,
                    child: const Icon(Icons.movie_outlined));
                return InkWell(
                  onTap: () => onChoose(r),
                  child: Padding(
                    padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 6),
                    child: Row(
                      children: [
                        ClipRRect(
                          borderRadius: BorderRadius.circular(6),
                          child: SizedBox(
                            width: 112,
                            height: 63,
                            child: r.thumbnail == null
                                ? placeholder
                                : Image.network(r.thumbnail!,
                                    fit: BoxFit.cover,
                                    errorBuilder: (_, _, _) => placeholder),
                          ),
                        ),
                        const SizedBox(width: 12),
                        Expanded(
                          child: Column(
                            crossAxisAlignment: CrossAxisAlignment.start,
                            children: [
                              Text(r.title,
                                  maxLines: 2,
                                  overflow: TextOverflow.ellipsis,
                                  style: text.bodyMedium),
                              const SizedBox(height: 2),
                              Text(meta, style: text.bodySmall),
                            ],
                          ),
                        ),
                        const SizedBox(width: 8),
                        TextButton(
                            onPressed: () => onChoose(r), child: const Text('Choose quality…')),
                        IconButton(
                          tooltip: 'Download MP3 now',
                          icon: const Icon(Icons.music_note),
                          onPressed: () => onQuick(r, 'a:mp3', 'MP3 audio'),
                        ),
                        IconButton(
                          tooltip: 'Download best video now',
                          icon: const Icon(Icons.download),
                          onPressed: () => onQuick(r, 'v:best', 'Best video (MP4)'),
                        ),
                      ],
                    ),
                  ),
                );
              },
            ),
          ),
        ],
      ),
    );
  }
}
