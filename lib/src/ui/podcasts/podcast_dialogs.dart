import 'dart:io';

import 'package:material_ui/material_ui.dart';
import 'package:flutter/services.dart';

import '../../app_state.dart';
import '../../format.dart';
import '../../podcast_state.dart';
import '../../rust/api/app.dart' as core;
import '../../rust/api/types.dart';
import 'podcast_widgets.dart';

/// Search the directory or paste an address, then subscribe. Returns the new show.
Future<PodcastShow?> showAddPodcastDialog(BuildContext context, PodcastState state, {String? initial}) =>
    showDialog<PodcastShow>(
      context: context,
      builder: (_) => _AddPodcastDialog(state: state, initial: initial),
    );

class _AddPodcastDialog extends StatefulWidget {
  const _AddPodcastDialog({required this.state, this.initial});

  final PodcastState state;
  final String? initial;

  @override
  State<_AddPodcastDialog> createState() => _AddPodcastDialogState();
}

class _AddPodcastDialogState extends State<_AddPodcastDialog> {
  late final _input = TextEditingController(text: widget.initial ?? '');
  bool _busy = false;
  String? _error;
  List<PodcastFound>? _found;
  String? _subscribing;

  @override
  void initState() {
    super.initState();
    if ((widget.initial ?? '').isNotEmpty) _find();
  }

  @override
  void dispose() {
    _input.dispose();
    super.dispose();
  }

  Future<void> _find() async {
    final q = _input.text.trim();
    if (q.isEmpty || _busy) return;
    setState(() {
      _busy = true;
      _error = null;
    });
    try {
      final f = await widget.state.find(q);
      setState(() {
        _found = f;
        if (f.isEmpty) _error = 'No podcasts found. Try other words, or paste the podcast\'s feed address.';
      });
    } catch (e) {
      setState(() => _error = cleanError(e));
    } finally {
      if (mounted) setState(() => _busy = false);
    }
  }

  Future<void> _subscribe(PodcastFound f) async {
    if (f.subscribedId != null) {
      widget.state.openShow(f.subscribedId!);
      Navigator.pop(context);
      return;
    }
    setState(() {
      _subscribing = f.feedUrl;
      _error = null;
    });
    try {
      final show = await widget.state.subscribe(f.feedUrl);
      if (mounted) Navigator.pop(context, show);
    } catch (e) {
      setState(() => _error = '${f.title}: ${cleanError(e)}');
    } finally {
      if (mounted) setState(() => _subscribing = null);
    }
  }

  @override
  Widget build(BuildContext context) {
    final text = Theme.of(context).textTheme;
    final scheme = Theme.of(context).colorScheme;
    return AlertDialog(
      title: const Text('Add a podcast'),
      content: SizedBox(
        width: 620,
        height: 460,
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            TextField(
              controller: _input,
              autofocus: true,
              onSubmitted: (_) => _find(),
              decoration: InputDecoration(
                labelText: 'Podcast name, or its address',
                hintText: 'e.g. "history", https://example.com/feed.xml or a YouTube channel',
                border: const OutlineInputBorder(),
                prefixIcon: const Icon(Icons.search),
                suffixIcon: Padding(
                  padding: const EdgeInsets.all(6),
                  child: FilledButton(
                    onPressed: _busy ? null : _find,
                    child: _busy
                        ? const SizedBox(
                            width: 16,
                            height: 16,
                            child: CircularProgressIndicator(strokeWidth: 2),
                          )
                        : const Text('Find'),
                  ),
                ),
              ),
            ),
            const SizedBox(height: 6),
            Text(
              'Searches the Apple Podcasts directory. A feed (RSS) address, an Apple Podcasts '
              'link or a podcast\'s website works too, and so does a YouTube channel or playlist '
              'link: its new videos are then saved as sound.',
              style: text.bodySmall,
            ),
            if (_error != null) ...[
              const SizedBox(height: 10),
              Text(_error!, style: TextStyle(color: scheme.error)),
            ],
            const SizedBox(height: 8),
            Expanded(
              child: _found == null
                  ? Center(child: Icon(Icons.podcasts, size: 72, color: scheme.outlineVariant))
                  : ListView.separated(
                      itemCount: _found!.length,
                      separatorBuilder: (_, _) => const Divider(height: 1),
                      itemBuilder: (_, i) {
                        final f = _found![i];
                        final busy = _subscribing == f.feedUrl;
                        return ListTile(
                          contentPadding: const EdgeInsets.symmetric(horizontal: 4, vertical: 2),
                          leading: Artwork(url: f.imageUrl, size: 52),
                          title: Text(f.title, maxLines: 1, overflow: TextOverflow.ellipsis),
                          subtitle: Text(
                            [
                              f.author,
                              f.genre,
                              if (f.episodeCount > 0) '${f.episodeCount} episodes',
                            ].where((s) => s.isNotEmpty).join(' · '),
                            maxLines: 1,
                            overflow: TextOverflow.ellipsis,
                          ),
                          trailing: f.subscribedId != null
                              ? OutlinedButton.icon(
                                  onPressed: () => _subscribe(f),
                                  icon: const Icon(Icons.check, size: 18),
                                  label: const Text('Subscribed'),
                                )
                              : FilledButton.tonalIcon(
                                  onPressed: _subscribing != null ? null : () => _subscribe(f),
                                  icon: busy
                                      ? const SizedBox(
                                          width: 16,
                                          height: 16,
                                          child: CircularProgressIndicator(strokeWidth: 2),
                                        )
                                      : const Icon(Icons.add, size: 18),
                                  label: const Text('Subscribe'),
                                ),
                        );
                      },
                    ),
            ),
          ],
        ),
      ),
      actions: [TextButton(onPressed: () => Navigator.pop(context), child: const Text('Close'))],
    );
  }
}

/// Unsubscribe, optionally deleting the downloaded episodes.
Future<void> confirmUnsubscribe(BuildContext context, PodcastState state, PodcastShow show) async {
  var delete = false;
  final ok = await showDialog<bool>(
    context: context,
    builder: (context) => StatefulBuilder(
      builder: (context, setState) => AlertDialog(
        title: Text('Unsubscribe from ${show.title}?'),
        content: SizedBox(
          width: 460,
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              const Text('New episodes won\'t be downloaded any more.'),
              if (show.downloaded > 0)
                CheckboxListTile(
                  contentPadding: EdgeInsets.zero,
                  controlAffinity: ListTileControlAffinity.leading,
                  value: delete,
                  onChanged: (v) => setState(() => delete = v ?? false),
                  title: Text(
                    'Also delete its ${show.downloaded} downloaded '
                    '${show.downloaded == 1 ? 'episode' : 'episodes'}',
                  ),
                  subtitle: const Text('Otherwise they stay in the folder.'),
                ),
            ],
          ),
        ),
        actions: [
          TextButton(onPressed: () => Navigator.pop(context, false), child: const Text('Cancel')),
          FilledButton(onPressed: () => Navigator.pop(context, true), child: const Text('Unsubscribe')),
        ],
      ),
    ),
  );
  if (ok == true) await state.unsubscribe(show, deleteFiles: delete);
}

/// The one-time transcriber download. Returns true when it is ready.
Future<bool> ensureTranscriber(BuildContext context, PodcastState state) async {
  if (state.transcriber?.installed ?? false) return true;
  final ok = await showDialog<bool>(
    context: context,
    barrierDismissible: false,
    builder: (_) => _TranscriberDialog(state: state),
  );
  return ok == true;
}

class _TranscriberDialog extends StatelessWidget {
  const _TranscriberDialog({required this.state});

  final PodcastState state;

  @override
  Widget build(BuildContext context) {
    return ListenableBuilder(
      listenable: state,
      builder: (context, _) {
        final p = state.transcriberProgress;
        final size = state.transcriber?.downloadBytes ?? 0;
        final ready = state.transcriber?.installed ?? false;
        return AlertDialog(
          title: const Text('Transcribe episodes'),
          content: SizedBox(
            width: 480,
            child: Column(
              mainAxisSize: MainAxisSize.min,
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                const Text(
                  'Reelstow writes down what is said in an episode, so you can read it and search '
                  'it. It all happens on this computer (with whisper.cpp): the audio is not sent '
                  'anywhere.',
                ),
                const SizedBox(height: 10),
                Text(
                  'It needs a one-time download of ${formatBytes(size)}. A one-hour episode takes '
                  'roughly 15–30 minutes, in the background. Transcripts may contain mistakes.',
                ),
                const SizedBox(height: 16),
                if (state.installingTranscriber) ...[
                  Text(switch (p?.stage) {
                    'download' =>
                      'Downloading the ${p!.tool}: ${formatBytes(p.downloaded)}'
                          '${p.total > 0 ? ' of ${formatBytes(p.total)}' : ''}',
                    'verify' => 'Checking the ${p!.tool}…',
                    'extract' => 'Unpacking…',
                    _ => 'Starting…',
                  }),
                  const SizedBox(height: 8),
                  LinearProgressIndicator(value: p != null && p.total > 0 ? p.downloaded / p.total : null),
                ],
                if (state.transcriberError != null)
                  Text(
                    'Could not install it: ${state.transcriberError}',
                    style: TextStyle(color: Theme.of(context).colorScheme.error),
                  ),
                if (ready) const Text('Ready.'),
              ],
            ),
          ),
          actions: [
            TextButton(
              onPressed: state.installingTranscriber ? null : () => Navigator.pop(context, ready),
              child: Text(ready ? 'Close' : 'Not now'),
            ),
            if (!ready)
              FilledButton.icon(
                onPressed: state.installingTranscriber
                    ? null
                    : () async {
                        final err = await state.installTranscriber();
                        if (err == null && context.mounted) Navigator.pop(context, true);
                      },
                icon: const Icon(Icons.download),
                label: const Text('Download and continue'),
              ),
          ],
        );
      },
    );
  }
}

/// An episode's show notes.
Future<void> showNotesDialog(BuildContext context, PodcastEpisode e) => showDialog(
  context: context,
  builder: (context) => AlertDialog(
    title: Text(e.title),
    content: SizedBox(
      width: 620,
      child: SingleChildScrollView(
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Text(episodeMeta(e, withShow: true), style: Theme.of(context).textTheme.bodySmall),
            const SizedBox(height: 12),
            SelectableText(e.description.isEmpty ? 'No notes for this episode.' : e.description),
          ],
        ),
      ),
    ),
    actions: [
      if (e.link.isNotEmpty)
        TextButton.icon(
          onPressed: () => core.openUrl(url: e.link),
          icon: const Icon(Icons.open_in_new, size: 18),
          label: const Text('Episode page'),
        ),
      TextButton(onPressed: () => Navigator.pop(context), child: const Text('Close')),
    ],
  ),
);

/// The transcript of an episode, searchable, starting at `atMs` when given.
Future<void> showTranscript(
  BuildContext context,
  AppState app,
  PodcastEpisode e, {
  int? atMs,
  String? find,
}) => showDialog(
  context: context,
  builder: (_) => _TranscriptDialog(app: app, episode: e, atMs: atMs, find: find),
);

class _TranscriptDialog extends StatefulWidget {
  const _TranscriptDialog({required this.app, required this.episode, this.atMs, this.find});

  final AppState app;
  final PodcastEpisode episode;
  final int? atMs;
  final String? find;

  @override
  State<_TranscriptDialog> createState() => _TranscriptDialogState();
}

class _TranscriptDialogState extends State<_TranscriptDialog> {
  List<TranscriptLine>? _lines;
  String? _error;
  late final _search = TextEditingController(text: widget.find ?? '');
  final _target = GlobalKey();
  final _scroll = ScrollController();

  @override
  void initState() {
    super.initState();
    widget.app.podcasts.transcript(widget.episode).then((l) {
      if (!mounted) return;
      setState(() => _lines = l);
      if (widget.atMs != null) {
        WidgetsBinding.instance.addPostFrameCallback((_) {
          final c = _target.currentContext;
          if (c != null) Scrollable.ensureVisible(c, alignment: 0.3);
        });
      }
    }, onError: (Object e) => setState(() => _error = cleanError(e)));
    _search.addListener(() => setState(() {}));
  }

  @override
  void dispose() {
    _search.dispose();
    _scroll.dispose();
    super.dispose();
  }

  String get _textPath {
    final f = widget.episode.filePath ?? '';
    final dot = f.lastIndexOf('.');
    return '${dot > 0 ? f.substring(0, dot) : f} (transcript).txt';
  }

  @override
  Widget build(BuildContext context) {
    final scheme = Theme.of(context).colorScheme;
    final text = Theme.of(context).textTheme;
    final lines = _lines;
    final q = _search.text.trim().toLowerCase();
    final targetIndex = widget.atMs == null || lines == null
        ? -1
        : lines.indexWhere((l) => l.startMs >= widget.atMs!);
    final matches = q.isEmpty || lines == null
        ? 0
        : lines.where((l) => l.text.toLowerCase().contains(q)).length;
    return AlertDialog(
      titlePadding: const EdgeInsets.fromLTRB(24, 20, 16, 0),
      title: Row(
        children: [
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(widget.episode.title, maxLines: 2, overflow: TextOverflow.ellipsis),
                Text('Transcript · ${widget.episode.showTitle}', style: text.bodySmall),
              ],
            ),
          ),
          IconButton(
            tooltip: 'Close',
            onPressed: () => Navigator.pop(context),
            icon: const Icon(Icons.close),
          ),
        ],
      ),
      content: SizedBox(
        width: 720,
        height: 560,
        child: Column(
          children: [
            TextField(
              controller: _search,
              decoration: InputDecoration(
                isDense: true,
                hintText: 'Find in the transcript',
                prefixIcon: const Icon(Icons.search, size: 20),
                border: const OutlineInputBorder(),
                suffixText: q.isEmpty ? null : '$matches found',
              ),
            ),
            const SizedBox(height: 10),
            Expanded(
              child: _error != null
                  ? Center(child: Text(_error!))
                  : lines == null
                  ? const Center(child: CircularProgressIndicator())
                  : lines.isEmpty
                  ? const Center(child: Text('No transcript yet.'))
                  : SingleChildScrollView(
                      controller: _scroll,
                      child: SelectionArea(
                        child: Column(
                          crossAxisAlignment: CrossAxisAlignment.start,
                          children: [
                            for (var i = 0; i < lines.length; i++)
                              if (q.isEmpty || lines[i].text.toLowerCase().contains(q))
                                Container(
                                  key: i == targetIndex ? _target : null,
                                  color: i == targetIndex
                                      ? scheme.tertiaryContainer.withValues(alpha: 0.6)
                                      : null,
                                  padding: const EdgeInsets.symmetric(vertical: 3, horizontal: 4),
                                  child: Row(
                                    crossAxisAlignment: CrossAxisAlignment.start,
                                    children: [
                                      SizedBox(
                                        width: 64,
                                        child: Text(
                                          formatAt(lines[i].startMs),
                                          style: text.bodySmall?.copyWith(
                                            color: scheme.primary,
                                            fontFeatures: const [FontFeature.tabularFigures()],
                                          ),
                                        ),
                                      ),
                                      Expanded(
                                        child: q.isEmpty
                                            ? Text(lines[i].text)
                                            : snippetText(context, _mark(lines[i].text, q), maxLines: 20),
                                      ),
                                    ],
                                  ),
                                ),
                          ],
                        ),
                      ),
                    ),
            ),
          ],
        ),
      ),
      actions: [
        Text('Made on this computer; it may contain mistakes.', style: text.bodySmall),
        const SizedBox(width: 12),
        if (lines != null && lines.isNotEmpty)
          TextButton.icon(
            onPressed: () {
              Clipboard.setData(ClipboardData(text: lines.map((l) => l.text).join('\n')));
              ScaffoldMessenger.of(context).showSnackBar(const SnackBar(content: Text('Transcript copied')));
            },
            icon: const Icon(Icons.copy, size: 18),
            label: const Text('Copy'),
          ),
        if (File(_textPath).existsSync())
          TextButton.icon(
            onPressed: () => widget.app.open(_textPath),
            icon: const Icon(Icons.description_outlined, size: 18),
            label: const Text('Open as text'),
          ),
      ],
    );
  }

  /// Wrap each case-insensitive occurrence of q in [ ].
  String _mark(String s, String q) {
    final lower = s.toLowerCase();
    final b = StringBuffer();
    var i = 0;
    while (true) {
      final j = lower.indexOf(q, i);
      if (j < 0) break;
      b
        ..write(s.substring(i, j).replaceAll('[', '(').replaceAll(']', ')'))
        ..write('[${s.substring(j, j + q.length)}]');
      i = j + q.length;
    }
    b.write(s.substring(i).replaceAll('[', '(').replaceAll(']', ')'));
    return b.toString();
  }
}
