import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:local_notifier/local_notifier.dart';
import 'package:windows_taskbar/windows_taskbar.dart';

import 'podcast_state.dart';
import 'rust/api/app.dart' as core;
import 'rust/api/types.dart';

bool isActiveStatus(DownloadStatus s) =>
    s == DownloadStatus.queued ||
    s == DownloadStatus.downloading ||
    s == DownloadStatus.processing;

/// Which downloads the list shows.
enum DownloadFilter { all, active, completed, failed }

/// The two halves of the app.
enum AppSection { downloads, podcasts }

extension AppSettingsCopy on AppSettings {
  AppSettings copyWith({
    String? outputDir,
    int? maxConcurrent,
    int? speedLimitKbps,
    String? cookiesBrowser,
    String? subtitleLang,
    bool? removeSponsors,
    bool? notifyOnFinish,
    bool? watchClipboard,
    bool? autoUpdateTools,
    String? lastPresetKey,
    int? podcastCheckHours,
  }) =>
      AppSettings(
        outputDir: outputDir ?? this.outputDir,
        maxConcurrent: maxConcurrent ?? this.maxConcurrent,
        speedLimitKbps: speedLimitKbps ?? this.speedLimitKbps,
        cookiesBrowser: cookiesBrowser ?? this.cookiesBrowser,
        subtitleLang: subtitleLang ?? this.subtitleLang,
        removeSponsors: removeSponsors ?? this.removeSponsors,
        notifyOnFinish: notifyOnFinish ?? this.notifyOnFinish,
        watchClipboard: watchClipboard ?? this.watchClipboard,
        autoUpdateTools: autoUpdateTools ?? this.autoUpdateTools,
        lastPresetKey: lastPresetKey ?? this.lastPresetKey,
        podcastCheckHours: podcastCheckHours ?? this.podcastCheckHours,
      );
}

/// Holds everything the UI shows and talks to the Rust core.
class AppState extends ChangeNotifier {
  final Map<int, DownloadItem> _downloads = {};
  final PodcastState podcasts = PodcastState();
  AppSection section = AppSection.downloads;
  List<ToolStatus> tools = [];
  bool toolsReady = false;
  bool installingTools = false;
  String? toolsError;
  ToolProgress? toolProgress;

  /// Set while yt-dlp or Deno updates itself in the background ("Updating deno…").
  String? updateNote;
  late AppSettings settings;

  DownloadFilter filter = DownloadFilter.all;
  String query = '';

  /// A link seen on the clipboard that the user hasn't dealt with yet.
  String? clipboardLink;
  String? _lastClipboard;
  Timer? _clipboardTimer;

  StreamSubscription<DownloadItem>? _downloadSub;
  StreamSubscription<ToolProgress>? _toolSub;
  bool _notifierReady = false;
  int _lastTaskbarMode = -1;

  /// Asks the UI to bring a download into view (after a notification click).
  final ValueNotifier<int?> focusRequest = ValueNotifier(null);

  /// Newest first.
  List<DownloadItem> get downloads {
    final list = _downloads.values.toList()
      ..sort((a, b) => b.id.compareTo(a.id));
    return list;
  }

  /// The list as filtered and searched by the user.
  List<DownloadItem> get visibleDownloads {
    final q = query.trim().toLowerCase();
    return downloads.where((d) {
      final keep = switch (filter) {
        DownloadFilter.all => true,
        DownloadFilter.active =>
          isActiveStatus(d.status) || d.status == DownloadStatus.paused,
        DownloadFilter.completed => d.status == DownloadStatus.completed,
        DownloadFilter.failed => d.status == DownloadStatus.failed ||
            d.status == DownloadStatus.cancelled,
      };
      if (!keep) return false;
      if (q.isEmpty) return true;
      return d.title.toLowerCase().contains(q) ||
          d.url.toLowerCase().contains(q) ||
          (d.filePath ?? '').toLowerCase().contains(q);
    }).toList();
  }

  int count(DownloadFilter f) {
    final saved = filter;
    final savedQ = query;
    filter = f;
    query = '';
    final n = visibleDownloads.length;
    filter = saved;
    query = savedQ;
    return n;
  }

  int get activeCount =>
      _downloads.values.where((d) => isActiveStatus(d.status)).length;
  int get pausedCount =>
      _downloads.values.where((d) => d.status == DownloadStatus.paused).length;

  Future<void> start() async {
    settings = await core.initCore();
    for (final d in await core.listDownloads()) {
      _downloads[d.id] = d;
    }
    _downloadSub = core.watchDownloads().listen(_onItem);
    await refreshTools();
    if (!toolsReady) {
      installTools();
    } else if (settings.autoUpdateTools) {
      _autoUpdate();
    }
    _startClipboardWatch();
    _setupNotifier();
    await podcasts.start();
    notifyListeners();
  }

  void setSection(AppSection s) {
    section = s;
    notifyListeners();
  }

  DownloadItem? downloadById(int? id) => id == null ? null : _downloads[id];

  void _onItem(DownloadItem item) {
    final before = _downloads[item.id];
    if (item.removed) {
      _downloads.remove(item.id);
    } else {
      _downloads[item.id] = item;
    }
    if (before != null &&
        before.status != item.status &&
        (item.status == DownloadStatus.completed ||
            item.status == DownloadStatus.failed)) {
      _notifyFinished(item);
    }
    _updateTaskbar();
    notifyListeners();
  }

  // ------------------------------------------------------------ tools

  Future<void> refreshTools() async {
    tools = await core.toolsStatus();
    toolsReady = await core.toolsReady();
    notifyListeners();
  }

  void installTools({bool force = false}) {
    if (installingTools) return;
    installingTools = true;
    toolsError = null;
    toolProgress = null;
    notifyListeners();
    _toolSub?.cancel();
    _toolSub = core.installTools(force: force).listen((p) async {
      if (p.stage == 'all_done') {
        installingTools = false;
        toolsError = p.message;
        toolProgress = null;
        await refreshTools();
      } else {
        toolProgress = p;
      }
      notifyListeners();
    });
  }

  void _autoUpdate() {
    core.autoUpdateTools().listen((p) async {
      updateNote = switch (p.stage) {
        'check' => null,
        'download' || 'verify' || 'extract' => 'Updating ${p.tool}…',
        _ => null,
      };
      if (p.stage == 'all_done') await refreshTools();
      notifyListeners();
    });
  }

  // ------------------------------------------------------------ analysis

  Future<MediaInfo> analyze(String url, {required bool allowPlaylist}) =>
      core.analyzeUrl(url: url, allowPlaylist: allowPlaylist);

  Future<List<SearchResult>> search(String query) =>
      core.searchVideos(query: query, limit: 20);

  // ------------------------------------------------------------ downloads

  Future<void> download(
    MediaInfo info,
    QualityPreset preset,
    DownloadOptions options, {
    String? outputDir,
  }) async {
    await core.enqueueDownload(
      req: DownloadRequest(
        url: info.url,
        title: info.title,
        thumbnail: info.thumbnail,
        presetKey: preset.key,
        presetLabel: preset.label,
        outputDir: outputDir ?? settings.outputDir,
        isPlaylist: info.isPlaylist,
        options: options,
      ),
    );
    if (settings.lastPresetKey != preset.key) {
      await saveSettings(settings.copyWith(lastPresetKey: preset.key));
    }
  }

  /// Queue links without analysing them first (the title fills in once it starts).
  Future<void> downloadLinks(
      List<String> urls, String presetKey, String presetLabel) async {
    for (final url in urls) {
      await core.enqueueDownload(
        req: DownloadRequest(
          url: url,
          title: url,
          thumbnail: null,
          presetKey: presetKey,
          presetLabel: presetLabel,
          outputDir: settings.outputDir,
          isPlaylist: false,
          options: DownloadOptions(
            subtitleLang: '',
            removeSponsors: settings.removeSponsors,
            playlistItems: '',
            episodeId: 0,
          ),
        ),
      );
    }
  }

  Future<void> cancel(DownloadItem d) => core.cancelDownload(id: d.id);
  Future<void> pause(DownloadItem d) => core.pauseDownload(id: d.id);
  Future<void> resume(DownloadItem d) => core.resumeDownload(id: d.id);
  Future<void> pauseAll() => core.pauseAll();
  Future<void> resumeAll() => core.resumeAll();
  Future<void> retry(DownloadItem d) => core.retryDownload(id: d.id);
  Future<void> remove(DownloadItem d, {bool deleteFile = false}) =>
      core.removeDownload(id: d.id, deleteFile: deleteFile);
  Future<void> clearFinished() => core.clearFinished();

  Future<void> open(String path) => core.openPath(path: path);
  Future<void> reveal(String path) => core.revealPath(path: path);
  Future<bool> exists(String path) => core.pathExists(path: path);

  void setFilter(DownloadFilter f) {
    filter = f;
    notifyListeners();
  }

  void setQuery(String q) {
    query = q;
    notifyListeners();
  }

  // ------------------------------------------------------------ settings

  Future<bool> chooseOutputDir() async {
    final dir = await core.pickFolder(initial: settings.outputDir);
    if (dir == null) return false;
    await saveSettings(settings.copyWith(outputDir: dir));
    return true;
  }

  Future<String?> pickFolder(String initial) =>
      core.pickFolder(initial: initial);

  Future<void> saveSettings(AppSettings s) async {
    await core.saveSettings(settings: s);
    final clipboardChanged = s.watchClipboard != settings.watchClipboard;
    settings = s;
    if (clipboardChanged) _startClipboardWatch();
    notifyListeners();
  }

  // ------------------------------------------------------------ clipboard

  void _startClipboardWatch() {
    _clipboardTimer?.cancel();
    clipboardLink = null;
    if (!settings.watchClipboard) return;
    _clipboardTimer =
        Timer.periodic(const Duration(milliseconds: 1500), (_) => _pollClipboard());
  }

  Future<void> _pollClipboard() async {
    try {
      final text = (await Clipboard.getData(Clipboard.kTextPlain))?.text?.trim();
      if (text == null || text == _lastClipboard) return;
      final first = _lastClipboard == null;
      _lastClipboard = text;
      // Whatever was on the clipboard before the app opened isn't news.
      if (first) return;
      final links = extractLinks(text);
      // Offer a single copied link; anything else replaces an older offer.
      clipboardLink = links.length == 1 ? links.first : null;
      notifyListeners();
    } catch (_) {
      // Clipboard busy (another app holds it): try again next tick.
    }
  }

  void dismissClipboardLink() {
    clipboardLink = null;
    notifyListeners();
  }

  // ------------------------------------------------------------ notifications & taskbar

  Future<void> _setupNotifier() async {
    if (defaultTargetPlatform != TargetPlatform.windows) return;
    try {
      await localNotifier.setup(appName: 'Reelstow');
      _notifierReady = true;
    } catch (_) {}
  }

  void _notifyFinished(DownloadItem item) {
    if (!settings.notifyOnFinish || !_notifierReady) return;
    final ok = item.status == DownloadStatus.completed;
    final n = LocalNotification(
      title: ok ? 'Download finished' : 'Download failed',
      body: item.title,
    );
    n.onClick = () {
      if (ok && item.filePath != null) {
        reveal(item.filePath!);
      } else {
        focusRequest.value = item.id;
      }
    };
    n.show();
  }

  void _updateTaskbar() {
    if (defaultTargetPlatform != TargetPlatform.windows) return;
    final active = _downloads.values.where((d) => isActiveStatus(d.status)).toList();
    try {
      if (active.isEmpty) {
        if (_lastTaskbarMode != TaskbarProgressMode.noProgress) {
          WindowsTaskbar.setProgressMode(TaskbarProgressMode.noProgress);
          _lastTaskbarMode = TaskbarProgressMode.noProgress;
        }
        return;
      }
      final measured = active.where((d) =>
          d.status == DownloadStatus.downloading && d.totalBytes > 0);
      if (measured.isEmpty) {
        if (_lastTaskbarMode != TaskbarProgressMode.indeterminate) {
          WindowsTaskbar.setProgressMode(TaskbarProgressMode.indeterminate);
          _lastTaskbarMode = TaskbarProgressMode.indeterminate;
        }
        return;
      }
      final avg = measured.map((d) => d.progress).reduce((a, b) => a + b) /
          measured.length;
      _lastTaskbarMode = TaskbarProgressMode.normal;
      WindowsTaskbar.setProgress((avg * 1000).round(), 1000);
    } catch (_) {}
  }

  @override
  void dispose() {
    podcasts.dispose();
    _downloadSub?.cancel();
    _toolSub?.cancel();
    _clipboardTimer?.cancel();
    super.dispose();
  }
}

final _linkPattern = RegExp(r'''https?://[^\s<>"']+''', caseSensitive: false);

/// Every web link in a piece of text, in order, without duplicates.
List<String> extractLinks(String text) {
  final seen = <String>{};
  return [
    for (final m in _linkPattern.allMatches(text))
      if (seen.add(m.group(0)!)) m.group(0)!,
  ];
}
