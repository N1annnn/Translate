import 'package:file_selector/file_selector.dart';
import 'package:material_ui/material_ui.dart';
import 'app_controller.dart';

/// 沿用既有介面元件，清楚區分資料位置、連結與下載；選資料夾不開始翻譯。
class OfflinePanel extends StatelessWidget {
  const OfflinePanel({super.key, required this.controller, this.chooseDirectory});
  final AppController controller;
  final Future<String?> Function()? chooseDirectory;

  Future<void> _link() async {
    final folder = await (chooseDirectory?.call() ?? getDirectoryPath(confirmButtonText: '連結翻譯環境'));
    if (folder != null) await controller.invoke({'op': 'linkOffline', 'folder': folder}, snapshot: true);
  }

  @override
  Widget build(BuildContext context) {
    final c = controller, status = c.offlineTranslation;
    final enabled = !c.running && !c.downloading;
    return Column(crossAxisAlignment: CrossAxisAlignment.stretch, children: [
      Text(status['message']?.toString() ?? '尚未取得離線翻譯環境狀態。', style: TextStyle(height: 1.6, color: status['ready'] == true ? null : Theme.of(context).colorScheme.error)),
      const SizedBox(height: 12),
      SelectableText('目前程式資料位置：${c.state['dataDirectory'] ?? '未知'}'),
      const SizedBox(height: 12),
      const Text('已執行安裝者可連結原專案或 runtime-data 資料夾，不必重新下載。', style: TextStyle(height: 1.6)),
      const SizedBox(height: 12),
      Wrap(spacing: 12, runSpacing: 10, children: [
        OutlinedButton.icon(onPressed: enabled ? () => c.invoke({'op': 'discoverOffline'}, snapshot: true) : null,
          icon: const Icon(Icons.search), label: const Text('自動尋找已安裝環境')),
        FilledButton.icon(onPressed: enabled ? _link : null, icon: const Icon(Icons.folder_open), label: const Text('連結既有離線翻譯環境')),
      ]),
      const SizedBox(height: 18),
    ]);
  }
}
