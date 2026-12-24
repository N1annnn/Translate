import 'dart:async';
import 'package:material_ui/material_ui.dart';
import 'package:window_manager/window_manager.dart';
import 'package:desktop_multi_window/desktop_multi_window.dart';
import 'core_client.dart';

/// 建立單一桌面字幕子視窗，iOS 使用 App 內字幕而不呼叫此入口。
class SubtitleHost {
  WindowController? _window;
  Future<void> show() async {
    if (_window != null) {
      try { await _window!.show(); return; } catch (_) { _window = null; }
    }
    _window = await WindowController.create(WindowConfiguration(hiddenAtLaunch: true, arguments: 'subtitle'));
  }
  Future<void> close() async {
    try { await _window?.invokeMethod<void>('window_close'); } catch (_) { /* 視窗可能已關閉。 */ }
    _window = null;
  }
}

/// 字幕視窗只讀主核心，關閉它不停止主視窗的音訊工作階段。
class SubtitleWindow extends StatefulWidget {
  const SubtitleWindow({super.key});
  @override
  State<SubtitleWindow> createState() => _SubtitleWindowState();
}
class _SubtitleWindowState extends State<SubtitleWindow> with WindowListener {
  final _core = CoreClient(ownsSession: false);
  Timer? _poll;
  Timer? _hide;
  Map<String, dynamic> _settings = {};
  Map<String, dynamic>? _caption;
  String _key = '';
  bool _visible = false, _refreshing = false, _configured = false;

  @override
  void initState() {
    super.initState();
    windowManager.addListener(this);
    unawaited(_initialize());
  }

  /// 使用不啟用焦點的透明工具視窗，尺寸由使用者設定恢復。
  Future<void> _initialize() async {
    final window = await WindowController.fromCurrentEngine();
    await window.setWindowMethodHandler((call) async { if (call.method == 'window_close') await windowManager.destroy(); });
    await windowManager.setTitle('LiveCaption AI 字幕');
    await windowManager.setAsFrameless();
    await windowManager.setBackgroundColor(Colors.transparent);
    await windowManager.setSkipTaskbar(true);
    await windowManager.setAlwaysOnTop(true);
    await windowManager.setMinimumSize(const Size(300, 90));
    await windowManager.setSize(const Size(960, 180));
    await windowManager.center();
    _poll = Timer.periodic(const Duration(milliseconds: 250), (_) => _refresh());
    await _refresh();
  }

  /// 最新字幕才重新計時，沒有內容時隱藏，不播放任何音訊。
  Future<void> _refresh() async {
    if (_refreshing || !mounted) return;
    _refreshing = true;
    try {
      final data = Map<String, dynamic>.from(await _core.request({'op': 'snapshot'}) as Map);
      final settings = Map<String, dynamic>.from(data['settings'] as Map);
      final captions = (data['live'] as Map)['captions'] as List;
      final locked = settings['overlayLocked'] == true;
      await windowManager.setResizable(!locked && settings['clickThrough'] != true);
      await windowManager.setIgnoreMouseEvents(settings['clickThrough'] == true, forward: true);
      if (!_configured) {
        final bounds = settings['overlayBounds'] as List? ?? [];
        if (bounds.length == 4) await windowManager.setBounds(Rect.fromLTWH((bounds[0] as num).toDouble(), (bounds[1] as num).toDouble(), (bounds[2] as num).toDouble(), (bounds[3] as num).toDouble()));
        _configured = true;
      }
      await _core.request({'op': 'configureOverlay', 'clickThrough': settings['clickThrough'] == true});
      if (settings['overlayEnabled'] != true || (data['live'] as Map)['running'] != true) {
        if (_visible) { _visible = false; await windowManager.hide(); }
      } else if (captions.isNotEmpty) {
        final caption = Map<String, dynamic>.from(captions.last as Map);
        final key = '${caption['sessionId']}:${caption['sequence']}';
        if (_key != key) {
          _key = key; _caption = caption; _visible = true;
          await windowManager.show(inactive: true);
          _hide?.cancel();
          _hide = Timer(Duration(milliseconds: ((settings['subtitleSeconds'] as num) * 1000).round()), () { if (mounted) { setState(() => _visible = false); unawaited(windowManager.hide()); } });
        }
      }
      if (mounted) setState(() => _settings = settings);
    } catch (_) { /* 主視窗退出後不產生任何字幕或重新啟動擷取。 */ }
    finally { _refreshing = false; }
  }

  /// 儲存實際邏輯座標，支援包含負座標的多螢幕桌面。
  Future<void> _saveBounds() async {
    if (!_configured) return;
    final b = await windowManager.getBounds();
    await _core.request({'op': 'settings', 'changes': {'overlayBounds': [b.left, b.top, b.width, b.height]}});
  }
  @override
  void onWindowMoved() => unawaited(_saveBounds());
  @override
  void onWindowResized() => unawaited(_saveBounds());

  @override
  Widget build(BuildContext context) {
    final source = _caption?['source']?.toString() ?? '';
    final target = _caption?['translation']?.toString() ?? '';
    final font = (_settings['fontFamily'] as String?)?.isEmpty == false ? _settings['fontFamily'] as String : null;
    final lines = (_settings['subtitleLines'] as num?)?.toInt() ?? 3;
    Widget text(String value, double size, Color color) => Text(value, textAlign: TextAlign.center, maxLines: lines, overflow: TextOverflow.ellipsis,
        style: TextStyle(fontFamily: font, fontSize: size, color: color, height: 1.3, shadows: const [Shadow(blurRadius: 3, color: Colors.black, offset: Offset(1, 1))]));
    return MaterialApp(debugShowCheckedModeBanner: false, home: Material(color: Colors.transparent,
      child: AnimatedOpacity(duration: const Duration(milliseconds: 180), opacity: _visible ? 1 : 0,
        child: GestureDetector(onPanStart: (_) { if (_settings['overlayLocked'] != true) unawaited(windowManager.startDragging()); },
          child: Container(padding: const EdgeInsets.all(16), alignment: Alignment.center,
            decoration: BoxDecoration(color: Colors.black.withValues(alpha: (_settings['backgroundOpacity'] as num?)?.toDouble() ?? .7), borderRadius: BorderRadius.circular(12)),
            child: Column(mainAxisSize: MainAxisSize.min, children: [
              if (_settings['bilingual'] != false) text(source, (_settings['sourceFontSize'] as num?)?.toDouble() ?? 20, _color(_settings['sourceColor'], const Color(0xFFB8C7DF))),
              text(target, (_settings['fontSize'] as num?)?.toDouble() ?? 32, _color(_settings['textColor'], Colors.white)),
            ]))))));
  }

  /// 無效色碼回到可見的預設色，不讓設定使字幕消失。
  Color _color(dynamic value, Color fallback) => Color(int.tryParse(value?.toString().replaceFirst('#', 'FF') ?? '', radix: 16) ?? fallback.toARGB32());

  @override
  void dispose() { _poll?.cancel(); _hide?.cancel(); windowManager.removeListener(this); unawaited(_core.close()); super.dispose(); }
}
