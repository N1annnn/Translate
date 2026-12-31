import 'dart:convert';

import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:livecaption/app_controller.dart';
import 'package:livecaption/core_client.dart';
import 'package:livecaption/device_sync_panel.dart';

/// 畫面／命令測試替身；真正 TLS 交換由 Rust localhost 整合測試驗證。
class SyncCore implements CoreTransport {
  final commands = <Map<String, dynamic>>[];
  final Map<String, dynamic> data = {
    'settings': {'deviceName': 'fixture', 'saveHistory': false},
    'live': {'running': false, 'captions': []},
    'receivedLive': {'running': true, 'captions': []},
    'captionSource': 'local',
    'offlineTranslation': {'ready': true},
    'syncAddresses': ['127.0.0.1'],
    'syncHost': null,
    'syncReceiver': null,
  };
  @override
  Future<dynamic> request(Map<String, dynamic> command) async {
    commands.add(command);
    switch (command['op']) {
      case 'syncHostStart':
        data['syncHost'] = {
          'running': true,
          'address': '127.0.0.1',
          'port': 12345,
          'fingerprint': 'synthetic fixture',
          'pending': [],
          'peers': [],
        };
      case 'syncHostStop':
        data['syncHost'] = null;
      case 'syncInvitation':
        return {'invitation': 'synthetic-invitation-not-a-real-credential'};
      case 'syncApprove':
        (data['syncHost'] as Map)['pending'] = [];
      case 'syncConnect':
        data['syncReceiver'] = {
          'running': true,
          'connected': false,
          'awaitingApproval': true,
          'status': '等待來源裝置核准配對',
        };
        data['captionSource'] = 'remote';
      case 'syncDisconnect':
        data['syncReceiver'] = null;
      case 'dictionary':
        return [];
      case 'syncReconnect':
        data['syncReceiver'] = {
          'running': true,
          'connected': false,
          'status': '正在以已記住配對連線',
        };
    }
    return jsonDecode(jsonEncode(data));
  }

  @override
  Future<void> close() async {}
}

void main() {
  testWidgets('已記住來源只列出不自動重連，使用者按重連後才使用保存授權', (tester) async {
    final core = SyncCore();
    final c = AppController(core);
    core.data['pairing'] = {
      'supported': true,
      'peers': [],
      'sources': [
        {
          'id': 'fixture-pinned-source',
          'name': 'fixture',
          'address': '192.168.1.5',
          'port': 51060,
          'fingerprint': 'fixture-fingerprint',
        },
      ],
    };
    try {
      await c.initialize('fixture');
      await tester.pumpWidget(
        MaterialApp(
          home: Scaffold(
            body: SingleChildScrollView(
              child: DeviceSyncPanel(controller: c, onViewCaptions: () {}),
            ),
          ),
        ),
      );
      await tester.pumpAndSettle();
      expect(
        core.commands.any(
          (v) => v['op'] == 'syncReconnect' || v['op'] == 'syncHostStart',
        ),
        false,
      );
      await tester.ensureVisible(find.text('重連'));
      await tester.tap(find.text('重連'));
      await tester.pumpAndSettle();
      expect(
        core.commands.where((v) => v['op'] == 'syncReconnect').single['id'],
        'fixture-pinned-source',
      );
      expect(
        core.commands.any(
          (v) => v['op'] == 'syncConnect' || v['op'] == 'start',
        ),
        false,
      );
    } finally {
      c.dispose();
    }
  });
  testWidgets('顯示頁面不開放監聽，傳送與核准必須各自操作', (tester) async {
    final core = SyncCore();
    final controller = AppController(core);
    try {
      await controller.initialize('fixture');
      await tester.pumpWidget(
        MaterialApp(
          home: Scaffold(
            body: SingleChildScrollView(
              child: DeviceSyncPanel(
                controller: controller,
                onViewCaptions: () {},
              ),
            ),
          ),
        ),
      );
      expect(
        core.commands.any(
          (v) => v['op'] == 'syncHostStart' || v['op'] == 'syncConnect',
        ),
        false,
      );
      await tester.ensureVisible(find.text('開啟字幕傳送'));
      await tester.tap(find.text('開啟字幕傳送'));
      await tester.pumpAndSettle();
      expect(
        core.commands
            .where((v) => v['op'] == 'syncHostStart')
            .single['address'],
        '127.0.0.1',
      );
      expect(core.commands.any((v) => v['op'] == 'syncInvitation'), false);
      await tester.ensureVisible(find.text('產生一次性配對邀請'));
      await tester.tap(find.text('產生一次性配對邀請'));
      await tester.pumpAndSettle();
      expect(find.text('複製配對邀請'), findsOneWidget);
      (core.data['syncHost'] as Map)['pending'] = [
        {'id': 'fixture-request', 'name': '另一台 fixture'},
      ];
      await controller.refresh();
      await tester.pumpAndSettle();
      expect(core.commands.any((v) => v['op'] == 'syncApprove'), false);
      await tester.ensureVisible(find.text('核准'));
      await tester.tap(find.text('核准'));
      await tester.pumpAndSettle();
      expect(
        core.commands.where((v) => v['op'] == 'syncApprove').single['allow'],
        true,
      );
      expect(
        core.commands.any(
          (v) => v['op'] == 'start' || v['op'] == 'setupSpeech',
        ),
        false,
      );
    } finally {
      controller.dispose();
    }
  });

  test('接收畫面使用遠端字幕，停止接收不啟動本機模型', () async {
    final core = SyncCore();
    final c = AppController(core);
    core.data['captionSource'] = 'remote';
    core.data['syncReceiver'] = {'running': true, 'connected': true};
    (core.data['receivedLive'] as Map)['captions'] = [
      {
        'sessionId': 'synthetic-remote',
        'sequence': 1,
        'source': 'fixture source',
        'translation': '遠端測試字幕',
      },
    ];
    try {
      await c.initialize('fixture');
      expect(c.receiving, true);
      expect(c.running, false);
      expect(c.displayCaptions.single['translation'], '遠端測試字幕');
      await c.toggle();
      expect(core.commands.last['op'], 'syncDisconnect');
      expect(core.commands.any((v) => v['op'] == 'start'), false);
      expect(c.settings['saveHistory'], false);
    } finally {
      c.dispose();
    }
  });

  testWidgets('窄畫面可貼上邀請等待核准，不顯示不存在的已連線狀態', (tester) async {
    tester.view.physicalSize = const Size(420, 840);
    tester.view.devicePixelRatio = 1;
    final core = SyncCore();
    final c = AppController(core);
    try {
      await c.initialize('fixture');
      await tester.pumpWidget(
        MaterialApp(
          home: Scaffold(
            body: SingleChildScrollView(
              child: DeviceSyncPanel(controller: c, onViewCaptions: () {}),
            ),
          ),
        ),
      );
      await tester.enterText(
        find.byType(TextField).last,
        'synthetic-invitation-not-a-real-credential',
      );
      await tester.ensureVisible(find.text('連線並等待來源核准'));
      await tester.tap(find.text('連線並等待來源核准'));
      await tester.pumpAndSettle();
      expect(core.commands.where((v) => v['op'] == 'syncConnect').length, 1);
      expect(c.syncReceiver['connected'], false);
      expect(find.text('等待來源裝置核准配對'), findsOneWidget);
      expect(core.commands.any((v) => v['op'] == 'start'), false);
    } finally {
      c.dispose();
      tester.view.resetPhysicalSize();
      tester.view.resetDevicePixelRatio();
    }
  });
}
