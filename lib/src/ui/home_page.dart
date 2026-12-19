import 'package:material_ui/material_ui.dart';
import 'package:flutter/services.dart';

import '../app_state.dart';
import '../format.dart';
import '../rust/api/types.dart';
import 'download_tile.dart';
import 'settings_dialog.dart';

class HomePage extends StatefulWidget {
  const HomePage({super.key, required this.state});

  final AppState state;

  @override
  State<HomePage> createState() => _HomePageState();
}

class _HomePageState extends State<HomePage> {
  final _url = TextEditingController();
  final _urlFocus = FocusNode();
  bool _analyzing = false;
  bool _allowPlaylist = true;
  String? _error;
  MediaInfo? _info;
  QualityPreset? _preset;

  AppState get state => widget.state;

  bool get _urlHasPlaylist =>
      _url.text.contains('list=') || _url.text.contains('/playlist');

  @override
  void initState() {
    super.initState();
    _url.addListener(() => setState(() {}));
  }

  @override
  void dispose() {
    _url.dispose();
    _urlFocus.dispose();
    super.dispose();
  }

  Future<void> _paste() async {
    final data = await Clipboard.getData(Clipboard.kTextPlain);
    final text = data?.text?.trim();
    if (text == null || text.isEmpty) return;
    _url.text = text;
    _analyze();
  }

  Future<void> _analyze() async {
    final url = _url.text.trim();
    if (url.isEmpty || _analyzing) return;
    if (!state.toolsReady) {
      setState(() => _error = 'Still setting up download tools — try again in a moment.');
      return;
    }
    setState(() {
      _analyzing = true;
      _error = null;
      _info = null;
      _preset = null;
    });
    try {
      final info = await state.analyze(url,
          allowPlaylist: _urlHasPlaylist && _allowPlaylist);
      setState(() {
        _info = info;
        _preset = info.presets.isNotEmpty ? info.presets.first : null;
      });
    } catch (e) {
      setState(() => _error = _cleanError(e));
    } finally {
      setState(() => _analyzing = false);
    }
  }

  String _cleanError(Object e) {
    final s = e.toString();
    return s.replaceFirst(RegExp(r'^AnyhowException\((.*)\)$', dotAll: true), r'$1');
  }

  Future<void> _download() async {
    final info = _info;
    final preset = _preset;
    if (info == null || preset == null) return;
    await state.download(info, preset);
    setState(() {
      _info = null;
      _preset = null;
      _url.clear();
    });
    _urlFocus.requestFocus();
  }

  @override
  Widget build(BuildContext context) {
    return ListenableBuilder(
      listenable: state,
      builder: (context, _) {
        final scheme = Theme.of(context).colorScheme;
        return Scaffold(
          appBar: AppBar(
            title: const Text('Grabwell'),
            actions: [
              if (state.downloads.any((d) => !_isActive(d)))
                TextButton.icon(
                  onPressed: state.clearFinished,
                  icon: const Icon(Icons.clear_all),
                  label: const Text('Clear finished'),
                ),
              IconButton(
                tooltip: 'Settings',
                icon: const Icon(Icons.settings_outlined),
                onPressed: () => showDialog(
                    context: context,
                    builder: (_) => SettingsDialog(state: state)),
              ),
              const SizedBox(width: 8),
            ],
          ),
          body: Column(
            children: [
              if (!state.toolsReady || state.installingTools) _toolsBanner(scheme),
              Padding(
                padding: const EdgeInsets.fromLTRB(16, 8, 16, 8),
                child: _urlBar(),
              ),
              if (_urlHasPlaylist)
                Padding(
                  padding: const EdgeInsets.symmetric(horizontal: 16),
                  child: CheckboxListTile(
                    dense: true,
                    contentPadding: EdgeInsets.zero,
                    controlAffinity: ListTileControlAffinity.leading,
                    value: _allowPlaylist,
                    onChanged: (v) => setState(() => _allowPlaylist = v ?? true),
                    title: const Text('Download the whole playlist'),
                  ),
                ),
              if (_error != null)
                Padding(
                  padding: const EdgeInsets.symmetric(horizontal: 16, vertical: 4),
                  child: Card(
                    color: scheme.errorContainer,
                    child: ListTile(
                      leading: Icon(Icons.error_outline, color: scheme.onErrorContainer),
                      title: SelectableText(_error!,
                          style: TextStyle(color: scheme.onErrorContainer)),
                      trailing: IconButton(
                          icon: const Icon(Icons.close),
                          onPressed: () => setState(() => _error = null)),
                    ),
                  ),
                ),
              if (_info != null) _analysisCard(_info!, scheme),
              const Divider(height: 1),
              Expanded(child: _downloadList()),
            ],
          ),
        );
      },
    );
  }

  bool _isActive(DownloadItem d) =>
      d.status == DownloadStatus.queued ||
      d.status == DownloadStatus.downloading ||
      d.status == DownloadStatus.processing;

  Widget _toolsBanner(ColorScheme scheme) {
    final p = state.toolProgress;
    String text;
    double? value;
    if (state.toolsError != null && !state.installingTools) {
      text = 'Could not install download tools: ${state.toolsError}';
    } else if (p == null) {
      text = 'Preparing download tools…';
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
                Icon(Icons.build_circle_outlined, color: scheme.onSecondaryContainer),
                const SizedBox(width: 12),
                Expanded(
                  child: Text(text,
                      style: TextStyle(color: scheme.onSecondaryContainer)),
                ),
                if (!state.installingTools)
                  TextButton(
                      onPressed: () => state.installTools(),
                      child: const Text('Retry')),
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

  Widget _urlBar() {
    return Row(
      children: [
        Expanded(
          child: TextField(
            controller: _url,
            focusNode: _urlFocus,
            autofocus: true,
            onSubmitted: (_) => _analyze(),
            decoration: InputDecoration(
              hintText: 'Paste a video, playlist or channel link',
              prefixIcon: const Icon(Icons.link),
              border: const OutlineInputBorder(),
              suffixIcon: IconButton(
                tooltip: 'Paste',
                icon: const Icon(Icons.content_paste),
                onPressed: _paste,
              ),
            ),
          ),
        ),
        const SizedBox(width: 12),
        SizedBox(
          height: 52,
          child: FilledButton.icon(
            onPressed: _analyzing || _url.text.trim().isEmpty ? null : _analyze,
            icon: _analyzing
                ? const SizedBox(
                    width: 18,
                    height: 18,
                    child: CircularProgressIndicator(strokeWidth: 2))
                : const Icon(Icons.search),
            label: Text(_analyzing ? 'Reading…' : 'Analyze'),
          ),
        ),
      ],
    );
  }

  Widget _analysisCard(MediaInfo info, ColorScheme scheme) {
    final meta = [
      if (info.uploader != null) info.uploader!,
      if (info.isPlaylist) '${info.entryCount} videos',
      if (!info.isPlaylist && info.durationSecs != null)
        formatDuration(info.durationSecs),
      if (info.extractor.isNotEmpty) info.extractor,
    ].join(' · ');

    return Padding(
      padding: const EdgeInsets.fromLTRB(16, 4, 16, 12),
      child: Card(
        clipBehavior: Clip.antiAlias,
        child: Padding(
          padding: const EdgeInsets.all(12),
          child: Row(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              ClipRRect(
                borderRadius: BorderRadius.circular(8),
                child: SizedBox(
                  width: 200,
                  height: 112,
                  child: info.thumbnail == null
                      ? Container(
                          color: scheme.surfaceContainerHighest,
                          child: const Icon(Icons.movie_outlined, size: 40))
                      : Image.network(info.thumbnail!,
                          fit: BoxFit.cover,
                          errorBuilder: (_, _, _) => Container(
                              color: scheme.surfaceContainerHighest,
                              child: const Icon(Icons.movie_outlined, size: 40))),
                ),
              ),
              const SizedBox(width: 16),
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text(info.title,
                        maxLines: 2,
                        overflow: TextOverflow.ellipsis,
                        style: Theme.of(context).textTheme.titleMedium),
                    const SizedBox(height: 4),
                    Text(meta, style: Theme.of(context).textTheme.bodySmall),
                    const SizedBox(height: 12),
                    Wrap(
                      spacing: 8,
                      runSpacing: 8,
                      children: [
                        for (final p in info.presets)
                          ChoiceChip(
                            avatar: Icon(
                                p.kind == PresetKind.audio
                                    ? Icons.music_note
                                    : Icons.videocam_outlined,
                                size: 18),
                            label: Text(p.approxBytes != null
                                ? '${p.label}  ·  ~${formatBytes(p.approxBytes!)}'
                                : p.label),
                            selected: _preset?.key == p.key,
                            onSelected: (_) => setState(() => _preset = p),
                          ),
                      ],
                    ),
                    const SizedBox(height: 12),
                    Row(
                      children: [
                        const Icon(Icons.folder_outlined, size: 18),
                        const SizedBox(width: 6),
                        Expanded(
                          child: Text(state.settings.outputDir,
                              overflow: TextOverflow.ellipsis,
                              style: Theme.of(context).textTheme.bodySmall),
                        ),
                        TextButton(
                            onPressed: state.chooseOutputDir,
                            child: const Text('Change')),
                        const SizedBox(width: 8),
                        FilledButton.icon(
                          onPressed: _preset == null ? null : _download,
                          icon: const Icon(Icons.download),
                          label: const Text('Download'),
                        ),
                      ],
                    ),
                  ],
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }

  Widget _downloadList() {
    final items = state.downloads;
    if (items.isEmpty) {
      return Center(
        child: Column(
          mainAxisSize: MainAxisSize.min,
          children: [
            Icon(Icons.download_for_offline_outlined,
                size: 64, color: Theme.of(context).colorScheme.outline),
            const SizedBox(height: 12),
            const Text('Paste a link above to start downloading.'),
          ],
        ),
      );
    }
    return ListView.separated(
      padding: const EdgeInsets.symmetric(vertical: 8),
      itemCount: items.length,
      separatorBuilder: (_, _) => const SizedBox(height: 2),
      itemBuilder: (_, i) =>
          DownloadTile(key: ValueKey(items[i].id), item: items[i], state: state),
    );
  }
}
