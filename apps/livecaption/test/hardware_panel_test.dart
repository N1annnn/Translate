import 'dart:convert';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:livecaption/app_controller.dart';
import 'package:livecaption/core_client.dart';
import 'package:livecaption/hardware_panel.dart';

/// UI 能力資料為測試注入，只驗證顯示與操作，不代表真實 GPU 測量。
class HardwareCore implements CoreTransport {
  HardwareCore({bool gpu = false}) {
    state['hardware'] = {'cpuName': 'fixture CPU', 'logicalCpus': 12, 'memoryBytes': 16 * 1024 * 1024 * 1024,
      'cudaDevices': gpu ? [{'name': 'fixture RTX 3070'}] : <Map>[], 'notes': <String>[], 'cudaDriverVersion': gpu ? 12040 : null};
    state['hardwarePlan'] = {'recommended': {'backend': gpu ? 'cuda' : 'cpu', 'model': gpu ? 'base' : 'tiny'},
      'applied': {'backend': 'cpu', 'model': 'tiny', 'segmentSeconds': 1.5, 'cpuThreads': 4}, 'message': 'fixture selection'};
  }
  final Map<String, dynamic> state = {'settings': <String, dynamic>{'autoHardware': true}, 'live': {'running': false, 'captions': <Map<String, dynamic>>[]}, 'downloadBusy': false};
  final commands = <Map<String, dynamic>>[];
  @override
  Future<dynamic> request(Map<String, dynamic> command) async {
    commands.add(command);
    if (command['op'] == 'settings') (state['settings'] as Map).addAll(command['changes'] as Map);
    return jsonDecode(jsonEncode(state));
  }
  @override
  Future<void> close() async {}
}

Widget panel(AppController c) => MaterialApp(home: Scaffold(body: SingleChildScrollView(child: HardwarePanel(controller: c))));

void main() {
  testWidgets('CPU 設定可切為手動，不啟動下載或擷取', (tester) async {
    final core = HardwareCore();
    final controller = AppController(core);
    try {
      await controller.initialize('fixture'); await tester.pumpWidget(panel(controller));
      expect(find.textContaining('硬體建議：CPU／tiny'), findsOneWidget);
      expect(find.textContaining('未偵測到可列舉'), findsOneWidget);
      await tester.tap(find.byType(Switch)); await tester.pumpAndSettle();
      expect(core.commands.any((v) => v['op'] == 'settings'), true, reason: jsonEncode(core.commands));
      expect(controller.settings['autoHardware'], false, reason: jsonEncode(core.commands));
      expect(core.commands.any((v) => v['op'] == 'setupSpeech' || v['op'] == 'start'), false);
    } finally { controller.dispose(); }
  });

  testWidgets('GPU 建議與目前 CPU 設定分開，重新偵測只查詢核心', (tester) async {
    final core = HardwareCore(gpu: true);
    final c = AppController(core);
    try {
      await c.initialize('fixture'); await tester.pumpWidget(panel(c));
      expect(find.textContaining('硬體建議：CUDA／base'), findsOneWidget);
      expect(find.textContaining('目前啟動設定：cpu／tiny'), findsOneWidget);
      await tester.ensureVisible(find.text('重新偵測硬體')); await tester.tap(find.text('重新偵測硬體')); await tester.pump();
      expect(core.commands.any((v) => v['op'] == 'refreshHardware'), true);
      expect(core.commands.any((v) => v['op'] == 'setupSpeech' || v['op'] == 'start'), false);
    } finally { c.dispose(); }
  });
}
