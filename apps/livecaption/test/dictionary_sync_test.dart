import 'dart:convert';

import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:livecaption/app_controller.dart';
import 'package:livecaption/core_client.dart';
import 'package:livecaption/dictionary_sync_panel.dart';

/// 只驗證使用者操作與命令，TLS、DPAPI 與 SQLite 另有真實整合測試。
class DictionaryCore implements CoreTransport {
  final commands = <Map<String, dynamic>>[];
  bool stale = false;
  final Map<String, dynamic> data = {
    'settings': {},
    'live': {'running': false, 'captions': []},
    'offlineTranslation': {'ready': true},
    'syncReceiver': {'running': true, 'connected': true},
    'dictionaryInbox': {'id': 'fixture-batch', 'sender': '測試裝置', 'count': 2},
  };
  @override
  Future<dynamic> request(Map<String, dynamic> command) async {
    commands.add(command);
    switch (command['op']) {
      case 'dictionary':
        return [
          {
            'source': 'fixture',
            'target': '測試',
            'language': 'ko',
            'topic': '測試',
            'profile': 'fixture-profile',
          },
        ];
      case 'syncDictionaryPreview':
        return {
          'id': 'fixture-batch',
          'sender': '測試裝置',
          'preview': {
            'revision': 'fixture-revision',
            'total': 2,
            'added': 1,
            'conflicts': 1,
            'identical': 0,
            'rows': [
              {
                'kind': 'conflict',
                'incoming': {
                  'source': '측정',
                  'target': '新譯名',
                  'language': 'ko',
                  'topic': '收到的主題',
                  'profile': 'fixture-profile',
                },
                'local': {'target': '原譯名', 'topic': '舊主題'},
              },
            ],
          },
        };
      case 'syncDictionaryApply':
        if (stale) {
          throw Exception('預覽後本機字典已變更，請重新預覽再合併');
        }
        data['dictionaryInbox'] = null;
        return {'added': 1, 'updated': 0, 'kept': 1};
      case 'syncDictionaryDiscard':
        data['dictionaryInbox'] = null;
    }
    return jsonDecode(jsonEncode(data));
  }

  @override
  Future<void> close() async {}
}

void main() {
  Future<void> mount(WidgetTester tester, AppController c) async {
    await c.initialize('fixture');
    await tester.pumpWidget(
      MaterialApp(
        home: Scaffold(
          body: SingleChildScrollView(
            child: DictionarySyncPanel(controller: c),
          ),
        ),
      ),
    );
    await tester.pumpAndSettle();
  }

  testWidgets('收到字典與查看預覽不套用，確認才以保留本機策略合併', (tester) async {
    final core = DictionaryCore();
    final c = AppController(core);
    try {
      await mount(tester, c);
      expect(
        core.commands.any(
          (v) =>
              v['op'] == 'syncDictionarySend' ||
              v['op'] == 'syncDictionaryApply',
        ),
        false,
      );
      await tester.ensureVisible(find.text('預覽並合併字典'));
      await tester.tap(find.text('預覽並合併字典'));
      await tester.pumpAndSettle();
      expect(find.text('確認收到的字典'), findsOneWidget);
      expect(find.textContaining('新增 1、衝突 1'), findsOneWidget);
      expect(core.commands.any((v) => v['op'] == 'syncDictionaryApply'), false);
      await tester.tap(find.text('確認合併'));
      await tester.pumpAndSettle();
      final apply = core.commands
          .where((v) => v['op'] == 'syncDictionaryApply')
          .single;
      expect(apply['policy'], 'keepLocal');
      expect(apply['revision'], 'fixture-revision');
      expect(find.text('字典已合併：新增 1、更新 0、保留 1。'), findsOneWidget);
    } finally {
      c.dispose();
    }
  });
  testWidgets('關閉預覽保留待確認字典，捨棄不改本機字典', (tester) async {
    final core = DictionaryCore();
    final c = AppController(core);
    try {
      await mount(tester, c);
      await tester.ensureVisible(find.text('預覽並合併字典'));
      await tester.tap(find.text('預覽並合併字典'));
      await tester.pumpAndSettle();
      await tester.tap(find.text('稍後處理'));
      await tester.pumpAndSettle();
      expect(c.state['dictionaryInbox'], isNotNull);
      expect(core.commands.any((v) => v['op'] == 'syncDictionaryApply'), false);
      await tester.ensureVisible(find.text('捨棄這批字典'));
      await tester.tap(find.text('捨棄這批字典'));
      await tester.pumpAndSettle();
      expect(
        core.commands.any((v) => v['op'] == 'syncDictionaryDiscard'),
        true,
      );
      expect(core.commands.any((v) => v['op'] == 'putTerm'), false);
    } finally {
      c.dispose();
    }
  });
  testWidgets('預覽版本過期顯示錯誤且保留原批次', (tester) async {
    final core = DictionaryCore()..stale = true;
    final c = AppController(core);
    try {
      await mount(tester, c);
      await tester.ensureVisible(find.text('預覽並合併字典'));
      await tester.tap(find.text('預覽並合併字典'));
      await tester.pumpAndSettle();
      await tester.tap(find.text('確認合併'));
      await tester.pumpAndSettle();
      expect(find.textContaining('預覽後本機字典已變更'), findsOneWidget);
      expect(c.state['dictionaryInbox'], isNotNull);
    } finally {
      c.dispose();
    }
  });
  testWidgets('窄畫面可預覽與傳送，指定設定檔只在按鈕操作後送出', (tester) async {
    tester.view.physicalSize = const Size(420, 840);
    tester.view.devicePixelRatio = 1;
    final core = DictionaryCore();
    final c = AppController(core);
    try {
      await mount(tester, c);
      await tester.tap(find.byType(DropdownButtonFormField<String>));
      await tester.pumpAndSettle();
      await tester.tap(find.text('fixture-profile').last);
      await tester.pumpAndSettle();
      expect(core.commands.any((v) => v['op'] == 'syncDictionarySend'), false);
      await tester.ensureVisible(find.text('傳送字典給來源'));
      await tester.tap(find.text('傳送字典給來源'));
      await tester.pumpAndSettle();
      expect(
        core.commands
            .where((v) => v['op'] == 'syncDictionarySend')
            .single['profile'],
        'fixture-profile',
      );
      await tester.ensureVisible(find.text('預覽並合併字典'));
      await tester.tap(find.text('預覽並合併字典'));
      await tester.pumpAndSettle();
      expect(tester.takeException(), isNull);
    } finally {
      c.dispose();
      tester.view.resetPhysicalSize();
      tester.view.resetDevicePixelRatio();
    }
  });
}
