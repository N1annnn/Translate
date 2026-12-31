import 'dart:async';
import 'dart:convert';
import 'dart:ffi';
import 'dart:io';
import 'dart:isolate';
import 'package:ffi/ffi.dart';

typedef _CommandNative = Pointer<Utf8> Function(Pointer<Utf8>);
typedef _CommandDart = Pointer<Utf8> Function(Pointer<Utf8>);
typedef _FreeNative = Void Function(Pointer<Utf8>);
typedef _FreeDart = void Function(Pointer<Utf8>);

/// 正式程式使用 Rust；測試替身只驗證 UI 契約，不代表真實模型或音訊。
abstract interface class CoreTransport {
  Future<dynamic> request(Map<String, dynamic> command);
  Future<void> close();
}

/// 常駐 isolate 執行 FFI；異常退出或逾時都會結束等待中的 Future。
class CoreClient implements CoreTransport {
  CoreClient({String? libraryPath, this.ownsSession = true, this.requestTimeout = const Duration(seconds: 20)})
      : libraryPath = libraryPath ?? _defaultLibrary();
  final String libraryPath;
  final bool ownsSession;
  final Duration requestTimeout;
  final Map<int, Completer<dynamic>> _pending = {};
  final Completer<SendPort> _ready = Completer<SendPort>();
  final List<ReceivePort> _ports = [];
  Future<void>? _starting;
  Future<void>? _closing;
  Isolate? _worker;
  Object? _failure;
  int _next = 0;
  bool _closed = false;

  static String _defaultLibrary() {
    if (Platform.isIOS || Platform.isMacOS) return '';
    return Platform.environment['LIVE_CAPTION_CORE_DLL'] ??
        '${File(Platform.resolvedExecutable).parent.path}${Platform.pathSeparator}livecaption_core.dll';
  }

  /// 載入錯誤可能早於 await 到達，先註冊處理以避免未捕捉例外。
  Future<void> _start() async {
    _ready.future.ignore();
    final receive = ReceivePort(), errors = ReceivePort(), exits = ReceivePort();
    _ports.addAll([receive, errors, exits]);
    receive.listen((dynamic message) {
      if (_closed) return;
      if (message is SendPort) {
        if (!_ready.isCompleted) _ready.complete(message);
      } else if (message is List && message.length == 3) {
        final id = message[0] as int;
        if (id == -1) { _fail(StateError(message[2].toString())); return; }
        final pending = _pending.remove(id);
        if (message[1] == true) {
          pending?.complete(message[2]);
        } else {
          pending?.completeError(StateError(message[2].toString()));
        }
      }
    });
    errors.listen((_) => _fail(StateError('核心執行緒發生錯誤，請重新啟動程式並查看診斷紀錄')));
    exits.listen((_) { if (!_closed) _fail(StateError('核心執行緒已結束，請重新啟動程式')); });
    try {
      _worker = await Isolate.spawn(_coreWorker, (receive.sendPort, libraryPath), onError: errors.sendPort, onExit: exits.sendPort, errorsAreFatal: true);
    } catch (_) { _fail(StateError('無法建立核心執行緒')); }
  }

  /// 背景工作失敗不留下永遠等待的快照，介面仍可顯示錯誤。
  void _fail(Object error) {
    if (_closed || _failure != null) return;
    _failure = error;
    if (!_ready.isCompleted) _ready.completeError(error);
    for (final pending in _pending.values) { if (!pending.isCompleted) pending.completeError(error); }
    _pending.clear();
  }

  @override
  Future<dynamic> request(Map<String, dynamic> command) async {
    if (_closed) throw StateError('核心已關閉');
    if (_failure != null) throw _failure!;
    await (_starting ??= _start());
    final sender = await _ready.future.timeout(requestTimeout);
    if (_closed) throw StateError('核心已關閉');
    if (_failure != null) throw _failure!;
    final encoded = jsonEncode(command);
    final id = ++_next;
    final result = Completer<dynamic>();
    _pending[id] = result;
    sender.send([id, encoded]);
    try {
      return await result.future.timeout(requestTimeout, onTimeout: () => throw StateError('核心回應逾時，請查看診斷紀錄'));
    } finally { _pending.remove(id); }
  }

  @override
  Future<void> close() => _closing ??= _close();

  /// 關閉可重複呼叫；先停止工作階段，再釋放 isolate 與通訊埠。
  Future<void> _close() async {
    if (_closed) return;
    try {
      if (_ready.isCompleted && _failure == null && ownsSession) await request({'op': 'shutdown'});
    } catch (_) {
      // 關閉失敗不再拋出未處理的非同步例外。
    } finally {
      _closed = true;
      _worker?.kill(priority: Isolate.immediate);
      for (final port in _ports) { port.close(); }
      _ports.clear();
      if (!_ready.isCompleted) { _ready.future.ignore(); _ready.completeError(StateError('核心已關閉')); }
      for (final pending in _pending.values) { if (!pending.isCompleted) pending.completeError(StateError('核心已關閉')); }
      _pending.clear();
    }
  }
}

/// 輸入、輸出在同一 isolate 成對配置及釋放。
void _coreWorker((SendPort, String) initialization) {
  final (parent, path) = initialization;
  try {
    final library = path.isEmpty ? DynamicLibrary.process() : DynamicLibrary.open(path);
    final command = library.lookupFunction<_CommandNative, _CommandDart>('lc_command');
    final free = library.lookupFunction<_FreeNative, _FreeDart>('lc_string_free');
    final receive = ReceivePort();
    parent.send(receive.sendPort);
    receive.listen((dynamic message) {
      final id = message[0] as int;
      final input = (message[1] as String).toNativeUtf8();
      Pointer<Utf8>? output;
      try {
        output = command(input);
        if (output == nullptr) throw StateError('核心沒有回傳資料');
        final response = jsonDecode(output.toDartString()) as Map<String, dynamic>;
        parent.send([id, response['ok'] == true, response['ok'] == true ? response['data'] : response['error']]);
      } catch (error) {
        parent.send([id, false, error.toString()]);
      } finally {
        calloc.free(input);
        if (output != null && output != nullptr) free(output);
      }
    });
  } catch (_) { parent.send([-1, false, 'Rust 核心無法載入；請確認 DLL 與應用程式版本一致']); }
}
