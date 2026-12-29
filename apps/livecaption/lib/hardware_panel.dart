import 'package:material_ui/material_ui.dart';
import 'app_controller.dart';

/// 顯示真實能力、建議與啟動設定；偵測結果不當成已測量的推論速度。
class HardwarePanel extends StatelessWidget {
  const HardwarePanel({super.key, required this.controller});
  final AppController controller;

  @override
  Widget build(BuildContext context) {
    final c = controller, hardware = c.hardware, plan = c.hardwarePlan;
    final recommended = Map<String, dynamic>.from(plan['recommended'] as Map? ?? {});
    final applied = Map<String, dynamic>.from(plan['applied'] as Map? ?? {});
    final memory = ((hardware['memoryBytes'] as num? ?? 0) / (1024 * 1024 * 1024)).toStringAsFixed(1);
    final devices = (hardware['cudaDevices'] as List? ?? []).cast<Map>();
    final enabled = !c.running && !c.downloading;
    final automatic = c.settings['autoHardware'] == true;
    Widget detail(String text) => Padding(padding: const EdgeInsets.only(bottom: 12), child: Text(text, style: const TextStyle(height: 1.6)));
    return Column(crossAxisAlignment: CrossAxisAlignment.stretch, children: [
      Text('硬體與低延遲設定', style: Theme.of(context).textTheme.titleLarge),
      SwitchListTile.adaptive(contentPadding: EdgeInsets.zero, title: const Text('依硬體自動選擇引擎與低延遲設定'),
        subtitle: const Text('開啟程式及開始前重新偵測；關閉後可手動調整。'), value: automatic,
        onChanged: enabled ? (value) => c.save({'autoHardware': value}) : null),
      detail('${hardware['cpuName'] ?? '偵測中'} · ${hardware['logicalCpus'] ?? '?'} 執行緒 · 記憶體 $memory GB'),
      detail(devices.isEmpty ? '未偵測到可列舉的 NVIDIA CUDA 裝置。' : 'NVIDIA：${devices.map((d) => d['name']).join('、')}\nCUDA 驅動 API 版本：${hardware['cudaDriverVersion'] ?? '未知'}（不代表 Toolkit 已安裝）'),
      for (final note in hardware['notes'] as List? ?? []) detail(note.toString()),
      detail('硬體建議：${recommended['backend'] == 'cuda' ? 'CUDA' : 'CPU'}／${recommended['model'] ?? '偵測中'}\n目前啟動設定：${applied['backend'] ?? '未知'}／${applied['model'] ?? '未知'} · 分段 ${applied['segmentSeconds'] ?? '?'} 秒 · CPU ${applied['cpuThreads'] ?? '?'} 執行緒'),
      detail(plan['message']?.toString() ?? '尚未取得硬體設定。'),
      if (c.live['hardwareFallback'] != null) detail(c.live['hardwareFallback'].toString()),
      detail('本次載入引擎：${c.live['speechDevice'] ?? '未載入'}；翻譯：${c.live['translationDevice'] ?? '未載入'}'),
      Align(alignment: Alignment.centerLeft, child: OutlinedButton.icon(onPressed: enabled ? () => c.invoke({'op': 'refreshHardware'}, snapshot: true) : null,
        icon: const Icon(Icons.refresh), label: const Text('重新偵測硬體'))),
      const SizedBox(height: 16),
    ]);
  }
}
