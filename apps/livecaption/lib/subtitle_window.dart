import 'core_client.dart';

/// Windows 懸浮字幕由 Rust 原生視窗承接，避免建立第二個 Flutter engine。
class SubtitleHost {
  CoreClient? _core;
  CoreClient get _transport => _core ??= CoreClient(ownsSession: false);

  Future<void> show() async { await _transport.request({'op': 'overlayShow'}); }

  /// 關閉字幕只釋放字幕視窗，主辨識工作階段保持由主控制器管理。
  Future<void> close() async {
    final core = _core;
    _core = null;
    if (core == null) return;
    try { await core.request({'op': 'overlayClose'}); } finally { await core.close(); }
  }

  /// UI 診斷讀取真正 HWND 與視窗狀態，不建立測試字幕。
  Future<Map<String, dynamic>> probe() async =>
      Map<String, dynamic>.from(await _transport.request({'op': 'overlayInfo'}) as Map);

  Future<void> hideForProbe() async { await _transport.request({'op': 'overlayHide'}); }
}
