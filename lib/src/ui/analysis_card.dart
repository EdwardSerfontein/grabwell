import 'package:material_ui/material_ui.dart';

import '../app_state.dart';
import '../format.dart';
import '../rust/api/types.dart';
import 'playlist_picker.dart';

/// Shows an analysed link: picture, title, quality choices, options and Download.
class AnalysisCard extends StatefulWidget {
  const AnalysisCard({
    super.key,
    required this.info,
    required this.state,
    required this.onDownloaded,
    required this.onClose,
  });

  final MediaInfo info;
  final AppState state;
  final VoidCallback onDownloaded;
  final VoidCallback onClose;

  @override
  State<AnalysisCard> createState() => _AnalysisCardState();
}

class _AnalysisCardState extends State<AnalysisCard> {
  QualityPreset? _preset;
  String _subtitle = '';
  bool _sponsors = false;
  bool _showOptions = false;
  final _start = TextEditingController();
  final _end = TextEditingController();
  String? _clipError;

  /// Selected playlist positions (1-based); null = all.
  Set<int>? _picked;
  bool _busy = false;

  MediaInfo get info => widget.info;
  AppState get state => widget.state;
  bool get _isYouTube => info.extractor.toLowerCase().contains('youtube');
  bool get _isVideo => _preset?.kind == PresetKind.video;
  bool get _canClip => !info.isPlaylist && !info.isLive;

  @override
  void initState() {
    super.initState();
    final presets = info.presets;
    _preset = presets.where((p) => p.key == state.settings.lastPresetKey).firstOrNull ??
        presets.firstOrNull;
    _sponsors = state.settings.removeSponsors && _isYouTube;
    _subtitle = _matchLanguage(state.settings.subtitleLang);
    _showOptions = _subtitle.isNotEmpty || _sponsors;
  }

  /// The video's subtitle language that best matches a preferred code ("en" ~ "en-US").
  String _matchLanguage(String preferred) {
    if (preferred.isEmpty) return '';
    final langs = info.subtitleLangs;
    if (langs.contains(preferred)) return preferred;
    final base = preferred.split('-').first.toLowerCase();
    return langs.where((l) => l.split('-').first.toLowerCase() == base).firstOrNull ?? '';
  }

  @override
  void dispose() {
    _start.dispose();
    _end.dispose();
    super.dispose();
  }

  String _playlistItems() {
    final picked = _picked;
    if (picked == null || picked.length == info.entries.length) return '';
    final sorted = picked.toList()..sort();
    final parts = <String>[];
    var i = 0;
    while (i < sorted.length) {
      var j = i;
      while (j + 1 < sorted.length && sorted[j + 1] == sorted[j] + 1) {
        j++;
      }
      parts.add(i == j ? '${sorted[i]}' : '${sorted[i]}-${sorted[j]}');
      i = j + 1;
    }
    return parts.join(',');
  }

  Future<void> _download() async {
    final preset = _preset;
    if (preset == null || _busy) return;
    double? start, end;
    if (_canClip) {
      start = parseClock(_start.text);
      end = parseClock(_end.text);
      String? err;
      if (_start.text.trim().isNotEmpty && start == null) {
        err = 'Start time not understood. Use minutes:seconds, like 1:30.';
      } else if (_end.text.trim().isNotEmpty && end == null) {
        err = 'End time not understood. Use minutes:seconds, like 2:45.';
      } else if (start != null && end != null && end <= start) {
        err = 'The end must come after the start.';
      } else if (info.durationSecs != null && start != null && start >= info.durationSecs!) {
        err = 'The start is past the end of the video (${formatDuration(info.durationSecs)}).';
      }
      setState(() => _clipError = err);
      if (err != null) return;
      if (start == 0 && end == null) start = null;
    }
    if (_picked != null && _picked!.isEmpty) return;
    setState(() => _busy = true);
    await state.download(
      info,
      preset,
      DownloadOptions(
        subtitleLang: _isVideo ? _subtitle : '',
        sectionStart: start,
        sectionEnd: end,
        removeSponsors: _sponsors && _isYouTube,
        playlistItems: info.isPlaylist ? _playlistItems() : '',
        episodeId: 0,
      ),
    );
    widget.onDownloaded();
  }

  Future<void> _pickVideos() async {
    final result = await showDialog<Set<int>>(
      context: context,
      builder: (_) => PlaylistPicker(
        entries: info.entries,
        initial: _picked ?? {for (final e in info.entries) e.index},
      ),
    );
    if (result != null) {
      setState(() => _picked = result.length == info.entries.length ? null : result);
    }
  }

  @override
  Widget build(BuildContext context) {
    final scheme = Theme.of(context).colorScheme;
    final text = Theme.of(context).textTheme;
    final meta = [
      if (info.uploader != null) info.uploader!,
      if (info.isPlaylist) '${info.entryCount} videos',
      if (!info.isPlaylist && info.durationSecs != null) formatDuration(info.durationSecs),
      if (info.isLive) 'LIVE',
      if (info.extractor.isNotEmpty) info.extractor,
    ].join(' · ');
    final videoPresets = info.presets.where((p) => p.kind == PresetKind.video);
    final audioPresets = info.presets.where((p) => p.kind == PresetKind.audio);

    return Card(
      clipBehavior: Clip.antiAlias,
      child: Padding(
        padding: const EdgeInsets.all(12),
        child: Row(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            _thumbnail(scheme),
            const SizedBox(width: 16),
            Expanded(
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Row(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Expanded(
                        child: Text(info.title,
                            maxLines: 2,
                            overflow: TextOverflow.ellipsis,
                            style: text.titleMedium),
                      ),
                      IconButton(
                        tooltip: 'Close',
                        visualDensity: VisualDensity.compact,
                        icon: const Icon(Icons.close),
                        onPressed: widget.onClose,
                      ),
                    ],
                  ),
                  Text(meta, style: text.bodySmall),
                  const SizedBox(height: 10),
                  if (videoPresets.isNotEmpty) _presetRow('Video', videoPresets),
                  if (audioPresets.isNotEmpty) ...[
                    const SizedBox(height: 6),
                    _presetRow('Audio', audioPresets),
                  ],
                  if (info.isPlaylist && info.entries.isNotEmpty) ...[
                    const SizedBox(height: 8),
                    OutlinedButton.icon(
                      onPressed: _pickVideos,
                      icon: const Icon(Icons.checklist),
                      label: Text(_picked == null
                          ? 'All ${info.entries.length} videos · Choose…'
                          : '${_picked!.length} of ${info.entries.length} videos · Change…'),
                    ),
                  ],
                  _options(scheme, text),
                  const SizedBox(height: 8),
                  Row(
                    children: [
                      const Icon(Icons.folder_outlined, size: 18),
                      const SizedBox(width: 6),
                      Expanded(
                        child: Text(state.settings.outputDir,
                            overflow: TextOverflow.ellipsis, style: text.bodySmall),
                      ),
                      TextButton(
                          onPressed: state.chooseOutputDir, child: const Text('Change')),
                      const SizedBox(width: 8),
                      FilledButton.icon(
                        onPressed: _preset == null || _busy || (_picked?.isEmpty ?? false)
                            ? null
                            : _download,
                        icon: const Icon(Icons.download),
                        label: Text(_downloadLabel()),
                      ),
                    ],
                  ),
                ],
              ),
            ),
          ],
        ),
      ),
    );
  }

  String _downloadLabel() {
    if (info.isPlaylist) {
      final n = _picked?.length ?? info.entries.length;
      return n > 0 ? 'Download $n' : 'Download';
    }
    return 'Download';
  }

  Widget _thumbnail(ColorScheme scheme) {
    final placeholder = Container(
        color: scheme.surfaceContainerHighest,
        child: const Icon(Icons.movie_outlined, size: 40));
    return ClipRRect(
      borderRadius: BorderRadius.circular(8),
      child: SizedBox(
        width: 200,
        height: 112,
        child: info.thumbnail == null
            ? placeholder
            : Image.network(info.thumbnail!,
                fit: BoxFit.cover, errorBuilder: (_, _, _) => placeholder),
      ),
    );
  }

  Widget _presetRow(String label, Iterable<QualityPreset> presets) {
    return Row(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        SizedBox(
          width: 48,
          child: Padding(
            padding: const EdgeInsets.only(top: 8),
            child: Text(label, style: Theme.of(context).textTheme.labelMedium),
          ),
        ),
        Expanded(
          child: Wrap(
            spacing: 6,
            runSpacing: 6,
            children: [
              for (final p in presets)
                ChoiceChip(
                  visualDensity: VisualDensity.compact,
                  label: Text(p.approxBytes != null
                      ? '${p.label} · ~${formatBytes(p.approxBytes!)}'
                      : p.label),
                  selected: _preset?.key == p.key,
                  onSelected: (_) => setState(() => _preset = p),
                ),
            ],
          ),
        ),
      ],
    );
  }

  Widget _options(ColorScheme scheme, TextTheme text) {
    final hasSubs = _isVideo && info.subtitleLangs.isNotEmpty;
    if (!hasSubs && !_canClip && !_isYouTube) return const SizedBox.shrink();
    final summary = [
      if (hasSubs && _subtitle.isNotEmpty) '${languageName(_subtitle)} subtitles',
      if (_start.text.trim().isNotEmpty || _end.text.trim().isNotEmpty) 'clip',
      if (_sponsors && _isYouTube) 'skip sponsors',
    ];
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        const SizedBox(height: 4),
        TextButton.icon(
          style: TextButton.styleFrom(padding: const EdgeInsets.symmetric(horizontal: 4)),
          onPressed: () => setState(() => _showOptions = !_showOptions),
          icon: Icon(_showOptions ? Icons.expand_less : Icons.tune, size: 18),
          label: Text(_showOptions
              ? 'Hide options'
              : summary.isEmpty
                  ? 'Options: subtitles, clip, sponsors'
                  : 'Options: ${summary.join(', ')}'),
        ),
        if (_showOptions)
          Padding(
            padding: const EdgeInsets.only(left: 4, top: 4),
            child: Wrap(
              spacing: 16,
              runSpacing: 10,
              crossAxisAlignment: WrapCrossAlignment.center,
              children: [
                if (hasSubs)
                  SizedBox(
                    width: 230,
                    child: DropdownButtonFormField<String>(
                      initialValue: _subtitle,
                      isDense: true,
                      decoration: const InputDecoration(
                          labelText: 'Subtitles', border: OutlineInputBorder(), isDense: true),
                      items: [
                        const DropdownMenuItem(value: '', child: Text('None')),
                        for (final l in info.subtitleLangs)
                          DropdownMenuItem(value: l, child: Text(languageName(l))),
                      ],
                      onChanged: (v) => setState(() => _subtitle = v ?? ''),
                    ),
                  ),
                if (_canClip) ...[
                  SizedBox(
                    width: 110,
                    child: TextField(
                      controller: _start,
                      onChanged: (_) => setState(() => _clipError = null),
                      decoration: const InputDecoration(
                          labelText: 'Clip from',
                          hintText: '0:00',
                          border: OutlineInputBorder(),
                          isDense: true),
                    ),
                  ),
                  SizedBox(
                    width: 110,
                    child: TextField(
                      controller: _end,
                      onChanged: (_) => setState(() => _clipError = null),
                      decoration: InputDecoration(
                          labelText: 'to',
                          hintText: info.durationSecs != null
                              ? formatDuration(info.durationSecs)
                              : 'end',
                          border: const OutlineInputBorder(),
                          isDense: true),
                    ),
                  ),
                ],
                if (_isYouTube)
                  Tooltip(
                    message:
                        'Cuts sponsor messages, self-promotion and "like and subscribe" reminders,\n'
                        'using segments marked by SponsorBlock users.',
                    child: Row(
                      mainAxisSize: MainAxisSize.min,
                      children: [
                        Checkbox(
                            value: _sponsors,
                            onChanged: (v) => setState(() => _sponsors = v ?? false)),
                        const Text('Skip sponsor segments'),
                      ],
                    ),
                  ),
              ],
            ),
          ),
        if (_clipError != null)
          Padding(
            padding: const EdgeInsets.only(top: 6, left: 4),
            child: Text(_clipError!, style: TextStyle(color: scheme.error)),
          ),
      ],
    );
  }
}
