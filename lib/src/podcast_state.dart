import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:flutter_rust_bridge/flutter_rust_bridge_for_generated.dart' show Int64List;

import 'rust/api/app.dart' as core;
import 'rust/api/types.dart';

/// The podcasts side of the app: shows, episodes, searches and transcripts.
class PodcastState extends ChangeNotifier {
  List<PodcastShow> shows = [];

  /// The show on screen; null for a view across all shows.
  int? showId;
  EpisodeView view = EpisodeView.latest;
  List<PodcastEpisode> episodes = [];
  bool loaded = false;
  String? error;

  /// A search of titles, notes and transcripts (null when not searching).
  String query = '';
  List<EpisodeHit>? hits;

  bool checking = false;
  double checkProgress = 0;

  /// "3 new episodes" after a check, shown until the next one.
  String? checkedNote;

  TranscriberStatus? transcriber;
  bool installingTranscriber = false;
  ToolProgress? transcriberProgress;
  String? transcriberError;

  /// Live progress of transcriptions (0–1), by episode.
  final Map<int, double> transcribing = {};

  /// Bumped when the episode list changed (lists keep their scroll otherwise).
  final ValueNotifier<int> changed = ValueNotifier(0);

  StreamSubscription<PodcastEvent>? _sub;
  Timer? _debounce;
  int _loadSeq = 0;

  PodcastShow? get show => shows.where((s) => s.id == showId).firstOrNull;
  PodcastShow? showById(int id) => shows.where((s) => s.id == id).firstOrNull;
  int get newCount => shows.fold(0, (n, s) => n + s.unplayed);

  Future<void> start() async {
    try {
      await core.podcastsStart();
      _sub = core.watchPodcasts().listen(_onEvent);
      await refresh();
    } catch (e) {
      error = cleanError(e);
      notifyListeners();
    }
  }

  void _onEvent(PodcastEvent e) {
    switch (e.kind) {
      case 'transcribing':
        if (e.episodeId != null) transcribing[e.episodeId!] = e.progress;
        notifyListeners();
      case 'checking':
        checking = true;
        checkProgress = e.progress;
        notifyListeners();
      case 'checked':
        checking = false;
        checkedNote = e.message;
        _later();
      default:
        _later();
    }
  }

  void _later() {
    _debounce?.cancel();
    _debounce = Timer(const Duration(milliseconds: 250), refresh);
  }

  Future<void> refresh() async {
    final seq = ++_loadSeq;
    try {
      final s = await core.podcastShows();
      final eps = await core.podcastEpisodes(showId: showId, view: view, limit: showId == null ? 300 : 0);
      final t = await core.transcriberStatus();
      if (seq != _loadSeq) return;
      shows = s;
      episodes = eps;
      transcriber = t;
      transcribing.removeWhere(
        (id, _) => !eps.any((e) => e.id == id && e.transcript == TranscriptState.working),
      );
      if (showId != null && show == null) showId = null;
      loaded = true;
      error = null;
      if (query.trim().isNotEmpty) hits = await core.searchEpisodes(query: query);
    } catch (e) {
      error = cleanError(e);
    }
    changed.value++;
    notifyListeners();
  }

  void openShow(int id) {
    showId = id;
    view = EpisodeView.latest;
    _clearSearch();
    episodes = [];
    refresh();
  }

  void openView(EpisodeView v) {
    showId = null;
    view = v;
    _clearSearch();
    episodes = [];
    refresh();
  }

  void _clearSearch() {
    query = '';
    hits = null;
  }

  Future<void> search(String q) async {
    query = q;
    if (q.trim().isEmpty) {
      hits = null;
      notifyListeners();
      return;
    }
    final seq = ++_loadSeq;
    final h = await core.searchEpisodes(query: q);
    if (seq != _loadSeq || query != q) return;
    hits = h;
    notifyListeners();
  }

  Future<List<PodcastFound>> find(String q) => core.findPodcasts(query: q);

  Future<PodcastShow> subscribe(String feedUrl) async {
    final s = await core.subscribePodcast(feedUrl: feedUrl);
    showId = s.id;
    view = EpisodeView.latest;
    _clearSearch();
    await refresh();
    return s;
  }

  Future<void> unsubscribe(PodcastShow s, {required bool deleteFiles}) async {
    await core.unsubscribePodcast(showId: s.id, deleteFiles: deleteFiles);
    if (showId == s.id) showId = null;
    await refresh();
  }

  Future<void> setOptions(PodcastShow s, {bool? autoDownload, bool? transcribe, int? keepLatest}) async {
    await core.setPodcastOptions(
      showId: s.id,
      autoDownload: autoDownload ?? s.autoDownload,
      transcribe: transcribe ?? s.transcribe,
      keepLatest: keepLatest ?? s.keepLatest,
    );
    await refresh();
  }

  /// Look for new episodes (one show, or all). Returns how many were found.
  Future<int> check({int? showId}) async {
    checking = true;
    checkProgress = 0;
    notifyListeners();
    try {
      return await core.checkPodcasts(showId: showId);
    } finally {
      checking = false;
      await refresh();
    }
  }

  Future<int> download(PodcastEpisode e) async {
    final id = await core.downloadEpisode(id: e.id);
    await refresh();
    return id;
  }

  Future<void> setPlayed(List<PodcastEpisode> eps, bool played) async {
    await core.setEpisodesPlayed(ids: Int64List.fromList([for (final e in eps) e.id]), played: played);
    await refresh();
  }

  Future<void> setShowPlayed(PodcastShow s) async {
    await core.setShowPlayed(showId: s.id);
    await refresh();
  }

  Future<void> deleteFile(PodcastEpisode e) async {
    await core.deleteEpisodeFile(id: e.id);
    await refresh();
  }

  Future<void> transcribe(PodcastEpisode e) async {
    await core.transcribeEpisode(id: e.id);
    await refresh();
  }

  Future<void> cancelTranscription(PodcastEpisode e) async {
    await core.cancelTranscription(id: e.id);
    transcribing.remove(e.id);
    await refresh();
  }

  Future<List<TranscriptLine>> transcript(PodcastEpisode e) => core.episodeTranscript(id: e.id);

  /// Download the transcriber; completes when done (error text, or null when it worked).
  Future<String?> installTranscriber() {
    final done = Completer<String?>();
    installingTranscriber = true;
    transcriberError = null;
    transcriberProgress = null;
    notifyListeners();
    core.installTranscriber().listen(
      (p) async {
        if (p.stage == 'all_done') {
          installingTranscriber = false;
          transcriberError = p.message;
          transcriberProgress = null;
          await refresh();
          if (!done.isCompleted) done.complete(p.message);
        } else {
          transcriberProgress = p;
          notifyListeners();
        }
      },
      onError: (Object e) {
        installingTranscriber = false;
        transcriberError = cleanError(e);
        notifyListeners();
        if (!done.isCompleted) done.complete(transcriberError);
      },
    );
    return done.future;
  }

  Future<OpmlImport?> importOpml() async {
    final r = await core.importPodcasts();
    await refresh();
    return r;
  }

  Future<String?> exportOpml() => core.exportPodcasts();

  @override
  void dispose() {
    _sub?.cancel();
    _debounce?.cancel();
    changed.dispose();
    super.dispose();
  }
}

String cleanError(Object e) => e
    .toString()
    .replaceFirst(RegExp(r'^AnyhowException\((.*)\)$', dotAll: true), r'$1')
    .split('\n\nStack backtrace')
    .first
    .trim();
