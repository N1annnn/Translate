import 'dart:convert';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:livecaption/app_controller.dart';
import 'package:livecaption/core_client.dart';
import 'package:livecaption/offline_panel.dart';

/// UI 狀態為替身；真正檔案連結及備份由 Rust 整合測試驗證。
class OfflineCore implements CoreTransport {
  final Map<String, dynamic> state = {'settings': <String, dynamic>{}, 'live': {'running': false, 'captions': <Map>[]},
    'dataDirectory': 'fixture appdata', 'offlineTranslation': {'ready': false, 'message': 'fixture missing environment'}};
  final commands = <Map<String, dynamic>>[];
  @override
  Future<dynamic> request(Map<String, dynamic> command) async {
    commands.add(command);
    if (command['op'] == 'linkOffline') state['offlineTranslation'] = {'ready': true, 'message': 'fixture linked'};
    return jsonDecode(jsonEncode(state));
  }
  @override
  Future<void> close() async {}
}

void main() {
  testWidgets('初始化自動尋找，選取資料夾只連結既有環境', (tester) async {
    final core = OfflineCore(); final controller = AppController(core);
    try {
      await controller.initialize('fixture');
      expect(core.commands.any((v) => v['op'] == 'discoverOffline'), true);
      await tester.pumpWidget(MaterialApp(home: Scaffold(body: OfflinePanel(controller: controller, chooseDirectory: () async => 'C:/fixture/runtime-data'))));
      expect(find.textContaining('fixture appdata'), findsOneWidget);
      await tester.tap(find.text('連結既有離線翻譯環境')); await tester.pumpAndSettle();
      expect(core.commands.where((v) => v['op'] == 'linkOffline').single['folder'], 'C:/fixture/runtime-data');
      expect(controller.offlineTranslation['ready'], true);
      expect(core.commands.any((v) => v['op'] == 'setupSpeech' || v['op'] == 'start'), false);
    } finally { controller.dispose(); }
  });
  testWidgets('取消資料夾選擇不改設定', (tester) async {
    final core = OfflineCore(); final c = AppController(core);
    try {
      await c.initialize('fixture');
      await tester.pumpWidget(MaterialApp(home: Scaffold(body: OfflinePanel(controller: c, chooseDirectory: () async => null))));
      await tester.tap(find.text('連結既有離線翻譯環境')); await tester.pumpAndSettle();
      expect(core.commands.any((v) => v['op'] == 'linkOffline'), false);
    } finally { c.dispose(); }
  });
}
