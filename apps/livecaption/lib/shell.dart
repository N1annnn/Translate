import 'dart:async';
import 'dart:convert';
import 'dart:io';
import 'package:material_ui/material_ui.dart';
import 'package:window_manager/window_manager.dart';
import 'app_controller.dart';
import 'pages.dart';
import 'subtitle_window.dart';
import 'desktop_window.dart';

/// 共用品牌、主題及資料；依視窗寬度調整桌面、平板與手機導覽。
class LiveCaptionApp extends StatelessWidget {
  const LiveCaptionApp({super.key, required this.controller, this.smoke = false});
  final AppController controller;
  final bool smoke;
  @override
  Widget build(BuildContext context) => ListenableBuilder(listenable: controller, builder: (context, _) {
    final light = controller.settings['lightTheme'] == true;
    return MaterialApp(title: 'LiveCaption AI', debugShowCheckedModeBanner: false,
      theme: ThemeData(useMaterial3: true, brightness: light ? Brightness.light : Brightness.dark,
        colorScheme: ColorScheme.fromSeed(seedColor: const Color(0xFF6878ED), brightness: light ? Brightness.light : Brightness.dark),
        scaffoldBackgroundColor: light ? const Color(0xFFF5F6FA) : const Color(0xFF10151F),
        inputDecorationTheme: const InputDecorationTheme(border: OutlineInputBorder(), contentPadding: EdgeInsets.symmetric(horizontal: 14, vertical: 12))),
      home: LiveCaptionShell(controller: controller, smoke: smoke));
  });
}

/// 主介面所有頁面連接相同 Rust 核心，不重建擷取工作階段。
class LiveCaptionShell extends StatefulWidget {
  const LiveCaptionShell({super.key, required this.controller, this.smoke = false});
  final AppController controller;
  final bool smoke;
  @override
  State<LiveCaptionShell> createState() => _LiveCaptionShellState();
}

class _LiveCaptionShellState extends State<LiveCaptionShell> with WidgetsBindingObserver {
  final subtitles = SubtitleHost();
  int selected = 0;
  bool _closing = false, _smokeStarted = false;
  ListenerId? _windowListener;
  static const labels = ['即時翻譯', '音訊來源', 'AI 模型', '字幕外觀', '專有名詞', '歷史紀錄', '效能監控', '使用量統計', '裝置連線', '系統設定', '關於程式'];
  static const icons = [Icons.closed_caption_outlined, Icons.graphic_eq, Icons.memory, Icons.format_size, Icons.translate, Icons.history, Icons.speed, Icons.receipt_long, Icons.devices, Icons.settings, Icons.info_outline];

  @override
  void initState() {
    super.initState(); WidgetsBinding.instance.addObserver(this);
    if (Platform.isWindows) {
      _windowListener = DesktopWindow.current?.addListener((event) {
        if (event is WindowCloseRequestedEvent && !_closing) { event.request.cancel(); unawaited(_close()); }
      });
    }
    widget.controller.addListener(_updated);
  }

  /// 診斷參數才逐頁渲染並退出，正式模式不自動操作或錄音。
  void _updated() {
    if (widget.smoke && widget.controller.ready && !_smokeStarted) { _smokeStarted = true; unawaited(_smoke()); }
  }
  Future<void> _smoke() async {
    final visited = <String>[];
    final errors = <String>[];
    final previous = FlutterError.onError;
    FlutterError.onError = (details) { errors.add(details.exceptionAsString()); previous?.call(details); };
    for (var index = 0; index < labels.length; index++) {
      if (!mounted) { break; }
      setState(() => selected = index);
      await Future<void>.delayed(const Duration(milliseconds: 350));
      visited.add(labels[index]);
    }
    FlutterError.onError = previous;
    Map<String, dynamic>? overlay;
    Map<String, dynamic>? mainWindow;
    var overlaySafe = !Platform.isWindows;
    if (Platform.isWindows) {
      try {
        await subtitles.show();
        overlay = await subtitles.probe();
        final mainHandle = DesktopWindow.current!.nativeObject.address;
        final visibleBefore = DesktopWindow.current!.isVisible;
        final separate = overlay['handle'] != mainHandle && mainHandle == DesktopWindow.handle;
        await subtitles.hideForProbe();
        await Future<void>.delayed(const Duration(seconds: 12));
        final visibleAfter = DesktopWindow.current!.isVisible;
        mainWindow = {'handle': mainHandle, 'visibleBeforeHide': visibleBefore, 'visibleAfterHide': visibleAfter};
        overlaySafe = separate && visibleBefore == visibleAfter;
      } catch (error) { errors.add('字幕視窗綁定測試失敗：${error.runtimeType}'); }
    }
    final root = widget.controller.state['dataDirectory'] as String;
    await File('$root${Platform.pathSeparator}flutter-ui-smoke.json').writeAsString(jsonEncode({
      'passed': errors.isEmpty && visited.length == labels.length && overlaySafe,
      'pages': visited, 'errors': errors, 'nativeCoreLoaded': widget.controller.ready,
      'coreVersion': widget.controller.state['coreVersion'], 'build': widget.controller.state['build'],
      'hardware': widget.controller.hardware, 'hardwarePlan': widget.controller.hardwarePlan,
      'offlineTranslation': widget.controller.offlineTranslation,
      'syncHost': widget.controller.state['syncHost'], 'syncReceiver': widget.controller.state['syncReceiver'],
      'recording': widget.controller.running, 'paidRequests': false,
      'overlay': overlay, 'mainWindowSurvivedOverlayHide': overlaySafe,
      'mainWindow': mainWindow,
    }));
    await widget.controller.stop();
    await _close();
  }

  /// 手機進入背景時停止未核准的背景擷取，桌面失去焦點不會中斷字幕。
  @override
  void didChangeAppLifecycleState(AppLifecycleState state) { if (Platform.isIOS && state == AppLifecycleState.paused) unawaited(widget.controller.shutdown()); }

  /// 主視窗離開前先停止來源及模型，避免隱藏後繼續錄音。
  Future<void> _close() async {
    if (_closing) return; _closing = true;
    await widget.controller.shutdown(); await subtitles.close();
    DesktopWindow.current?.close();
  }

  @override
  Widget build(BuildContext context) {
    final controller = widget.controller;
    if (!controller.ready) {
      return Scaffold(body: Center(child: Padding(padding: const EdgeInsets.all(32), child:
        controller.error.isEmpty ? const CircularProgressIndicator() : SelectableText('${controller.error}\n\n請先執行 scripts/build.ps1 建置 Rust 核心。'))));
    }
    return LayoutBuilder(builder: (context, box) {
      final wide = box.maxWidth >= 900;
      final phonePages = [0, 8, 5, 9];
      final phoneIndex = phonePages.indexOf(selected);
      return Scaffold(
        body: SafeArea(child: Row(children: [
          if (wide) NavigationRail(extended: box.maxWidth >= 1200, minExtendedWidth: 210,
            leading: const Padding(padding: EdgeInsets.symmetric(vertical: 22), child: Icon(Icons.subtitles, size: 32)),
            selectedIndex: selected, onDestinationSelected: (index) => setState(() => selected = index),
            destinations: [for (var i = 0; i < labels.length; i++) NavigationRailDestination(icon: Icon(icons[i]), label: Text(labels[i]))]),
          if (wide) const VerticalDivider(width: 1),
          Expanded(child: Column(children: [
            Padding(padding: EdgeInsets.fromLTRB(wide ? 30 : 20, 24, wide ? 30 : 20, 12), child: Row(children: [
            Expanded(child: Column(crossAxisAlignment: CrossAxisAlignment.start, children: [
                Text(labels[selected], style: Theme.of(context).textTheme.headlineMedium?.copyWith(fontWeight: FontWeight.w600)),
                const SizedBox(height: 4), const Text('LiveCaption AI · 免費本機模式', style: TextStyle(fontSize: 12)),
              ])),
              if (controller.running) FilledButton.tonalIcon(onPressed: controller.busy ? null : controller.stop, icon: const Icon(Icons.stop), label: const Text('停止')),
            ])),
            if (controller.error.isNotEmpty) Container(width: double.infinity, margin: const EdgeInsets.symmetric(horizontal: 24), padding: const EdgeInsets.all(12),
              color: Theme.of(context).colorScheme.errorContainer, child: SelectableText(controller.error, style: TextStyle(color: Theme.of(context).colorScheme.onErrorContainer))),
            Expanded(child: SingleChildScrollView(padding: EdgeInsets.fromLTRB(wide ? 30 : 20, 12, wide ? 30 : 20, 24),
              child: FeaturePage(key: ValueKey(selected), index: selected, controller: controller, subtitles: subtitles, onNavigate: (index) => setState(() => selected = index)))),
            Container(width: double.infinity, padding: const EdgeInsets.symmetric(horizontal: 24, vertical: 12),
              decoration: BoxDecoration(border: Border(top: BorderSide(color: Theme.of(context).dividerColor.withValues(alpha: .2)))),
              child: Text('${controller.live['status'] ?? ''}   ·   等待 ${controller.live['queued'] ?? 0} 段', style: Theme.of(context).textTheme.bodySmall)),
          ])),
        ])),
        bottomNavigationBar: wide ? null : NavigationBar(selectedIndex: phoneIndex < 0 ? 3 : phoneIndex,
          onDestinationSelected: (index) => setState(() => selected = phonePages[index]),
          destinations: [for (final page in phonePages) NavigationDestination(icon: Icon(icons[page]), label: labels[page])]),
      );
    });
  }

  @override
  void dispose() { widget.controller.removeListener(_updated); WidgetsBinding.instance.removeObserver(this); if (_windowListener != null) DesktopWindow.current?.removeListener(_windowListener!); super.dispose(); }
}
