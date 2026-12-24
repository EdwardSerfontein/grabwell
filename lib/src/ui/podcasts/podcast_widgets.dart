import 'dart:io';

import 'package:material_ui/material_ui.dart';

import '../../format.dart';
import '../../rust/api/types.dart';

/// A podcast's square artwork: the copy saved on this computer, else the web one.
class Artwork extends StatelessWidget {
  const Artwork({super.key, this.path, this.url, required this.size, this.radius = 8});

  final String? path;
  final String? url;
  final double size;
  final double radius;

  @override
  Widget build(BuildContext context) {
    final scheme = Theme.of(context).colorScheme;
    final fallback = Container(
      width: size,
      height: size,
      color: scheme.secondaryContainer,
      child: Icon(Icons.podcasts, size: size * 0.5, color: scheme.onSecondaryContainer),
    );
    final cache = (size * MediaQuery.devicePixelRatioOf(context)).round();
    Widget image;
    if (path != null && path!.isNotEmpty) {
      image = Image.file(
        File(path!),
        width: size,
        height: size,
        fit: BoxFit.cover,
        cacheWidth: cache,
        errorBuilder: (_, _, _) => fallback,
      );
    } else if (url != null && url!.isNotEmpty) {
      image = Image.network(
        url!,
        width: size,
        height: size,
        fit: BoxFit.cover,
        cacheWidth: cache,
        errorBuilder: (_, _, _) => fallback,
      );
    } else {
      image = fallback;
    }
    return ClipRRect(borderRadius: BorderRadius.circular(radius), child: image);
  }
}

/// The artwork for an episode: its own picture, or its show's saved one.
Widget episodeArtwork(PodcastEpisode e, PodcastShow? show, double size) {
  final useShow = show != null && (e.imageUrl.isEmpty || e.imageUrl == show.imageUrl);
  return Artwork(
    path: useShow ? show.imagePath : null,
    url: useShow ? show.imageUrl : e.imageUrl,
    size: size,
  );
}

/// Text with the search words (wrapped in [ and ] by the search) highlighted.
Widget snippetText(BuildContext context, String snippet, {TextStyle? style, int maxLines = 3}) {
  final scheme = Theme.of(context).colorScheme;
  final base = style ?? Theme.of(context).textTheme.bodyMedium;
  final spans = <TextSpan>[];
  final re = RegExp(r'\[([^\]]*)\]');
  var last = 0;
  for (final m in re.allMatches(snippet)) {
    if (m.start > last) spans.add(TextSpan(text: snippet.substring(last, m.start)));
    spans.add(
      TextSpan(
        text: m.group(1),
        style: TextStyle(
          backgroundColor: scheme.tertiaryContainer,
          color: scheme.onTertiaryContainer,
          fontWeight: FontWeight.w600,
        ),
      ),
    );
    last = m.end;
  }
  if (last < snippet.length) spans.add(TextSpan(text: snippet.substring(last)));
  return Text.rich(
    TextSpan(style: base, children: spans),
    maxLines: maxLines,
    overflow: TextOverflow.ellipsis,
  );
}

/// "23 Dec 2026"
String formatDate(int millis) {
  if (millis <= 0) return '';
  final t = DateTime.fromMillisecondsSinceEpoch(millis);
  const months = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec'];
  final now = DateTime.now();
  final days = DateTime(now.year, now.month, now.day).difference(DateTime(t.year, t.month, t.day)).inDays;
  if (days == 0) return 'Today';
  if (days == 1) return 'Yesterday';
  if (days < 7 && days > 0) {
    return const ['Monday', 'Tuesday', 'Wednesday', 'Thursday', 'Friday', 'Saturday', 'Sunday'][t.weekday -
        1];
  }
  return t.year == now.year ? '${t.day} ${months[t.month - 1]}' : '${t.day} ${months[t.month - 1]} ${t.year}';
}

/// 3723 -> "1 h 2 min", 754 -> "13 min"
String formatLength(int secs) {
  if (secs <= 0) return '';
  final m = (secs / 60).round();
  if (m < 60) return '${m < 1 ? 1 : m} min';
  return '${m ~/ 60} h${m % 60 > 0 ? ' ${m % 60} min' : ''}';
}

/// 61000 -> "1:01"
String formatAt(int ms) => formatDuration(ms / 1000);

String episodeMeta(PodcastEpisode e, {bool withShow = false}) => [
  if (withShow) e.showTitle,
  formatDate(e.published),
  formatLength(e.durationSecs),
  if (e.size > 200 * 1024) formatBytes(e.size),
  if (e.number > 0) e.season > 0 ? 'S${e.season} E${e.number}' : 'Episode ${e.number}',
].where((s) => s.isNotEmpty).join(' · ');
