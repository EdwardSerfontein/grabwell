// Drives the real app (with the real engine) through podcasts: subscribe from a website,
// automatic download with tags, a transcript and its search, new episodes, unsubscribe.
// Run with a separate data folder holding the tools (bin\ with yt-dlp, ffmpeg, ffprobe,
// deno, and whisper\ for transcripts), so your own library is never touched:
//   $env:REELSTOW_HOME = "$env:TEMP\reelstow-it"; flutter test integration_test/podcasts_test.dart -d windows

import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:reelstow/main.dart';
import 'package:reelstow/src/app_state.dart';
import 'package:reelstow/src/rust/api/types.dart';
import 'package:reelstow/src/rust/frb_generated.dart';

Future<void> _until(WidgetTester tester, bool Function() done, {int seconds = 90, String what = ''}) async {
  final end = DateTime.now().add(Duration(seconds: seconds));
  while (!done()) {
    if (DateTime.now().isAfter(end)) fail('Timed out waiting for $what');
    await tester.pump(const Duration(milliseconds: 250));
  }
  await tester.pump(const Duration(milliseconds: 300));
}

String _rfc822(DateTime t) {
  const days = ['Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat', 'Sun'];
  const months = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec'];
  final u = t.toUtc();
  String two(int v) => v.toString().padLeft(2, '0');
  return '${days[u.weekday - 1]}, ${u.day} ${months[u.month - 1]} ${u.year} '
      '${two(u.hour)}:${two(u.minute)}:${two(u.second)} +0000';
}

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets('subscribe, download, transcribe, search and follow a podcast', (tester) async {
    final home = Platform.environment['REELSTOW_HOME'];
    expect(home, isNotNull, reason: 'set REELSTOW_HOME so the test uses its own data folder');
    final ffmpeg = '$home\\bin\\ffmpeg.exe';
    expect(File(ffmpeg).existsSync(), isTrue, reason: 'copy the tools into $home\\bin');

    // A fresh library each run (the tools in bin\ stay).
    for (final name in ['reelstow.db', 'podcasts.db']) {
      for (final ext in ['', '-wal', '-shm']) {
        final f = File('$home\\$name$ext');
        if (f.existsSync()) f.deleteSync();
      }
    }
    for (final dir in ['out', 'podcasts']) {
      final d = Directory('$home\\$dir');
      if (d.existsSync()) d.deleteSync(recursive: true);
    }

    // ---- media: a spoken episode (Windows' own voice), a second one, and artwork
    final media = Directory('$home\\media')..createSync(recursive: true);
    final wav = '${media.path}\\speech.wav';
    final say = await Process.run('powershell', [
      '-NoProfile',
      '-Command',
      'Add-Type -AssemblyName System.Speech; '
          '\$s = New-Object System.Speech.Synthesis.SpeechSynthesizer; '
          '\$s.SetOutputToWaveFile("$wav"); '
          '\$s.Speak("Welcome to the garden show. Today we talk about growing tomatoes beside basil, '
          'and why a notebook helps every gardener."); \$s.Dispose()',
    ]);
    expect(say.exitCode, 0, reason: '${say.stderr}');
    for (final (name, args) in [
      ('ep1.mp3', ['-i', wav, '-c:a', 'libmp3lame', '-b:a', '64k']),
      ('ep2.mp3', ['-f', 'lavfi', '-i', 'sine=frequency=440:duration=3', '-c:a', 'libmp3lame', '-b:a', '64k']),
      ('art.png', ['-f', 'lavfi', '-i', 'color=c=green:s=300x300', '-frames:v', '1']),
    ]) {
      final r = await Process.run(ffmpeg, ['-v', 'error', '-y', ...args, '${media.path}\\$name']);
      expect(r.exitCode, 0, reason: '${r.stderr}');
    }

    var withSecond = false;
    final server = await HttpServer.bind(InternetAddress.loopbackIPv4, 0);
    final base = 'http://127.0.0.1:${server.port}';
    final secondDate = DateTime.now().add(const Duration(minutes: 1));
    server.listen((req) async {
      final path = req.uri.path;
      if (path == '/feed.xml') {
        req.response.headers.contentType = ContentType('application', 'rss+xml', charset: 'utf-8');
        req.response.write('''<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0" xmlns:itunes="http://www.itunes.com/dtds/podcast-1.0.dtd">
<channel>
  <title>The Garden Show</title>
  <link>$base/site.html</link>
  <language>en</language>
  <description>Talk about gardens &amp; growing.</description>
  <itunes:author>Rosa Field</itunes:author>
  <itunes:image href="$base/art.png"/>
  ${withSecond ? '''<item><guid>ep-2</guid><title>Episode 2: Frost</title>
    <pubDate>${_rfc822(secondDate)}</pubDate><itunes:episode>2</itunes:episode>
    <description>When the first frost comes.</description>
    <enclosure url="$base/ep2.mp3" type="audio/mpeg" length="${File('${media.path}\\ep2.mp3').lengthSync()}"/></item>''' : ''}
  <item><guid>ep-1</guid><title>Episode 1: Tomatoes</title>
    <pubDate>Tue, 1 Dec 2026 06:00:00 +0000</pubDate><itunes:duration>0:12</itunes:duration>
    <itunes:episode>1</itunes:episode>
    <description><![CDATA[<p>Growing <b>tomatoes</b> beside basil.</p>]]></description>
    <enclosure url="$base/ep1.mp3" type="audio/mpeg" length="${File('${media.path}\\ep1.mp3').lengthSync()}"/></item>
</channel></rss>''');
      } else if (path == '/site.html') {
        req.response.headers.contentType = ContentType.html;
        req.response.write('<html><head><title>The Garden Show</title>'
            '<link rel="alternate" type="application/rss+xml" href="/feed.xml"></head><body>Hi</body></html>');
      } else if (['/ep1.mp3', '/ep2.mp3', '/art.png'].contains(path)) {
        req.response.headers.contentType =
            path.endsWith('png') ? ContentType('image', 'png') : ContentType('audio', 'mpeg');
        req.response.add(File('${media.path}${path.replaceAll('/', '\\')}').readAsBytesSync());
      } else {
        req.response.statusCode = 404;
      }
      await req.response.close();
    });

    await RustLib.init();
    final state = AppState();
    await state.start();
    await state.saveSettings(state.settings.copyWith(
      outputDir: '$home\\out',
      notifyOnFinish: false,
      watchClipboard: false,
      podcastCheckHours: 0,
    ));
    await tester.pumpWidget(ReelstowApp(state: state));
    await tester.pump(const Duration(seconds: 1));
    final pods = state.podcasts;

    // ---- the Podcasts side starts with an explanation
    await tester.tap(find.text('Podcasts'));
    await tester.pump(const Duration(seconds: 1));
    expect(find.text('Podcasts, downloaded for you'), findsOneWidget);

    // ---- find the podcast from its website, and subscribe
    await tester.tap(find.text('Add a podcast').first);
    await tester.pump(const Duration(milliseconds: 500));
    await tester.enterText(find.widgetWithText(TextField, 'Podcast name, or its address'), '$base/site.html');
    await tester.tap(find.widgetWithText(FilledButton, 'Find'));
    await _until(tester, () => find.text('Subscribe').evaluate().isNotEmpty, what: 'the podcast to be found');
    expect(find.text('The Garden Show'), findsOneWidget);
    expect(find.textContaining('Rosa Field'), findsOneWidget);
    await tester.tap(find.text('Subscribe'));
    await _until(tester, () => pods.show != null, what: 'subscribing');
    final show = pods.show!;
    expect(show.feedUrl, '$base/feed.xml');
    expect(show.imagePath, isNotNull);
    expect(show.autoDownload, isTrue);

    // ---- the newest episode downloads by itself, with its tags
    await _until(tester, () => pods.episodes.any((e) => e.filePath != null), what: 'the episode download');
    final ep1 = pods.episodes.single;
    expect(ep1.title, 'Episode 1: Tomatoes');
    expect(ep1.description, 'Growing tomatoes beside basil.');
    expect(ep1.filePath, endsWith('The Garden Show\\2026-12-01 Episode 1 Tomatoes.mp3'));
    final probe = await Process.run('$home\\bin\\ffprobe.exe', [
      '-v', 'error', '-show_entries', 'format_tags:stream=codec_type', '-of', 'json', ep1.filePath!,
    ]);
    final tags = probe.stdout as String;
    expect(tags, contains('"album": "The Garden Show"'));
    expect(tags, contains('"artist": "Rosa Field"'));
    expect(tags, contains('"genre": "Podcast"'));
    expect(tags, contains('"track": "1"'));
    expect(tags, contains('"codec_type": "video"'), reason: 'cover art');
    await tester.pump(const Duration(seconds: 1));
    expect(find.text('Play'), findsOneWidget);

    // ---- the download is in the Downloads list too
    await tester.tap(find.text('Downloads'));
    await tester.pump(const Duration(milliseconds: 500));
    expect(find.text('Episode 1: Tomatoes'), findsOneWidget);
    state.setSection(AppSection.podcasts);
    await tester.pump(const Duration(milliseconds: 500));

    // ---- transcribe it, then find what was said
    if (pods.transcriber?.installed ?? false) {
      await pods.transcribe(ep1);
      await _until(tester, () => pods.episodes.single.transcript == TranscriptState.done,
          seconds: 240, what: 'the transcript');
      final lines = await pods.transcript(pods.episodes.single);
      expect(lines.map((l) => l.text).join(' ').toLowerCase(), contains('tomato'));
      expect(File(ep1.filePath!.replaceFirst('.mp3', ' (transcript).txt')).existsSync(), isTrue);
      await tester.enterText(find.widgetWithText(TextField, 'Search all episodes'), 'notebook');
      await _until(tester, () => pods.hits?.any((h) => h.atMs != null) ?? false, what: 'the transcript search');
      await tester.pump(const Duration(milliseconds: 500));
      expect(find.textContaining('Said in an episode'), findsOneWidget);
      // Open the transcript where the words are said.
      await tester.tap(find.textContaining('Said in an episode'));
      await tester.tap(find.text('Episode 1: Tomatoes').last);
      await tester.pump(const Duration(seconds: 1));
      expect(find.textContaining('Transcript ·'), findsOneWidget);
      await tester.tap(find.byTooltip('Close'));
      await tester.pump(const Duration(milliseconds: 500));
      await tester.enterText(find.widgetWithText(TextField, 'Search all episodes'), '');
      await pods.search('');
      await tester.pump(const Duration(milliseconds: 500));
    } else {
      // ignore: avoid_print
      print('Transcriber not in $home\\bin\\whisper: transcripts not tested');
    }

    // ---- a new episode comes out: found, marked new, downloaded
    withSecond = true;
    await tester.tap(find.text('The Garden Show').first);
    await tester.pump(const Duration(milliseconds: 500));
    await tester.tap(find.byTooltip('Look for new episodes').last);
    await _until(tester, () => pods.episodes.length == 2, what: 'the new episode');
    final ep2 = pods.episodes.first;
    expect(ep2.title, 'Episode 2: Frost');
    expect(ep2.isNew, isTrue);
    expect(pods.newCount, 1);
    await _until(tester, () => pods.episodes.first.filePath != null, what: 'the new episode download');
    await tester.pump(const Duration(milliseconds: 500));
    expect(find.text('NEW'), findsOneWidget);
    expect(find.text('Podcasts (1)'), findsOneWidget);

    // ---- played: no longer new
    await pods.setPlayed([pods.episodes.first], true);
    await tester.pump(const Duration(milliseconds: 500));
    expect(pods.newCount, 0);
    expect(find.text('NEW'), findsNothing);

    // ---- unsubscribe; the downloaded files stay
    // The show's own menu (the first one is the Shows list's).
    await tester.tap(find.byTooltip('More').at(1));
    await tester.pump(const Duration(milliseconds: 500));
    await tester.tap(find.text('Unsubscribe…'));
    await tester.pump(const Duration(milliseconds: 500));
    await tester.tap(find.widgetWithText(FilledButton, 'Unsubscribe'));
    await _until(tester, () => pods.shows.isEmpty, what: 'unsubscribing');
    expect(File(ep1.filePath!).existsSync(), isTrue);
    await tester.pump(const Duration(milliseconds: 500));
    expect(find.text('Podcasts, downloaded for you'), findsOneWidget);

    await server.close(force: true);
  });
}
