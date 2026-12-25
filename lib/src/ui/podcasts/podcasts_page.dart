import 'package:material_ui/material_ui.dart';

import '../../app_state.dart';
import '../../podcast_state.dart';
import '../../rust/api/app.dart' as core;
import '../../rust/api/types.dart';
import 'episode_tile.dart';
import 'podcast_dialogs.dart';
import 'podcast_widgets.dart';

/// Podcasts: shows on the left, episodes on the right.
class PodcastsPage extends StatefulWidget {
  const PodcastsPage({super.key, required this.app});

  final AppState app;

  @override
  State<PodcastsPage> createState() => _PodcastsPageState();
}

class _PodcastsPageState extends State<PodcastsPage> {
  final _search = TextEditingController();

  PodcastState get pods => widget.app.podcasts;

  @override
  void dispose() {
    _search.dispose();
    super.dispose();
  }

  Future<void> _add([String? initial]) async {
    final show = await showAddPodcastDialog(context, pods, initial: initial);
    if (show == null || !mounted) return;
    ScaffoldMessenger.of(context).showSnackBar(
      SnackBar(
        content: Text(
          show.autoDownload
              ? 'Subscribed to ${show.title}. The newest episode is downloading.'
              : 'Subscribed to ${show.title}.',
        ),
      ),
    );
  }

  Future<void> _check({int? showId}) async {
    try {
      final n = await pods.check(showId: showId);
      if (!mounted) return;
      ScaffoldMessenger.of(context).showSnackBar(
        SnackBar(
          content: Text(
            n == 0
                ? 'No new episodes'
                : n == 1
                ? '1 new episode'
                : '$n new episodes',
          ),
        ),
      );
    } catch (e) {
      if (mounted) {
        ScaffoldMessenger.of(context).showSnackBar(SnackBar(content: Text(cleanError(e))));
      }
    }
  }

  Future<void> _import() async {
    try {
      final r = await pods.importOpml();
      if (r == null || !mounted) return;
      final failed = r.failed.isEmpty ? '' : ' ${r.failed.length} could not be read.';
      ScaffoldMessenger.of(context).showSnackBar(
        SnackBar(
          duration: const Duration(seconds: 6),
          content: Text('Found ${r.found} podcasts; subscribed to ${r.added} new.$failed'),
        ),
      );
    } catch (e) {
      if (mounted) {
        ScaffoldMessenger.of(context).showSnackBar(SnackBar(content: Text(cleanError(e))));
      }
    }
  }

  Future<void> _export() async {
    final path = await pods.exportOpml();
    if (path == null || !mounted) return;
    ScaffoldMessenger.of(context).showSnackBar(
      SnackBar(
        content: const Text('Podcast list saved'),
        action: SnackBarAction(label: 'Show', onPressed: () => widget.app.reveal(path)),
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    return ListenableBuilder(
      listenable: Listenable.merge([pods, widget.app]),
      builder: (context, _) {
        final scheme = Theme.of(context).colorScheme;
        return Row(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            SizedBox(
              width: 290,
              child: Material(color: scheme.surfaceContainerLow, child: _sidebar(context)),
            ),
            VerticalDivider(width: 1, color: scheme.outlineVariant),
            Expanded(child: _main(context)),
          ],
        );
      },
    );
  }

  Widget _sidebar(BuildContext context) {
    final scheme = Theme.of(context).colorScheme;
    final text = Theme.of(context).textTheme;
    Widget nav(EpisodeView v, IconData icon, String label, {int count = 0}) {
      final selected = pods.showId == null && pods.view == v && pods.hits == null;
      return ListTile(
        dense: true,
        selected: selected,
        selectedTileColor: scheme.secondaryContainer,
        shape: RoundedRectangleBorder(borderRadius: BorderRadius.circular(24)),
        leading: Icon(icon, size: 20),
        title: Text(label),
        trailing: count > 0 ? Text('$count', style: text.labelMedium) : null,
        onTap: () {
          _search.clear();
          pods.openView(v);
        },
      );
    }

    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Padding(
          padding: const EdgeInsets.fromLTRB(14, 12, 14, 8),
          child: FilledButton.icon(
            onPressed: _add,
            icon: const Icon(Icons.add),
            label: const Text('Add a podcast'),
          ),
        ),
        Padding(
          padding: const EdgeInsets.fromLTRB(14, 0, 14, 6),
          child: Tooltip(
            message: 'Searches titles, show notes and transcripts',
            waitDuration: const Duration(milliseconds: 600),
            child: TextField(
              controller: _search,
              onChanged: pods.search,
              decoration: InputDecoration(
                isDense: true,
                hintText: 'Search all episodes',
                prefixIcon: const Icon(Icons.search, size: 20),
                border: const OutlineInputBorder(),
                suffixIcon: _search.text.isEmpty
                    ? null
                    : IconButton(
                        iconSize: 16,
                        icon: const Icon(Icons.close),
                        onPressed: () {
                          _search.clear();
                          pods.search('');
                        },
                      ),
              ),
            ),
          ),
        ),
        Padding(
          padding: const EdgeInsets.symmetric(horizontal: 8),
          child: Column(
            children: [
              nav(EpisodeView.latest, Icons.schedule, 'Latest episodes'),
              nav(EpisodeView.new_, Icons.new_releases_outlined, 'New', count: pods.newCount),
              nav(EpisodeView.downloaded, Icons.download_done, 'Downloaded'),
            ],
          ),
        ),
        Padding(
          padding: const EdgeInsets.fromLTRB(20, 10, 6, 2),
          child: Row(
            children: [
              Expanded(child: Text('Shows', style: text.titleSmall)),
              IconButton(
                tooltip: 'Look for new episodes',
                onPressed: pods.checking || pods.shows.isEmpty ? null : () => _check(),
                icon: pods.checking
                    ? const SizedBox(width: 18, height: 18, child: CircularProgressIndicator(strokeWidth: 2))
                    : const Icon(Icons.refresh, size: 20),
              ),
              PopupMenuButton<String>(
                tooltip: 'More',
                icon: const Icon(Icons.more_vert, size: 20),
                onSelected: (v) => switch (v) {
                  'import' => _import(),
                  'export' => _export(),
                  'transcriber' => ensureTranscriber(context, pods),
                  _ => null,
                },
                itemBuilder: (_) => [
                  const PopupMenuItem(value: 'import', child: Text('Import a podcast list (OPML)…')),
                  if (pods.shows.isNotEmpty)
                    const PopupMenuItem(value: 'export', child: Text('Export your podcast list (OPML)…')),
                  if (!(pods.transcriber?.installed ?? false))
                    const PopupMenuItem(value: 'transcriber', child: Text('Set up transcripts…')),
                ],
              ),
            ],
          ),
        ),
        Expanded(
          child: pods.shows.isEmpty
              ? Padding(
                  padding: const EdgeInsets.all(20),
                  child: Text(
                    'Shows you subscribe to appear here.',
                    style: text.bodySmall?.copyWith(color: scheme.onSurfaceVariant),
                  ),
                )
              : ListView(
                  padding: const EdgeInsets.fromLTRB(8, 0, 8, 12),
                  children: [
                    for (final s in pods.shows)
                      ListTile(
                        dense: true,
                        selected: pods.showId == s.id && pods.hits == null,
                        selectedTileColor: scheme.secondaryContainer,
                        shape: RoundedRectangleBorder(borderRadius: BorderRadius.circular(12)),
                        contentPadding: const EdgeInsets.symmetric(horizontal: 8),
                        leading: Artwork(path: s.imagePath, url: s.imageUrl, size: 36, radius: 6),
                        title: Text(s.title, maxLines: 1, overflow: TextOverflow.ellipsis),
                        subtitle: s.lastError != null
                            ? Text('Could not check', style: TextStyle(color: scheme.error))
                            : null,
                        trailing: s.unplayed > 0
                            ? Badge(
                                label: Text('${s.unplayed}'),
                                backgroundColor: scheme.primary,
                                textColor: scheme.onPrimary,
                              )
                            : null,
                        onTap: () {
                          _search.clear();
                          pods.openShow(s.id);
                        },
                      ),
                  ],
                ),
        ),
        if (pods.transcriber != null && pods.transcriber!.waiting > 0)
          Padding(
            padding: const EdgeInsets.fromLTRB(20, 0, 20, 12),
            child: Text(
              'Transcribing: ${pods.transcriber!.waiting} '
              '${pods.transcriber!.waiting == 1 ? 'episode' : 'episodes'} in line',
              style: text.bodySmall?.copyWith(color: scheme.onSurfaceVariant),
            ),
          ),
      ],
    );
  }

  Widget _main(BuildContext context) {
    if (pods.error != null && !pods.loaded) {
      return Center(child: Text('Podcasts could not start: ${pods.error}'));
    }
    if (!pods.loaded) return const Center(child: CircularProgressIndicator());
    if (pods.hits != null) return _results(context);
    if (pods.shows.isEmpty) return _welcome(context);
    final show = pods.show;
    final episodes = pods.episodes;
    return CustomScrollView(
      key: PageStorageKey('pods-${pods.showId}-${pods.view}'),
      slivers: [
        SliverToBoxAdapter(
          child: show != null ? _ShowHeader(page: this, show: show) : _viewHeader(context),
        ),
        if (episodes.isEmpty)
          SliverFillRemaining(
            hasScrollBody: false,
            child: Center(
              child: Padding(
                padding: const EdgeInsets.all(32),
                child: Text(switch (pods.view) {
                  EpisodeView.new_ => 'No new episodes. New ones appear here as they come out.',
                  EpisodeView.downloaded => 'No episodes downloaded yet.',
                  _ => 'No episodes.',
                }),
              ),
            ),
          )
        else
          SliverList.separated(
            itemCount: episodes.length,
            separatorBuilder: (_, _) => const Divider(height: 1, indent: 90),
            itemBuilder: (_, i) => EpisodeTile(
              key: ValueKey(episodes[i].id),
              app: widget.app,
              episode: episodes[i],
              withShow: show == null,
            ),
          ),
      ],
    );
  }

  Widget _viewHeader(BuildContext context) {
    final text = Theme.of(context).textTheme;
    final (title, sub) = switch (pods.view) {
      EpisodeView.latest => ('Latest episodes', 'From every show you subscribe to'),
      EpisodeView.new_ => ('New', 'Published since you subscribed, not played yet'),
      EpisodeView.downloaded => ('Downloaded', 'Saved on this computer'),
    };
    return Padding(
      padding: const EdgeInsets.fromLTRB(20, 16, 16, 8),
      child: Row(
        children: [
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(title, style: text.headlineSmall),
                Text(sub, style: text.bodySmall),
              ],
            ),
          ),
          if (pods.view == EpisodeView.new_ && pods.episodes.isNotEmpty)
            TextButton.icon(
              onPressed: () => pods.setPlayed(pods.episodes, true),
              icon: const Icon(Icons.done_all, size: 18),
              label: const Text('Mark all as played'),
            ),
          if (pods.checkedNote != null && !pods.checking)
            Padding(
              padding: const EdgeInsets.only(left: 8),
              child: Text(pods.checkedNote!, style: text.bodySmall),
            ),
        ],
      ),
    );
  }

  Widget _welcome(BuildContext context) {
    final text = Theme.of(context).textTheme;
    final scheme = Theme.of(context).colorScheme;
    return Center(
      child: ConstrainedBox(
        constraints: const BoxConstraints(maxWidth: 520),
        child: Column(
          mainAxisSize: MainAxisSize.min,
          children: [
            Icon(Icons.podcasts, size: 72, color: scheme.primary),
            const SizedBox(height: 16),
            Text('Podcasts, downloaded for you', style: text.headlineSmall),
            const SizedBox(height: 8),
            const Text(
              'Subscribe to a show and Reelstow downloads new episodes as they come out, '
              'with the show, title, date and cover art in each file. It can also write '
              'down what is said, so you can search every episode.',
              textAlign: TextAlign.center,
            ),
            const SizedBox(height: 20),
            Wrap(
              spacing: 12,
              runSpacing: 8,
              alignment: WrapAlignment.center,
              children: [
                FilledButton.icon(
                  onPressed: _add,
                  icon: const Icon(Icons.add),
                  label: const Text('Add a podcast'),
                ),
                OutlinedButton.icon(
                  onPressed: _import,
                  icon: const Icon(Icons.file_open_outlined),
                  label: const Text('Import a list (OPML)'),
                ),
              ],
            ),
          ],
        ),
      ),
    );
  }

  Widget _results(BuildContext context) {
    final text = Theme.of(context).textTheme;
    final hits = pods.hits!;
    final inEpisodes = hits.where((h) => h.atMs == null).toList();
    final inTranscripts = hits.where((h) => h.atMs != null).toList();
    if (hits.isEmpty) {
      return Center(child: Text('Nothing found for "${pods.query}".'));
    }
    Widget heading(String s) => Padding(
      padding: const EdgeInsets.fromLTRB(20, 18, 20, 4),
      child: Text(s, style: text.titleMedium),
    );
    return ListView(
      children: [
        if (inEpisodes.isNotEmpty) heading('Episodes (${inEpisodes.length})'),
        for (final h in inEpisodes)
          EpisodeTile(
            app: widget.app,
            episode: h.episode,
            withShow: true,
            snippet: h.snippet,
            query: pods.query,
          ),
        if (inTranscripts.isNotEmpty) heading('Said in an episode (${inTranscripts.length})'),
        for (final h in inTranscripts)
          EpisodeTile(
            app: widget.app,
            episode: h.episode,
            withShow: true,
            snippet: h.snippet,
            atMs: h.atMs,
            query: pods.query,
          ),
      ],
    );
  }
}

class _ShowHeader extends StatelessWidget {
  const _ShowHeader({required this.page, required this.show});

  final _PodcastsPageState page;
  final PodcastShow show;

  @override
  Widget build(BuildContext context) {
    final text = Theme.of(context).textTheme;
    final scheme = Theme.of(context).colorScheme;
    final pods = page.pods;
    return Padding(
      padding: const EdgeInsets.fromLTRB(20, 18, 16, 8),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Row(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Artwork(path: show.imagePath, url: show.imageUrl, size: 112, radius: 12),
              const SizedBox(width: 18),
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text(show.title, style: text.headlineSmall),
                    if (show.author.isNotEmpty)
                      Text(show.author, style: text.titleSmall?.copyWith(color: scheme.onSurfaceVariant)),
                    const SizedBox(height: 6),
                    Text(
                      [
                        '${show.episodeCount} episodes',
                        if (show.downloaded > 0) '${show.downloaded} downloaded',
                        if (show.unplayed > 0) '${show.unplayed} new',
                      ].join(' · '),
                      style: text.bodySmall,
                    ),
                    if (show.description.isNotEmpty) ...[
                      const SizedBox(height: 6),
                      Text(
                        show.description.replaceAll('\n', ' '),
                        maxLines: 3,
                        overflow: TextOverflow.ellipsis,
                        style: text.bodySmall,
                      ),
                    ],
                    if (show.lastError != null) ...[
                      const SizedBox(height: 6),
                      Text(
                        'The last check failed: ${show.lastError}',
                        style: text.bodySmall?.copyWith(color: scheme.error),
                      ),
                    ],
                  ],
                ),
              ),
              IconButton(
                tooltip: 'Look for new episodes',
                onPressed: pods.checking ? null : () => page._check(showId: show.id),
                icon: const Icon(Icons.refresh),
              ),
              IconButton(
                tooltip: 'Open the folder',
                onPressed: () => page.widget.app.open(show.folder),
                icon: const Icon(Icons.folder_open_outlined),
              ),
              PopupMenuButton<String>(
                tooltip: 'More',
                onSelected: (v) async {
                  switch (v) {
                    case 'played':
                      await pods.setShowPlayed(show);
                    case 'site':
                      await core.openUrl(url: show.link);
                    case 'unsubscribe':
                      await confirmUnsubscribe(context, pods, show);
                  }
                },
                itemBuilder: (_) => [
                  const PopupMenuItem(value: 'played', child: Text('Mark every episode as played')),
                  if (show.link.startsWith('http'))
                    PopupMenuItem(
                      value: 'site',
                      child: Text(show.isVideoChannel ? 'Open on YouTube' : 'Open the podcast\'s website'),
                    ),
                  const PopupMenuItem(value: 'unsubscribe', child: Text('Unsubscribe…')),
                ],
              ),
            ],
          ),
          const SizedBox(height: 10),
          Wrap(
            spacing: 24,
            runSpacing: 4,
            children: [
              _Toggle(
                label: 'Download new episodes automatically',
                value: show.autoDownload,
                onChanged: (v) => pods.setOptions(show, autoDownload: v),
              ),
              _Toggle(
                label: 'Transcribe new downloads',
                value: show.transcribe,
                onChanged: (v) async {
                  if (v && !await ensureTranscriber(context, pods)) return;
                  await pods.setOptions(show, transcribe: v);
                },
              ),
              _KeepChoice(
                value: show.keepLatest,
                onChanged: (v) => pods.setOptions(show, keepLatest: v),
              ),
            ],
          ),
          if (show.isVideoChannel)
            Padding(
              padding: const EdgeInsets.only(bottom: 6),
              child: Text(
                'A YouTube channel: new videos are saved as sound (M4A), tagged like episodes. '
                'Shorts are left out.',
                style: text.bodySmall?.copyWith(color: scheme.onSurfaceVariant),
              ),
            ),
          const SizedBox(height: 4),
          const Divider(height: 1),
        ],
      ),
    );
  }
}

/// How many downloaded episodes a show keeps; older ones go to the Recycle Bin.
class _KeepChoice extends StatelessWidget {
  const _KeepChoice({required this.value, required this.onChanged});

  final int value;
  final ValueChanged<int> onChanged;

  static const _choices = [0, 1, 3, 5, 10, 25];

  @override
  Widget build(BuildContext context) {
    final choices = _choices.contains(value) ? _choices : [..._choices, value];
    return Tooltip(
      message: 'Older downloads go to the Recycle Bin, so they can still be restored.',
      child: Row(
        mainAxisSize: MainAxisSize.min,
        children: [
          const Icon(Icons.auto_delete_outlined, size: 20),
          const SizedBox(width: 8),
          DropdownButton<int>(
            value: value,
            style: Theme.of(context).textTheme.bodyMedium,
            underline: const SizedBox.shrink(),
            onChanged: (v) {
              if (v != null) onChanged(v);
            },
            items: [
              for (final n in choices)
                DropdownMenuItem(
                  value: n,
                  child: Text(switch (n) {
                    0 => 'Keep all downloads',
                    1 => 'Keep only the latest download',
                    _ => 'Keep only the latest $n downloads',
                  }),
                ),
            ],
          ),
        ],
      ),
    );
  }
}

class _Toggle extends StatelessWidget {
  const _Toggle({required this.label, required this.value, required this.onChanged});

  final String label;
  final bool value;
  final ValueChanged<bool> onChanged;

  @override
  Widget build(BuildContext context) {
    return InkWell(
      borderRadius: BorderRadius.circular(8),
      onTap: () => onChanged(!value),
      child: Padding(
        padding: const EdgeInsets.symmetric(vertical: 4),
        child: Row(
          mainAxisSize: MainAxisSize.min,
          children: [
            Switch(value: value, onChanged: onChanged),
            const SizedBox(width: 8),
            Text(label),
          ],
        ),
      ),
    );
  }
}
