import 'dart:async';
import 'dart:io';
import 'package:flutter/widgets.dart';
import 'package:desktop_multi_window/desktop_multi_window.dart';
import 'package:path_provider/path_provider.dart';
import 'package:window_manager/window_manager.dart';
import 'app_controller.dart';
import 'core_client.dart';
import 'shell.dart';
import 'subtitle_window.dart';

/// Windows / iOS 共用入口；啟動時只載入設定與畫面，不開始音訊擷取。
Future<void> main(List<String> arguments) async {
  WidgetsFlutterBinding.ensureInitialized();
  if (Platform.isWindows) {
    final window = await WindowController.fromCurrentEngine();
    if (window.arguments == 'subtitle') {
      await windowManager.ensureInitialized();
      runApp(const SubtitleWindow());
      return;
    }
    await windowManager.ensureInitialized();
    await windowManager.setTitle('LiveCaption AI');
    await windowManager.setMinimumSize(const Size(980, 640));
    await windowManager.setSize(const Size(1240, 820));
    await windowManager.setPreventClose(true);
  }
  final index = arguments.indexOf('--data-dir');
  final root = index >= 0 && index + 1 < arguments.length ? arguments[index + 1] :
      Platform.environment['LIVE_CAPTION_DATA_DIR'] ?? (await getApplicationSupportDirectory()).path;
  final controller = AppController(CoreClient());
  runApp(LiveCaptionApp(controller: controller, smoke: arguments.contains('--ui-smoke')));
  unawaited(controller.initialize(Directory(root).absolute.path));
}
