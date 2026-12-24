import 'package:material_ui/material_ui.dart';

import '../app_state.dart';
import '../format.dart';
import '../rust/api/types.dart';

const _podcastChecks = <(int, String)>[
  (1, 'Every hour'),
  (3, 'Every 3 hours'),
  (6, 'Every 6 hours'),
  (24, 'Once a day'),
  (0, 'Only when I ask'),
];

const _speedLimits = <(int, String)>[
  (0, 'Unlimited'),
  (256, '256 KB/s'),
  (512, '512 KB/s'),
  (1024, '1 MB/s'),
  (2048, '2 MB/s'),
  (5120, '5 MB/s'),
  (10240, '10 MB/s'),
];

const _browsers = <(String, String)>[
  ('', "Don't sign in"),
  ('firefox', 'Firefox'),
  ('chrome', 'Chrome'),
  ('edge', 'Edge'),
  ('brave', 'Brave'),
  ('opera', 'Opera'),
  ('vivaldi', 'Vivaldi'),
  ('chromium', 'Chromium'),
];

const _subtitleDefaults = <String>[
  '', 'en', 'af', 'zu', 'xh', 'es', 'fr', 'de', 'pt', 'it', 'nl', 'ar', 'hi', 'ja', 'ko', 'zh',
];

class SettingsDialog extends StatelessWidget {
  const SettingsDialog({super.key, required this.state});

  final AppState state;

  @override
  Widget build(BuildContext context) {
    return ListenableBuilder(
      listenable: state,
      builder: (context, _) {
        final s = state.settings;
        final text = Theme.of(context).textTheme;
        Widget heading(String t) => Padding(
              padding: const EdgeInsets.only(top: 18, bottom: 6),
              child: Text(t, style: text.titleSmall),
            );
        Widget toggle(String title, String subtitle, bool value, AppSettings Function(bool) apply) =>
            SwitchListTile(
              dense: true,
              contentPadding: EdgeInsets.zero,
              title: Text(title),
              subtitle: Text(subtitle),
              value: value,
              onChanged: (v) => state.saveSettings(apply(v)),
            );

        return AlertDialog(
          title: const Text('Settings'),
          content: SizedBox(
            width: 560,
            child: SingleChildScrollView(
              child: Column(
                mainAxisSize: MainAxisSize.min,
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  heading('Saving'),
                  Row(
                    children: [
                      const Icon(Icons.folder_outlined, size: 18),
                      const SizedBox(width: 8),
                      Expanded(child: Text(s.outputDir, overflow: TextOverflow.ellipsis)),
                      TextButton(
                          onPressed: () => state.open(s.outputDir), child: const Text('Open')),
                      OutlinedButton(
                          onPressed: state.chooseOutputDir, child: const Text('Change…')),
                    ],
                  ),
                  heading('Speed'),
                  Text('Downloads at the same time: ${s.maxConcurrent}'),
                  Slider(
                    value: s.maxConcurrent.toDouble(),
                    min: 1,
                    max: 8,
                    divisions: 7,
                    label: '${s.maxConcurrent}',
                    onChanged: (v) =>
                        state.saveSettings(s.copyWith(maxConcurrent: v.round())),
                  ),
                  Row(
                    children: [
                      const Expanded(
                        child: Text('Speed limit per download\n'
                            'Leaves bandwidth for browsing and calls.'),
                      ),
                      DropdownButton<int>(
                        value: _speedLimits.any((e) => e.$1 == s.speedLimitKbps)
                            ? s.speedLimitKbps
                            : 0,
                        items: [
                          for (final (v, label) in _speedLimits)
                            DropdownMenuItem(value: v, child: Text(label)),
                        ],
                        onChanged: (v) =>
                            state.saveSettings(s.copyWith(speedLimitKbps: v ?? 0)),
                      ),
                    ],
                  ),
                  heading('Sign-in'),
                  Row(
                    children: [
                      const Expanded(
                        child: Text('Use sign-in from\n'
                            'For age-restricted, members-only or "not a bot" checks. '
                            'Reads that browser\'s cookies on this PC only.'),
                      ),
                      DropdownButton<String>(
                        value: _browsers.any((e) => e.$1 == s.cookiesBrowser)
                            ? s.cookiesBrowser
                            : '',
                        items: [
                          for (final (v, label) in _browsers)
                            DropdownMenuItem(value: v, child: Text(label)),
                        ],
                        onChanged: (v) =>
                            state.saveSettings(s.copyWith(cookiesBrowser: v ?? '')),
                      ),
                    ],
                  ),
                  heading('Defaults for new downloads'),
                  Row(
                    children: [
                      const Expanded(
                        child: Text('Subtitles\nAdded to videos when the language is available.'),
                      ),
                      DropdownButton<String>(
                        value: _subtitleDefaults.contains(s.subtitleLang) ? s.subtitleLang : '',
                        items: [
                          for (final l in _subtitleDefaults)
                            DropdownMenuItem(
                                value: l, child: Text(l.isEmpty ? 'None' : languageName(l))),
                        ],
                        onChanged: (v) =>
                            state.saveSettings(s.copyWith(subtitleLang: v ?? '')),
                      ),
                    ],
                  ),
                  toggle('Skip sponsor segments (YouTube)',
                      'Cuts sponsor messages and self-promotion marked by SponsorBlock users.',
                      s.removeSponsors, (v) => s.copyWith(removeSponsors: v)),
                  heading('Podcasts'),
                  Row(
                    children: [
                      const Expanded(
                        child: Text('Look for new episodes\n'
                            'While Reelstow is open. New episodes download if the show is set to.'),
                      ),
                      DropdownButton<int>(
                        value: _podcastChecks.any((e) => e.$1 == s.podcastCheckHours)
                            ? s.podcastCheckHours
                            : 3,
                        items: [
                          for (final (v, label) in _podcastChecks)
                            DropdownMenuItem(value: v, child: Text(label)),
                        ],
                        onChanged: (v) =>
                            state.saveSettings(s.copyWith(podcastCheckHours: v ?? 3)),
                      ),
                    ],
                  ),
                  heading('Convenience'),
                  toggle('Offer copied links', 'Shows a bar to analyze a link you copy anywhere.',
                      s.watchClipboard, (v) => s.copyWith(watchClipboard: v)),
                  toggle('Notify when a download finishes', 'A Windows notification; click it to see the file.',
                      s.notifyOnFinish, (v) => s.copyWith(notifyOnFinish: v)),
                  toggle('Keep yt-dlp and Deno up to date',
                      'Checks twice a day. Sites change often (YouTube needs both), and new versions keep up.',
                      s.autoUpdateTools, (v) => s.copyWith(autoUpdateTools: v)),
                  Row(
                    children: [
                      Expanded(child: heading('Download tools')),
                      TextButton.icon(
                        onPressed:
                            state.installingTools ? null : () => state.installTools(force: true),
                        icon: const Icon(Icons.system_update_alt, size: 18),
                        label: Text(state.installingTools ? 'Updating…' : 'Update all now'),
                      ),
                    ],
                  ),
                  for (final t in state.tools)
                    ListTile(
                      dense: true,
                      contentPadding: EdgeInsets.zero,
                      leading: Icon(t.installed ? Icons.check_circle : Icons.error_outline,
                          color: t.installed ? Colors.green : Colors.orange),
                      title: Text(t.name),
                      subtitle: Text(t.installed ? (t.version ?? 'installed') : 'not installed'),
                    ),
                ],
              ),
            ),
          ),
          actions: [
            TextButton(onPressed: () => Navigator.pop(context), child: const Text('Close')),
          ],
        );
      },
    );
  }
}
