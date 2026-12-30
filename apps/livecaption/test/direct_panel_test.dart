import 'dart:convert';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:livecaption/app_controller.dart';
import 'package:livecaption/core_client.dart';
import 'package:livecaption/direct_panel.dart';

/// 驗證明確下載與授權流程；此替身不代表下載、推論或 GPU 已成功。
class DirectCore implements CoreTransport {
  final commands = <Map<String, dynamic>>[];
  @override
  Future<dynamic> request(Map<String, dynamic> command) async {
    commands.add(command);
    return jsonDecode(jsonEncode({'settings': {'localTranslationEngine': 'hy'}, 'live': {'running': false, 'captions': []}, 'offlineTranslation': {'ready': false}}));
  }
  @override
  Future<void> close() async {}
}

void main() {
  testWidgets('接受授權且明確按下下載才請求 CPU 安裝', (tester) async {
    final core = DirectCore(); final c = AppController(core);
    try {
      await c.initialize('fixture');
      await tester.pumpWidget(MaterialApp(home: Scaffold(body: SingleChildScrollView(child: DirectPanel(controller: c)))));
      final button = find.widgetWithText(FilledButton, '下載並啟用白話直譯');
      expect(tester.widget<FilledButton>(button).onPressed, isNull);
      expect(core.commands.any((v) => v['op'] == 'setupDirectTranslation' || v['op'] == 'start'), false);
      await tester.tap(find.byType(CheckboxListTile)); await tester.pumpAndSettle();
      await tester.ensureVisible(button); await tester.tap(button); await tester.pumpAndSettle();
      final request = core.commands.where((v) => v['op'] == 'setupDirectTranslation').single;
      expect(request['backend'], 'cpu'); expect(request['licenseAccepted'], true);
      expect(core.commands.any((v) => v['op'] == 'start'), false);
    } finally { c.dispose(); }
  });
}
