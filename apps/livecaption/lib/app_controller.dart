import 'dart:async';
import 'package:flutter/foundation.dart';
import 'core_client.dart';

/// 所有畫面共用真實核心狀態；輪詢有重入保護，避免背景請求堆積。
class AppController extends ChangeNotifier {
  AppController(this.core);
  final CoreTransport core;
  Map<String, dynamic> state = {};
  String error = '';
  bool ready = false;
  bool busy = false;
  bool _refreshing = false;
  bool _disposed = false;
  Timer? _timer;
  final List<void Function(Map<String, dynamic>)> captionListeners = [];
  final Map<String, int> _lastSequences = {};

  Map<String, dynamic> get settings => Map<String, dynamic>.from(state['settings'] as Map? ?? {});
  Map<String, dynamic> get live => Map<String, dynamic>.from(state[state['captionSource'] == 'remote' ? 'receivedLive' : 'live'] as Map? ?? {});
  Map<String, dynamic> get syncHost => Map<String, dynamic>.from(state['syncHost'] as Map? ?? {});
  Map<String, dynamic> get syncReceiver => Map<String, dynamic>.from(state['syncReceiver'] as Map? ?? {});
  bool get receiving => syncReceiver['running'] == true;
  Map<String, dynamic> get hardware => Map<String, dynamic>.from(state['hardware'] as Map? ?? {});
  Map<String, dynamic> get hardwarePlan => Map<String, dynamic>.from(state['hardwarePlan'] as Map? ?? {});
  Map<String, dynamic> get offlineTranslation => Map<String, dynamic>.from(state['offlineTranslation'] as Map? ?? {});
  bool get running => (state['live'] as Map?)?['running'] == true;
  bool get downloading => state['downloadBusy'] == true;
  List<Map<String, dynamic>> get captions => (live['captions'] as List? ?? []).map((e) => Map<String, dynamic>.from(e as Map)).toList();
  /// 待翻譯原文立即顯示，完成譯文後替換；完成事件只發布真正的譯文。
  List<Map<String, dynamic>> get displayCaptions {
    final result = captions;
    final preview = live['preview'];
    if (preview is Map && !result.any((c) => c['sessionId'] == preview['sessionId'] && c['sequence'] == preview['sequence'])) result.add({...Map<String, dynamic>.from(preview), 'partial': true});
    final translation = live['translationPreview'];
    if (translation is Map && !captions.any((c) => c['sessionId'] == translation['sessionId'] && c['sequence'] == translation['sequence'])) {
      final index = result.indexWhere((c) => c['sessionId'] == translation['sessionId'] && c['sequence'] == translation['sequence']);
      final draft = {...Map<String, dynamic>.from(translation), 'partial': true};
      if (index >= 0) { result[index] = draft; } else { result.add(draft); }
    }
    result.sort((a, b) => (a['sequence'] as int).compareTo(b['sequence'] as int));
    return result;
  }

  /// 初始化並連結可找到的既有翻譯環境，不自動啟動錄音、下載或區域網路。
  Future<void> initialize(String root) async {
    try {
      final data = await core.request({'op': 'init', 'root': root});
      if (_disposed) return;
      _accept(data);
      if (offlineTranslation['ready'] != true) {
        try { final linked = await core.request({'op': 'discoverOffline'}); if (_disposed) return; _accept(linked); }
        catch (exception) { error = exception.toString(); }
      }
      ready = true;
      _timer = Timer.periodic(const Duration(milliseconds: 160), (_) => refresh());
    } catch (exception) { error = exception.toString(); }
    if (!_disposed) notifyListeners();
  }

  /// 更新狀態並只廣播新的字幕，重新整理不造成字幕重送。
  void _accept(dynamic data) {
    if (_disposed) return;
    state = Map<String, dynamic>.from(data as Map);
    for (final caption in captions) {
      final session = caption['sessionId'] as String;
      final sequence = caption['sequence'] as int;
      if (sequence <= (_lastSequences[session] ?? 0)) continue;
      _lastSequences[session] = sequence;
      for (final listener in List.of(captionListeners)) { listener(caption); }
    }
    if (_lastSequences.length > 50) _lastSequences.remove(_lastSequences.keys.first);
  }

  /// 同一時間只允許一個快照請求，模型工作不堵塞 UI 更新。
  Future<void> refresh() async {
    if (_refreshing || !ready || _disposed) return;
    _refreshing = true;
    try { _accept(await core.request({'op': 'snapshot'})); } catch (exception) { error = exception.toString(); }
    finally { _refreshing = false; if (!_disposed) notifyListeners(); }
  }

  /// 共用操作錯誤顯示，不把失敗當成成功狀態。
  Future<dynamic> invoke(Map<String, dynamic> command, {bool snapshot = false}) async {
    error = '';
    try {
      final data = await core.request(command);
      if (snapshot) _accept(data);
      if (!_disposed) notifyListeners();
      return data;
    } catch (exception) {
      error = exception.toString();
      if (!_disposed) notifyListeners();
      return null;
    }
  }

  /// 設定由 Rust 驗證後原子保存，各平台採相同格式。
  Future<void> save(Map<String, dynamic> changes) async { await invoke({'op': 'settings', 'changes': changes}, snapshot: true); }

  /// 防止快速連按建立重複工作階段。
  Future<void> toggle() async {
    if (busy || !ready) return;
    busy = true; notifyListeners();
    await invoke({'op': receiving ? 'syncDisconnect' : running ? 'stop' : 'start'}, snapshot: true);
    busy = false; if (!_disposed) notifyListeners();
  }

  /// 明確停止會關閉本工作階段的音訊與模型，不變更其他程式。
  Future<void> stop() async { if (ready) { if (receiving) await invoke({'op': 'syncDisconnect'}, snapshot: true); await invoke({'op': 'stop'}, snapshot: true); } }
  /// 離開程式時一併停止傳送與接收，不留下區網監聽。
  Future<void> shutdown() async { if (ready) await invoke({'op': 'shutdown'}, snapshot: true); }

  /// 外部頁面透過公開方法回報錯誤，不直接呼叫受保護的通知方法。
  void reportError(String message) { error = message; if (!_disposed) notifyListeners(); }

  @override
  void dispose() { _disposed = true; _timer?.cancel(); unawaited(core.close().catchError((Object _) {})); super.dispose(); }
}
