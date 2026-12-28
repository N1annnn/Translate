import 'dart:async';
import 'dart:io';
import 'package:flutter/widgets.dart';
import 'package:path_provider/path_provider.dart';
import 'package:window_manager/window_manager.dart';
import 'app_controller.dart';
import 'core_client.dart';
import 'shell.dart';
import 'desktop_window.dart';

/// Windows / iOS 共用入口；啟動時只載入設定與畫面，不開始音訊擷取。
Future<void> main(List<String> arguments) async {
  WidgetsFlutterBinding.ensureInitialized();
  if (Platform.isWindows) {
    final native = await DesktopWindow.resolve();
    native.title = 'LiveCaption AI';
    native.minimumSize = const Size(980, 640).toNative();
    native.setSize(const Size(1240, 820).toNative(), false);
  }
  final index = arguments.indexOf('--data-dir');
  final root = index >= 0 && index + 1 < arguments.length ? arguments[index + 1] :
      Platform.environment['LIVE_CAPTION_DATA_DIR'] ?? (await getApplicationSupportDirectory()).path;
  final controller = AppController(CoreClient());
  if (Platform.isWindows) await DesktopWindow.configureDiagnostics(Directory(root).absolute.path);
  runApp(LiveCaptionApp(controller: controller, smoke: arguments.contains('--ui-smoke')));
  unawaited(controller.initialize(Directory(root).absolute.path));
}
