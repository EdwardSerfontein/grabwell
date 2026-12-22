import 'package:material_ui/material_ui.dart';

import '../format.dart';
import '../rust/api/types.dart';

/// Lets the user tick which videos of a playlist to download.
class PlaylistPicker extends StatefulWidget {
  const PlaylistPicker({super.key, required this.entries, required this.initial});

  final List<PlaylistEntry> entries;
  final Set<int> initial;

  @override
  State<PlaylistPicker> createState() => _PlaylistPickerState();
}

class _PlaylistPickerState extends State<PlaylistPicker> {
  late final Set<int> _picked = {...widget.initial};
  String _filter = '';

  @override
  Widget build(BuildContext context) {
    final q = _filter.toLowerCase();
    final shown = widget.entries
        .where((e) => q.isEmpty || e.title.toLowerCase().contains(q))
        .toList();
    return AlertDialog(
      title: Text('Choose videos (${_picked.length} of ${widget.entries.length})'),
      content: SizedBox(
        width: 640,
        height: 480,
        child: Column(
          children: [
            Row(
              children: [
                Expanded(
                  child: TextField(
                    autofocus: true,
                    decoration: const InputDecoration(
                        prefixIcon: Icon(Icons.filter_list),
                        hintText: 'Filter by title',
                        isDense: true,
                        border: OutlineInputBorder()),
                    onChanged: (v) => setState(() => _filter = v),
                  ),
                ),
                const SizedBox(width: 8),
                TextButton(
                  onPressed: () => setState(() => _picked.addAll(shown.map((e) => e.index))),
                  child: Text(q.isEmpty ? 'All' : 'Tick shown'),
                ),
                TextButton(
                  onPressed: () =>
                      setState(() => _picked.removeAll(shown.map((e) => e.index))),
                  child: Text(q.isEmpty ? 'None' : 'Untick shown'),
                ),
              ],
            ),
            const SizedBox(height: 8),
            Expanded(
              child: ListView.builder(
                itemCount: shown.length,
                itemBuilder: (_, i) {
                  final e = shown[i];
                  return CheckboxListTile(
                    dense: true,
                    value: _picked.contains(e.index),
                    onChanged: (v) => setState(() =>
                        v == true ? _picked.add(e.index) : _picked.remove(e.index)),
                    title: Text('${e.index}. ${e.title}',
                        maxLines: 1, overflow: TextOverflow.ellipsis),
                    subtitle: Text([
                      if (e.uploader != null) e.uploader!,
                      if (e.durationSecs != null) formatDuration(e.durationSecs),
                    ].join(' · ')),
                    controlAffinity: ListTileControlAffinity.leading,
                  );
                },
              ),
            ),
          ],
        ),
      ),
      actions: [
        TextButton(onPressed: () => Navigator.pop(context), child: const Text('Cancel')),
        FilledButton(
          onPressed: _picked.isEmpty ? null : () => Navigator.pop(context, _picked),
          child: Text('Use ${_picked.length}'),
        ),
      ],
    );
  }
}
