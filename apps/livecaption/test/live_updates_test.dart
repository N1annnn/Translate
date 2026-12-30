import 'dart:convert';
import 'package:flutter_test/flutter_test.dart';
import 'package:livecaption/app_controller.dart';
import 'package:livecaption/core_client.dart';

/// 僅注入 UI 狀態，不代表真實辨識、翻譯品質或裝置測量。
class StateCore implements CoreTransport {
  Map<String, dynamic> state = {'settings': <String, dynamic>{}, 'live': {'running': false, 'captions': <Map<String, dynamic>>[], 'preview': null}};
  final operations = <String>[];
  @override
  Future<dynamic> request(Map<String, dynamic> command) async {
    operations.add(command['op'] as String);
    if (command['op'] == 'start') (state['live'] as Map)['running'] = true;
    if (command['op'] == 'stop') (state['live'] as Map)['running'] = false;
    return jsonDecode(jsonEncode(state));
  }
  @override
  Future<void> close() async {}
}

Map<String, dynamic> caption(int sequence, String translation) => {'sessionId': 'unit', 'sequence': sequence, 'source': 'unit source', 'translation': translation};

void main() {
  test('串流暫譯持續替換同一段，僅定稿送出完成事件', () async {
    final core = StateCore(); final c = AppController(core); final completed = <int>[];
    c.captionListeners.add((value) => completed.add(value['sequence'] as int));
    try {
      await c.initialize('unit');
      (core.state['live'] as Map)['preview'] = caption(1, '');
      (core.state['live'] as Map)['translationPreview'] = caption(1, '請');
      await c.refresh(); expect(c.displayCaptions.single['translation'], '請'); expect(c.displayCaptions.single['partial'], true); expect(completed, isEmpty);
      (core.state['live'] as Map)['translationPreview'] = caption(1, '請稍等');
      await c.refresh(); expect(c.displayCaptions.single['translation'], '請稍等'); expect(c.captions, isEmpty);
      (core.state['live'] as Map)['captions'] = [caption(1, '請稍等一下。')];
      await c.refresh(); await c.refresh(); expect(c.displayCaptions.single['translation'], '請稍等一下。'); expect(c.displayCaptions.single['partial'], isNull); expect(completed, [1]);
    } finally { c.dispose(); }
  });
  test('原文立即出現，譯文更新不重送完成事件', () async {
    final core = StateCore(); final controller = AppController(core);
    final completed = <int>[];
    controller.captionListeners.add((value) => completed.add(value['sequence'] as int));
    try {
      await controller.initialize('unit-test');
      (core.state['live'] as Map)['preview'] = caption(1, '');
      await controller.refresh();
      expect(controller.displayCaptions.single['translation'], '');
      expect(controller.captions, isEmpty); expect(completed, isEmpty);
      (core.state['live'] as Map)['captions'] = [caption(1, '已完成')];
      (core.state['live'] as Map)['preview'] = caption(2, '');
      await controller.refresh(); await controller.refresh();
      expect(controller.displayCaptions.length, 2); expect(completed, [1]);
      (core.state['live'] as Map)['captions'] = [caption(1, '已完成'), caption(2, '第二段')];
      (core.state['live'] as Map)['preview'] = null;
      await controller.refresh(); expect(completed, [1, 2]);
    } finally { controller.dispose(); }
  });

  test('快速連按只啟動一次，錯誤狀態仍可更新', () async {
    final core = StateCore(); final controller = AppController(core);
    try {
      await controller.initialize('unit-test');
      await Future.wait([controller.toggle(), controller.toggle()]);
      expect(core.operations.where((op) => op == 'start').length, 1);
      (core.state['live'] as Map)['running'] = false;
      (core.state['live'] as Map)['error'] = 'unit provider failure';
      await controller.refresh(); expect(controller.running, isFalse);
      expect(controller.live['error'], 'unit provider failure');
    } finally { controller.dispose(); }
  });

  test('真正 isolate 載入失敗會結束請求，close 可重複呼叫', () async {
    final core = CoreClient(libraryPath: 'missing-livecaption-unit-library.dll', ownsSession: false, requestTimeout: const Duration(seconds: 3));
    await expectLater(core.request({'op': 'snapshot'}), throwsStateError);
    await core.close(); await core.close();
  });

  test('尚未啟動就 close 不產生未處理的 Future 錯誤', () async {
    final core = CoreClient(ownsSession: false);
    await core.close(); await expectLater(core.request({'op': 'snapshot'}), throwsStateError);
  });
}
