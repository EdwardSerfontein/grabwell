import 'dart:async';

import 'package:flutter/foundation.dart';

import 'rust/api/app.dart' as core;
import 'rust/api/types.dart';

/// Holds everything the UI shows and talks to the Rust core.
class AppState extends ChangeNotifier {
  final Map<int, DownloadItem> _downloads = {};
  List<ToolStatus> tools = [];
  bool toolsReady = false;
  bool installingTools = false;
  String? toolsError;
  ToolProgress? toolProgress;
  late AppSettings settings;

  StreamSubscription<DownloadItem>? _downloadSub;
  StreamSubscription<ToolProgress>? _toolSub;

  /// Newest first.
  List<DownloadItem> get downloads {
    final list = _downloads.values.toList()
      ..sort((a, b) => b.id.compareTo(a.id));
    return list;
  }

  int get activeCount => _downloads.values
      .where((d) =>
          d.status == DownloadStatus.queued ||
          d.status == DownloadStatus.downloading ||
          d.status == DownloadStatus.processing)
      .length;

  Future<void> start() async {
    settings = await core.initCore();
    for (final d in await core.listDownloads()) {
      _downloads[d.id] = d;
    }
    _downloadSub = core.watchDownloads().listen((item) {
      if (item.removed) {
        _downloads.remove(item.id);
      } else {
        _downloads[item.id] = item;
      }
      notifyListeners();
    });
    await refreshTools();
    if (!toolsReady) {
      installTools();
    }
    notifyListeners();
  }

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

  Future<MediaInfo> analyze(String url, {required bool allowPlaylist}) =>
      core.analyzeUrl(url: url, allowPlaylist: allowPlaylist);

  Future<void> download(MediaInfo info, QualityPreset preset) async {
    await core.enqueueDownload(
      req: DownloadRequest(
        url: info.url,
        title: info.title,
        thumbnail: info.thumbnail,
        presetKey: preset.key,
        presetLabel: preset.label,
        outputDir: settings.outputDir,
        isPlaylist: info.isPlaylist,
      ),
    );
  }

  Future<void> cancel(DownloadItem d) => core.cancelDownload(id: d.id);
  Future<void> retry(DownloadItem d) => core.retryDownload(id: d.id);
  Future<void> remove(DownloadItem d, {bool deleteFile = false}) =>
      core.removeDownload(id: d.id, deleteFile: deleteFile);
  Future<void> clearFinished() => core.clearFinished();

  Future<void> open(String path) => core.openPath(path: path);
  Future<void> reveal(String path) => core.revealPath(path: path);

  Future<bool> chooseOutputDir() async {
    final dir = await core.pickFolder(initial: settings.outputDir);
    if (dir == null) return false;
    await saveSettings(AppSettings(
        outputDir: dir, maxConcurrent: settings.maxConcurrent));
    return true;
  }

  Future<void> saveSettings(AppSettings s) async {
    await core.saveSettings(settings: s);
    settings = s;
    notifyListeners();
  }

  @override
  void dispose() {
    _downloadSub?.cancel();
    _toolSub?.cancel();
    super.dispose();
  }
}
