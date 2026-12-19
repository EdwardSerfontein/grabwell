import 'package:material_ui/material_ui.dart';

import '../app_state.dart';
import '../rust/api/types.dart';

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
        return AlertDialog(
          title: const Text('Settings'),
          content: SizedBox(
            width: 520,
            child: Column(
              mainAxisSize: MainAxisSize.min,
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text('Download folder', style: text.labelLarge),
                const SizedBox(height: 6),
                Row(
                  children: [
                    Expanded(
                        child: Text(s.outputDir,
                            overflow: TextOverflow.ellipsis)),
                    TextButton(
                        onPressed: () => state.open(s.outputDir),
                        child: const Text('Open')),
                    OutlinedButton(
                        onPressed: state.chooseOutputDir,
                        child: const Text('Change…')),
                  ],
                ),
                const SizedBox(height: 20),
                Text('Downloads at the same time: ${s.maxConcurrent}',
                    style: text.labelLarge),
                Slider(
                  value: s.maxConcurrent.toDouble(),
                  min: 1,
                  max: 8,
                  divisions: 7,
                  label: '${s.maxConcurrent}',
                  onChanged: (v) => state.saveSettings(AppSettings(
                      outputDir: s.outputDir, maxConcurrent: v.round())),
                ),
                const SizedBox(height: 12),
                Row(
                  children: [
                    Text('Download tools', style: text.labelLarge),
                    const Spacer(),
                    TextButton.icon(
                      onPressed: state.installingTools
                          ? null
                          : () => state.installTools(force: true),
                      icon: const Icon(Icons.system_update_alt, size: 18),
                      label: Text(state.installingTools
                          ? 'Updating…'
                          : 'Update all'),
                    ),
                  ],
                ),
                for (final t in state.tools)
                  ListTile(
                    dense: true,
                    contentPadding: EdgeInsets.zero,
                    leading: Icon(
                        t.installed ? Icons.check_circle : Icons.error_outline,
                        color: t.installed ? Colors.green : Colors.orange),
                    title: Text(t.name),
                    subtitle: Text(t.installed
                        ? (t.version ?? 'installed')
                        : 'not installed'),
                  ),
              ],
            ),
          ),
          actions: [
            TextButton(
                onPressed: () => Navigator.pop(context),
                child: const Text('Close')),
          ],
        );
      },
    );
  }
}
