import 'dart:ffi';
import 'package:flutter/services.dart';
import 'package:window_manager/window_manager.dart';

/// 每個 Flutter engine 綁定自己的 HWND，字幕隱藏或關閉不會誤用主視窗。
class DesktopWindow {
  static Window? current;
  static int? handle;
  static Future<Window> resolve() async {
    if (current != null) return current!;
    final handle = await const MethodChannel('livecaption/window').invokeMethod<int>('handle');
    if (handle == null || handle == 0) throw StateError('無法取得此畫面的原生視窗');
    DesktopWindow.handle = handle;
    for (final window in WindowManager.instance.getAll()) {
      if (window.nativeObject.address == handle) return current = window;
    }
    final window = Window.createWithNativeWindow(Pointer<Void>.fromAddress(handle));
    if (window == null) throw StateError('無法綁定此畫面的原生視窗');
    if (window.nativeObject.address != handle) throw StateError('原生視窗綁定與此 engine 不符');
    return current = window;
  }
  static Future<void> configureDiagnostics(String root) async {
    try { await const MethodChannel('livecaption/window').invokeMethod<void>('diagnostics', root); } catch (_) { /* 診斷不可用不阻止程式啟動。 */ }
  }
}
