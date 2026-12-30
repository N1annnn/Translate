import 'package:material_ui/material_ui.dart';
import 'app_controller.dart';
import 'offline_panel.dart';

/// 直譯模型須明確確認授權並操作下載，已安裝者可以只連結本機檔案。
class DirectPanel extends StatefulWidget {
  const DirectPanel({super.key, required this.controller});
  final AppController controller;
  @override
  State<DirectPanel> createState() => _DirectPanelState();
}

class _DirectPanelState extends State<DirectPanel> {
  bool accepted = false;
  String backend = 'cpu';
  @override
  Widget build(BuildContext context) {
    final c = widget.controller;
    final idle = !c.running && !c.downloading;
    final confirmed = accepted || c.settings['hyLicenseAccepted'] == true;
    return Column(crossAxisAlignment: CrossAxisAlignment.stretch, children: [
      const Text('HY-MT1.5-1.8B：韓文直接翻譯成白話繁中，支援逐字暫譯與句尾修正。Built with Tencent HY。\n模型約 1.13 GB；CPU 引擎約 28 MB。實際字幕速度與品質仍需依內容測試。', style: TextStyle(height: 1.6)),
      const SizedBox(height: 12),
      const SelectableText('官方自訂授權不涵蓋歐盟、英國、韓國，使用前請閱讀完整授權：\nhttps://huggingface.co/tencent/HY-MT1.5-1.8B-GGUF/blob/main/License.txt'),
      CheckboxListTile(contentPadding: EdgeInsets.zero, title: const Text('我已閱讀授權，且使用地點在允許區域'), value: confirmed,
        onChanged: idle ? (value) async { setState(() => accepted = value == true); if (c.settings['hyLicenseAccepted'] == true && value == false) await c.save({'hyLicenseAccepted': false}); } : null),
      DropdownButtonFormField<String>(initialValue: backend, decoration: const InputDecoration(labelText: '要安裝的直譯引擎'),
        items: const [DropdownMenuItem(value: 'cpu', child: Text('CPU（通用）')), DropdownMenuItem(value: 'cuda', child: Text('NVIDIA CUDA（額外約 0.8 GB，含 CPU 備援）'))],
        onChanged: idle ? (value) => setState(() => backend = value ?? 'cpu') : null),
      const SizedBox(height: 12),
      Wrap(spacing: 12, runSpacing: 10, children: [
        FilledButton.icon(onPressed: idle && confirmed ? () => c.invoke({'op': 'setupDirectTranslation', 'backend': backend, 'licenseAccepted': true}, snapshot: true) : null,
          icon: const Icon(Icons.download), label: const Text('下載並啟用白話直譯')),
        OutlinedButton(onPressed: idle && confirmed ? () async { await c.save({'hyLicenseAccepted': true}); if (c.error.isEmpty) await c.invoke({'op': 'discoverOffline'}, snapshot: true); } : null,
          child: const Text('確認授權並尋找已安裝模型')),
      ]),
      const SizedBox(height: 16),
      if (c.settings['hyLicenseAccepted'] == true) OfflinePanel(controller: c),
    ]);
  }
}
