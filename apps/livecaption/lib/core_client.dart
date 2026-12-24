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

/// 可注入的核心邊界，正式程式一律使用 Rust；測試替身只存在測試目錄。
abstract interface class CoreTransport {
  Future<dynamic> request(Map<String, dynamic> command);
  Future<void> close();
}

/// 單一常駐 isolate 執行 FFI，不阻塞 Flutter UI，也不反覆載入動態組件。
class CoreClient implements CoreTransport {
  CoreClient({String? libraryPath, this.ownsSession = true}) : libraryPath = libraryPath ?? _defaultLibrary();
  final String libraryPath;
  final bool ownsSession;
  final Map<int, Completer<dynamic>> _pending = {};
  final Completer<SendPort> _ready = Completer<SendPort>();
  ReceivePort? _receive;
  Isolate? _worker;
  int _next = 0;
  bool _closed = false;

  /// Windows 從應用程式旁載入 DLL，iOS 使用靜態連結符號。
  static String _defaultLibrary() {
    if (Platform.isIOS || Platform.isMacOS) return '';
    return Platform.environment['LIVE_CAPTION_CORE_DLL'] ??
        '${File(Platform.resolvedExecutable).parent.path}${Platform.pathSeparator}livecaption_core.dll';
  }

  /// 每次回應以序號配對，失敗不把未完成的請求當成成功。
  Future<void> _start() async {
    _receive = ReceivePort();
    _receive!.listen((dynamic message) {
      if (message is SendPort) {
        _ready.complete(message);
      } else if (message is List && message.length == 3) {
        final id = message[0] as int;
        if (id == -1) {
          if (!_ready.isCompleted) _ready.completeError(StateError(message[2].toString()));
          return;
        }
        final pending = _pending.remove(id);
        if (message[1] == true) {
          pending?.complete(message[2]);
        } else {
          pending?.completeError(StateError(message[2].toString()));
        }
      }
    });
    _worker = await Isolate.spawn(_coreWorker, (_receive!.sendPort, libraryPath));
  }

  @override
  Future<dynamic> request(Map<String, dynamic> command) async {
    if (_closed) throw StateError('核心已關閉');
    if (_receive == null) await _start();
    final sender = await _ready.future;
    final id = ++_next;
    final result = Completer<dynamic>();
    _pending[id] = result;
    sender.send([id, jsonEncode(command)]);
    return result.future;
  }

  @override
  Future<void> close() async {
    if (_closed) return;
    try { if (_ready.isCompleted && ownsSession) await request({'op': 'stop'}); } finally {
      _closed = true;
      _worker?.kill(priority: Isolate.immediate);
      _receive?.close();
      for (final pending in _pending.values) { pending.completeError(StateError('核心已關閉')); }
      _pending.clear();
    }
  }
}

/// FFI 配置及釋放在同一 isolate 配對；輸入、輸出皆不留原生記憶體。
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
  } catch (error) {
    parent.send([-1, false, 'Rust 核心無法載入：$error']);
  }
}
