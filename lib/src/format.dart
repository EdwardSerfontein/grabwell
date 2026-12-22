String formatBytes(num bytes) {
  if (bytes <= 0) return '';
  const units = ['B', 'KB', 'MB', 'GB', 'TB'];
  var value = bytes.toDouble();
  var unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit++;
  }
  final digits = value >= 100 || unit == 0 ? 0 : 1;
  return '${value.toStringAsFixed(digits)} ${units[unit]}';
}

String formatSpeed(double bps) => bps > 0 ? '${formatBytes(bps)}/s' : '';

String formatDuration(num? seconds) {
  if (seconds == null || seconds < 0) return '';
  final s = seconds.round();
  final h = s ~/ 3600;
  final m = (s % 3600) ~/ 60;
  final sec = s % 60;
  String two(int v) => v.toString().padLeft(2, '0');
  return h > 0 ? '$h:${two(m)}:${two(sec)}' : '$m:${two(sec)}';
}

String formatEta(int seconds) =>
    seconds > 0 ? '${formatDuration(seconds)} left' : '';

/// "1:23", "01:02:03", "90" or "1m30s" -> seconds. Null when empty or unreadable.
double? parseClock(String text) {
  final t = text.trim();
  if (t.isEmpty) return null;
  final hms = RegExp(r'^(?:(\d+)h)?\s*(?:(\d+)m)?\s*(?:(\d+(?:\.\d+)?)s)?$');
  final m = hms.firstMatch(t);
  if (m != null && (m.group(1) ?? m.group(2) ?? m.group(3)) != null) {
    return (int.tryParse(m.group(1) ?? '0') ?? 0) * 3600 +
        (int.tryParse(m.group(2) ?? '0') ?? 0) * 60 +
        (double.tryParse(m.group(3) ?? '0') ?? 0);
  }
  final parts = t.split(':');
  if (parts.length > 3) return null;
  var total = 0.0;
  for (final p in parts) {
    final v = double.tryParse(p.trim());
    if (v == null || v < 0) return null;
    total = total * 60 + v;
  }
  return total;
}

/// 1234567 -> "1.2M"
String formatCount(num? n) {
  if (n == null) return '';
  if (n >= 1e9) return '${(n / 1e9).toStringAsFixed(1)}B';
  if (n >= 1e6) return '${(n / 1e6).toStringAsFixed(1)}M';
  if (n >= 1e3) return '${(n / 1e3).toStringAsFixed(n >= 1e4 ? 0 : 1)}K';
  return n.toString();
}

/// Milliseconds since epoch -> "just now", "5 min ago", "Yesterday 14:05", "3 Dec 2026".
String formatWhen(int? millis) {
  if (millis == null || millis <= 0) return '';
  final t = DateTime.fromMillisecondsSinceEpoch(millis);
  final now = DateTime.now();
  final diff = now.difference(t);
  String two(int v) => v.toString().padLeft(2, '0');
  final clock = '${two(t.hour)}:${two(t.minute)}';
  if (diff.inMinutes < 1) return 'just now';
  if (diff.inHours < 1) return '${diff.inMinutes} min ago';
  final today = DateTime(now.year, now.month, now.day);
  final day = DateTime(t.year, t.month, t.day);
  if (day == today) return 'Today $clock';
  if (today.difference(day).inDays == 1) return 'Yesterday $clock';
  const months = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec'];
  return '${t.day} ${months[t.month - 1]} ${t.year}';
}

/// Language code -> readable name for the common ones ("en" -> "English").
String languageName(String code) {
  const names = {
    'af': 'Afrikaans', 'ar': 'Arabic', 'bn': 'Bengali', 'zh': 'Chinese',
    'zh-Hans': 'Chinese (Simplified)', 'zh-Hant': 'Chinese (Traditional)',
    'cs': 'Czech', 'da': 'Danish', 'nl': 'Dutch', 'en': 'English',
    'en-GB': 'English (UK)', 'en-US': 'English (US)', 'fi': 'Finnish',
    'fr': 'French', 'de': 'German', 'de-DE': 'German', 'el': 'Greek',
    'he': 'Hebrew', 'hi': 'Hindi', 'hu': 'Hungarian', 'id': 'Indonesian',
    'it': 'Italian', 'ja': 'Japanese', 'ko': 'Korean', 'ms': 'Malay',
    'no': 'Norwegian', 'nb': 'Norwegian', 'pl': 'Polish', 'pt': 'Portuguese',
    'pt-BR': 'Portuguese (Brazil)', 'pt-PT': 'Portuguese (Portugal)',
    'ro': 'Romanian', 'ru': 'Russian', 'es': 'Spanish',
    'es-419': 'Spanish (Latin America)', 'es-ES': 'Spanish (Spain)',
    'sw': 'Swahili', 'sv': 'Swedish', 'ta': 'Tamil', 'th': 'Thai',
    'tr': 'Turkish', 'uk': 'Ukrainian', 'ur': 'Urdu', 'vi': 'Vietnamese',
    'xh': 'Xhosa', 'zu': 'Zulu',
  };
  return names[code] ?? code;
}
