import 'package:material_ui/material_ui.dart';
import 'package:flutter/services.dart';

import '../app_state.dart';
import '../format.dart';
import '../rust/api/app.dart' as core;
import '../rust/api/types.dart';
import 'analysis_card.dart';
import 'download_tile.dart';
import 'podcasts/podcast_dialogs.dart';
import 'podcasts/podcasts_page.dart';
import 'search_results.dart';
import 'settings_dialog.dart';

/// Quality choices for links queued without analysis (batch, quick download).
const quickPresets = <(String, String)>[
  ('v:best', 'Best video (MP4)'),
  ('v:1080', '1080p video'),
  ('v:720', '720p video'),
  ('a:mp3', 'MP3 audio'),
  ('a:m4a', 'M4A audio'),
];

class HomePage extends StatefulWidget {
  const HomePage({super.key, required this.state});

  final AppState state;

  @override
  State<HomePage> createState() => _HomePageState();
}

class _HomePageState extends State<HomePage> {
  final _input = TextEditingController();
  final _inputFocus = FocusNode();
  final _listSearch = TextEditingController();
  final _scroll = ScrollController();
  bool _busy = false;
  bool _allowPlaylist = true;
  String? _error;
  MediaInfo? _info;
  List<SearchResult>? _results;
  String _resultsFor = '';

  AppState get state => widget.state;

  String get _text => _input.text.trim();
  List<String> get _links => extractLinks(_text);
  bool get _isLink => _links.length == 1 && _text == _links.first;
  bool get _hasPlaylist =>
      _isLink && (_text.contains('list=') || _text.contains('/playlist'));

  @override
  void initState() {
    super.initState();
    _input.addListener(() => setState(() {}));
    state.focusRequest.addListener(_onFocusRequest);
  }

  @override
  void dispose() {
    state.focusRequest.removeListener(_onFocusRequest);
    _input.dispose();
    _inputFocus.dispose();
    _listSearch.dispose();
    _scroll.dispose();
    super.dispose();
  }

  void _onFocusRequest() {
    if (state.focusRequest.value == null) return;
    state.setFilter(DownloadFilter.all);
    state.setQuery('');
    _listSearch.clear();
    if (_scroll.hasClients) _scroll.jumpTo(0);
  }

  Future<void> _paste() async {
    final text = (await Clipboard.getData(Clipboard.kTextPlain))?.text?.trim();
    if (text == null || text.isEmpty) return;
    _input.text = text;
    _go();
  }

  /// Analyse a link, queue several links, or search YouTube — whatever was typed.
  Future<void> _go() async {
    final text = _text;
    if (text.isEmpty || _busy) return;
    state.dismissClipboardLink();
    if (!state.toolsReady) {
      setState(
        () => _error =
            'Still setting up the download tools. Try again in a moment.',
      );
      return;
    }
    final links = _links;
    if (links.length > 1) {
      await _batch(links);
      return;
    }
    if (links.length == 1) {
      await _analyze(links.first);
    } else {
      await _search(text);
    }
  }

  Future<void> _analyze(String url, {bool? playlist}) async {
    state.dismissClipboardLink();
    setState(() {
      _busy = true;
      _error = null;
      _info = null;
    });
    try {
      final allow =
          playlist ??
          ((url.contains('list=') || url.contains('/playlist')) &&
              _allowPlaylist);
      final info = await state.analyze(url, allowPlaylist: allow);
      setState(() {
        _info = info;
        _results = null;
      });
    } catch (e) {
      setState(() => _error = _cleanError(e));
    } finally {
      setState(() => _busy = false);
    }
  }

  Future<void> _search(String query) async {
    setState(() {
      _busy = true;
      _error = null;
      _info = null;
      _results = null;
    });
    try {
      final results = await state.search(query);
      setState(() {
        _results = results;
        _resultsFor = query;
      });
    } catch (e) {
      setState(() => _error = _cleanError(e));
    } finally {
      setState(() => _busy = false);
    }
  }

  Future<void> _batch(List<String> links) async {
    final preset = await showDialog<(String, String)>(
      context: context,
      builder: (_) =>
          _BatchDialog(links: links, lastKey: state.settings.lastPresetKey),
    );
    if (preset == null) return;
    await state.downloadLinks(links, preset.$1, preset.$2);
    _input.clear();
    if (mounted) {
      ScaffoldMessenger.of(context).showSnackBar(
        SnackBar(content: Text('Added ${links.length} downloads')),
      );
    }
  }

  String _cleanError(Object e) => e
      .toString()
      .replaceFirst(RegExp(r'^AnyhowException\((.*)\)$', dotAll: true), r'$1')
      .trim();

  void _closePanels() => setState(() {
    _info = null;
    _results = null;
    _error = null;
  });

  @override
  Widget build(BuildContext context) {
    return CallbackShortcuts(
      bindings: {
        const SingleActivator(LogicalKeyboardKey.keyL, control: true): () =>
            _inputFocus.requestFocus(),
        const SingleActivator(LogicalKeyboardKey.escape): _closePanels,
      },
      child: ListenableBuilder(
        listenable: state,
        builder: (context, _) {
          final scheme = Theme.of(context).colorScheme;
          return Scaffold(
            appBar: AppBar(
              title: Row(
                children: [
                  const Text('Reelstow'),
                  const SizedBox(width: 24),
                  SegmentedButton<AppSection>(
                    showSelectedIcon: false,
                    style: const ButtonStyle(
                      visualDensity: VisualDensity.compact,
                    ),
                    segments: [
                      const ButtonSegment(
                        value: AppSection.downloads,
                        icon: Icon(Icons.download_outlined),
                        label: Text('Downloads'),
                      ),
                      ButtonSegment(
                        value: AppSection.podcasts,
                        icon: const Icon(Icons.podcasts),
                        label: Text(
                          state.podcasts.newCount > 0
                              ? 'Podcasts (${state.podcasts.newCount})'
                              : 'Podcasts',
                        ),
                      ),
                    ],
                    selected: {state.section},
                    onSelectionChanged: (v) => state.setSection(v.first),
                  ),
                ],
              ),
              actions: [
                if (state.activeCount > 0)
                  TextButton.icon(
                    onPressed: state.pauseAll,
                    icon: const Icon(Icons.pause),
                    label: const Text('Pause all'),
                  ),
                if (state.pausedCount > 0)
                  TextButton.icon(
                    onPressed: state.resumeAll,
                    icon: const Icon(Icons.play_arrow),
                    label: Text('Resume ${state.pausedCount}'),
                  ),
                IconButton(
                  tooltip: _freeBytes() == null
                      ? 'Open download folder'
                      : 'Open download folder (${formatBytes(_freeBytes()!)} free)',
                  icon: const Icon(Icons.folder_open_outlined),
                  onPressed: () => state.open(state.settings.outputDir),
                ),
                IconButton(
                  tooltip: 'Settings',
                  icon: const Icon(Icons.settings_outlined),
                  onPressed: () => showDialog(
                    context: context,
                    builder: (_) => SettingsDialog(state: state),
                  ),
                ),
                const SizedBox(width: 8),
              ],
            ),
            body: Column(
              children: [
                if (!state.toolsReady || state.installingTools)
                  _toolsBanner(scheme),
                if (state.updateNote != null) _updateBanner(scheme),
                if ((_freeBytes() ?? _lowSpace) < _lowSpace) _spaceBanner(scheme),
                if (state.section == AppSection.podcasts)
                  Expanded(child: PodcastsPage(app: state))
                else
                  ..._downloadsBody(scheme),
              ],
            ),
          );
        },
      ),
    );
  }

  List<Widget> _downloadsBody(ColorScheme scheme) {
    return [
      if (state.clipboardLink != null && _info == null && !_busy)
        _clipboardBanner(scheme, state.clipboardLink!),
      Padding(
        padding: const EdgeInsets.fromLTRB(16, 8, 16, 4),
        child: _inputBar(),
      ),
      if (_hasPlaylist)
        Padding(
          padding: const EdgeInsets.symmetric(horizontal: 16),
          child: CheckboxListTile(
            dense: true,
            contentPadding: EdgeInsets.zero,
            controlAffinity: ListTileControlAffinity.leading,
            value: _allowPlaylist,
            onChanged: (v) => setState(() => _allowPlaylist = v ?? true),
            title: const Text('Get the whole playlist, not just this video'),
          ),
        ),
      if (_error != null) _errorCard(scheme),
      if (_info != null)
        Padding(
          padding: const EdgeInsets.fromLTRB(16, 4, 16, 8),
          child: AnalysisCard(
            key: ValueKey(_info!.url + _info!.id),
            info: _info!,
            state: state,
            onClose: _closePanels,
            onDownloaded: () {
              setState(() => _info = null);
              _input.clear();
              _inputFocus.requestFocus();
            },
          ),
        ),
      if (_results != null)
        Padding(
          padding: const EdgeInsets.fromLTRB(16, 4, 16, 8),
          child: SearchResults(
            query: _resultsFor,
            results: _results!,
            onClose: () => setState(() => _results = null),
            onChoose: (r) => _analyze(r.url, playlist: false),
            onQuick: (r, key, label) async {
              await state.downloadLinks([r.url], key, label);
              if (mounted) {
                ScaffoldMessenger.of(
                  context,
                ).showSnackBar(SnackBar(content: Text('Added "${r.title}"')));
              }
            },
          ),
        ),
      _listHeader(scheme),
      const Divider(height: 1),
      Expanded(child: _downloadList()),
    ];
  }

  Widget _inputBar() {
    final links = _links;
    final (IconData icon, String label) = links.length > 1
        ? (Icons.playlist_add, 'Add ${links.length} links')
        : links.length == 1
        ? (Icons.travel_explore, 'Analyze')
        : (Icons.search, 'Search');
    return Row(
      children: [
        Expanded(
          child: TextField(
            controller: _input,
            focusNode: _inputFocus,
            autofocus: true,
            minLines: 1,
            maxLines: links.length > 1 ? 4 : 1,
            onSubmitted: (_) => _go(),
            textInputAction: TextInputAction.go,
            decoration: InputDecoration(
              hintText: 'Paste a link (or several), or type to search YouTube',
              prefixIcon: Icon(
                links.isEmpty && _text.isNotEmpty ? Icons.search : Icons.link,
              ),
              border: const OutlineInputBorder(),
              suffixIcon: Row(
                mainAxisSize: MainAxisSize.min,
                children: [
                  if (_text.isNotEmpty)
                    IconButton(
                      tooltip: 'Clear',
                      icon: const Icon(Icons.close),
                      onPressed: () {
                        _input.clear();
                        _inputFocus.requestFocus();
                      },
                    ),
                  IconButton(
                    tooltip: 'Paste and go',
                    icon: const Icon(Icons.content_paste_go),
                    onPressed: _paste,
                  ),
                ],
              ),
            ),
          ),
        ),
        const SizedBox(width: 12),
        SizedBox(
          height: 52,
          child: FilledButton.icon(
            onPressed: _busy || _text.isEmpty ? null : _go,
            icon: _busy
                ? const SizedBox(
                    width: 18,
                    height: 18,
                    child: CircularProgressIndicator(strokeWidth: 2),
                  )
                : Icon(icon),
            label: Text(
              _busy ? (links.isEmpty ? 'Searching…' : 'Reading…') : label,
            ),
          ),
        ),
      ],
    );
  }

  Widget _errorCard(ColorScheme scheme) {
    return Padding(
      padding: const EdgeInsets.symmetric(horizontal: 16, vertical: 4),
      child: Card(
        color: scheme.errorContainer,
        child: ListTile(
          leading: Icon(Icons.error_outline, color: scheme.onErrorContainer),
          title: SelectableText(
            _error!,
            style: TextStyle(color: scheme.onErrorContainer),
          ),
          trailing: Row(
            mainAxisSize: MainAxisSize.min,
            children: [
              if (_error!.contains('Settings'))
                TextButton(
                  onPressed: () => showDialog(
                    context: context,
                    builder: (_) => SettingsDialog(state: state),
                  ),
                  child: const Text('Open Settings'),
                ),
              IconButton(
                icon: const Icon(Icons.close),
                onPressed: () => setState(() => _error = null),
              ),
            ],
          ),
        ),
      ),
    );
  }

  Widget _clipboardBanner(ColorScheme scheme, String link) {
    return Material(
      color: scheme.primaryContainer,
      child: Padding(
        padding: const EdgeInsets.fromLTRB(16, 6, 8, 6),
        child: Row(
          children: [
            Icon(
              Icons.content_paste,
              color: scheme.onPrimaryContainer,
              size: 20,
            ),
            const SizedBox(width: 12),
            Expanded(
              child: Text(
                'Link copied: $link',
                maxLines: 1,
                overflow: TextOverflow.ellipsis,
                style: TextStyle(color: scheme.onPrimaryContainer),
              ),
            ),
            if (_looksLikePodcast(link))
              Padding(
                padding: const EdgeInsets.only(right: 8),
                child: TextButton(
                  onPressed: () {
                    state.dismissClipboardLink();
                    state.setSection(AppSection.podcasts);
                    showAddPodcastDialog(context, state.podcasts, initial: link);
                  },
                  child: const Text('Add as a podcast'),
                ),
              ),
            FilledButton.tonal(
              onPressed: () {
                _input.text = link;
                _analyze(link);
              },
              child: const Text('Analyze'),
            ),
            IconButton(
              tooltip: 'Dismiss',
              icon: const Icon(Icons.close),
              onPressed: state.dismissClipboardLink,
            ),
          ],
        ),
      ),
    );
  }

  Widget _updateBanner(ColorScheme scheme) {
    return Material(
      color: scheme.secondaryContainer,
      child: Padding(
        padding: const EdgeInsets.symmetric(horizontal: 16, vertical: 6),
        child: Row(
          children: [
            const SizedBox(
              width: 16,
              height: 16,
              child: CircularProgressIndicator(strokeWidth: 2),
            ),
            const SizedBox(width: 12),
            Text(
              state.updateNote!,
              style: TextStyle(color: scheme.onSecondaryContainer),
            ),
          ],
        ),
      ),
    );
  }

  /// Below this much free space on the download drive, a warning shows.
  static const _lowSpace = 2 * 1024 * 1024 * 1024;

  int? _freeBytes() {
    final free = core.freeSpace(path: state.settings.outputDir);
    return free?.toInt();
  }

  Widget _spaceBanner(ColorScheme scheme) {
    return Container(
      width: double.infinity,
      color: scheme.errorContainer,
      padding: const EdgeInsets.symmetric(horizontal: 20, vertical: 8),
      child: Row(
        children: [
          Icon(Icons.storage, color: scheme.onErrorContainer, size: 20),
          const SizedBox(width: 12),
          Expanded(
            child: Text(
              'Only ${formatBytes(_freeBytes() ?? 0)} free on the download drive. Downloads may fail: '
              'free some space, or choose another folder in Settings. Podcasts can keep only '
              'their latest downloads (on each show\'s page).',
              style: TextStyle(color: scheme.onErrorContainer),
            ),
          ),
          TextButton(
            onPressed: () => state.open(state.settings.outputDir),
            child: const Text('Open folder'),
          ),
        ],
      ),
    );
  }

  Widget _toolsBanner(ColorScheme scheme) {
    final p = state.toolProgress;
    String text;
    double? value;
    if (state.toolsError != null && !state.installingTools) {
      text = 'Could not install download tools: ${state.toolsError}';
    } else if (p == null) {
      text = 'Preparing download tools (first run only)…';
    } else {
      final total = p.total;
      value = total > 0 ? p.downloaded / total : null;
      text = switch (p.stage) {
        'download' =>
          'Downloading ${p.tool} ${formatBytes(p.downloaded)}${total > 0 ? ' / ${formatBytes(total)}' : ''}',
        'verify' => 'Verifying ${p.tool}…',
        'extract' => 'Unpacking ${p.tool}…',
        'error' => 'Failed to install ${p.tool}: ${p.message ?? ''}',
        _ => 'Installed ${p.tool}',
      };
    }
    return Material(
      color: scheme.secondaryContainer,
      child: Padding(
        padding: const EdgeInsets.fromLTRB(16, 10, 16, 10),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            Row(
              children: [
                Icon(
                  Icons.build_circle_outlined,
                  color: scheme.onSecondaryContainer,
                ),
                const SizedBox(width: 12),
                Expanded(
                  child: Text(
                    text,
                    style: TextStyle(color: scheme.onSecondaryContainer),
                  ),
                ),
                if (!state.installingTools)
                  TextButton(
                    onPressed: () => state.installTools(),
                    child: const Text('Retry'),
                  ),
              ],
            ),
            if (state.installingTools) ...[
              const SizedBox(height: 8),
              LinearProgressIndicator(value: value),
            ],
          ],
        ),
      ),
    );
  }

  Widget _listHeader(ColorScheme scheme) {
    if (state.downloads.isEmpty) return const SizedBox.shrink();
    String label(DownloadFilter f, String name) {
      final n = state.count(f);
      return n > 0 ? '$name ($n)' : name;
    }

    return Padding(
      padding: const EdgeInsets.fromLTRB(16, 6, 16, 6),
      child: Row(
        children: [
          Expanded(
            child: SingleChildScrollView(
              scrollDirection: Axis.horizontal,
              child: Row(
                children: [
                  for (final (f, name) in const [
                    (DownloadFilter.all, 'All'),
                    (DownloadFilter.active, 'In progress'),
                    (DownloadFilter.completed, 'Done'),
                    (DownloadFilter.failed, 'Failed'),
                  ])
                    Padding(
                      padding: const EdgeInsets.only(right: 6),
                      child: FilterChip(
                        visualDensity: VisualDensity.compact,
                        label: Text(label(f, name)),
                        selected: state.filter == f,
                        showCheckmark: false,
                        onSelected: (_) => state.setFilter(f),
                      ),
                    ),
                ],
              ),
            ),
          ),
          SizedBox(
            width: 220,
            height: 36,
            child: TextField(
              controller: _listSearch,
              onChanged: state.setQuery,
              decoration: InputDecoration(
                hintText: 'Find in downloads',
                prefixIcon: const Icon(Icons.search, size: 18),
                isDense: true,
                contentPadding: const EdgeInsets.symmetric(vertical: 8),
                border: const OutlineInputBorder(),
                suffixIcon: _listSearch.text.isEmpty
                    ? null
                    : IconButton(
                        iconSize: 16,
                        icon: const Icon(Icons.close),
                        onPressed: () {
                          _listSearch.clear();
                          state.setQuery('');
                        },
                      ),
              ),
            ),
          ),
          const SizedBox(width: 8),
          if (state.downloads.any(
            (d) =>
                d.status == DownloadStatus.completed ||
                d.status == DownloadStatus.failed ||
                d.status == DownloadStatus.cancelled,
          ))
            TextButton.icon(
              onPressed: state.clearFinished,
              icon: const Icon(Icons.clear_all),
              label: const Text('Clear finished'),
            ),
        ],
      ),
    );
  }

  Widget _downloadList() {
    final items = state.visibleDownloads;
    if (items.isEmpty) {
      final empty = state.downloads.isEmpty;
      return Center(
        child: Column(
          mainAxisSize: MainAxisSize.min,
          children: [
            Icon(
              empty
                  ? Icons.download_for_offline_outlined
                  : Icons.filter_alt_off_outlined,
              size: 64,
              color: Theme.of(context).colorScheme.outline,
            ),
            const SizedBox(height: 12),
            Text(
              empty
                  ? 'Paste a link above, or type a few words to search YouTube.'
                  : 'Nothing here with this filter.',
            ),
            if (empty) ...[
              const SizedBox(height: 6),
              Text(
                'Tip: copy a link anywhere and Reelstow offers to grab it.',
                style: Theme.of(context).textTheme.bodySmall,
              ),
            ],
          ],
        ),
      );
    }
    return ListView.separated(
      controller: _scroll,
      padding: const EdgeInsets.symmetric(vertical: 8),
      itemCount: items.length,
      separatorBuilder: (_, _) => const SizedBox(height: 2),
      itemBuilder: (_, i) => DownloadTile(
        key: ValueKey(items[i].id),
        item: items[i],
        state: state,
        highlighted: state.focusRequest.value == items[i].id,
      ),
    );
  }
}

/// Pick one quality for several pasted links.
class _BatchDialog extends StatefulWidget {
  const _BatchDialog({required this.links, required this.lastKey});

  final List<String> links;
  final String lastKey;

  @override
  State<_BatchDialog> createState() => _BatchDialogState();
}

class _BatchDialogState extends State<_BatchDialog> {
  late (String, String) _preset =
      quickPresets.where((p) => p.$1 == widget.lastKey).firstOrNull ??
      quickPresets.first;

  @override
  Widget build(BuildContext context) {
    return AlertDialog(
      title: Text('Download ${widget.links.length} links'),
      content: SizedBox(
        width: 560,
        child: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            ConstrainedBox(
              constraints: const BoxConstraints(maxHeight: 200),
              child: ListView(
                shrinkWrap: true,
                children: [
                  for (final l in widget.links)
                    Padding(
                      padding: const EdgeInsets.symmetric(vertical: 2),
                      child: Text(
                        l,
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis,
                        style: Theme.of(context).textTheme.bodySmall,
                      ),
                    ),
                ],
              ),
            ),
            const SizedBox(height: 16),
            Wrap(
              spacing: 8,
              runSpacing: 8,
              children: [
                for (final p in quickPresets)
                  ChoiceChip(
                    label: Text(p.$2),
                    selected: _preset.$1 == p.$1,
                    onSelected: (_) => setState(() => _preset = p),
                  ),
              ],
            ),
            const SizedBox(height: 12),
            Text(
              'Each link downloads as a single video. Titles appear once they start.',
              style: Theme.of(context).textTheme.bodySmall,
            ),
          ],
        ),
      ),
      actions: [
        TextButton(
          onPressed: () => Navigator.pop(context),
          child: const Text('Cancel'),
        ),
        FilledButton.icon(
          onPressed: () => Navigator.pop(context, _preset),
          icon: const Icon(Icons.download),
          label: const Text('Download all'),
        ),
      ],
    );
  }
}

/// Apple Podcasts pages and feed addresses can be subscribed to.
bool _looksLikePodcast(String link) {
  final l = link.toLowerCase();
  return l.contains('podcasts.apple.com') ||
      l.endsWith('.rss') ||
      l.endsWith('.xml') ||
      l.contains('/feed') ||
      l.contains('/rss') ||
      l.contains('feeds.');
}
