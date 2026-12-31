import 'dart:convert';
import 'dart:io';
import 'package:material_ui/material_ui.dart';
import 'package:flutter/services.dart';
import 'package:file_selector/file_selector.dart';
import 'app_controller.dart';
import 'hardware_panel.dart';
import 'offline_panel.dart';
import 'direct_panel.dart';
import 'device_sync_panel.dart';
import 'subtitle_window.dart';

/// 各功能頁只提供已接入的動作，未完成的能力使用說明文字。
class FeaturePage extends StatefulWidget {
  const FeaturePage({super.key, required this.index, required this.controller, required this.subtitles, required this.onNavigate});
  final int index;
  final AppController controller;
  final SubtitleHost subtitles;
  final void Function(int) onNavigate;
  @override
  State<FeaturePage> createState() => _FeaturePageState();
}

class _FeaturePageState extends State<FeaturePage> {
  final query = TextEditingController(), day = TextEditingController(), session = TextEditingController();
  final termSource = TextEditingController(), termTarget = TextEditingController(), termLanguage = TextEditingController(text: 'ko'), termProfile = TextEditingController(text: 'NMIXX');
  List<Map<String, dynamic>>? rows;
  List<Map<String, dynamic>>? devices;
  String model = 'tiny';
  String runtime = 'cpu';
  Map<String, dynamic>? editing;
  AppController get c => widget.controller;
  Map<String, dynamic> get s => c.settings;
  bool get automaticHardware => s['autoHardware'] == true;
  static const managedSettings = {'speechBackend', 'translationDevice', 'localServerPath', 'localModelPath', 'cpuThreads', 'segmentSeconds', 'silenceSeconds', 'overlapSeconds', 'queueLimit'};

  @override
  void initState() { super.initState(); runtime = s['speechBackend'] as String? ?? 'cpu'; if (widget.index == 1) _loadDevices(); if (widget.index == 4 || widget.index == 5) _loadRows(); }

  /// 裝置與資料表來自 Rust 真實查詢，不建立展示資料。
  Future<void> _loadDevices() async { final data = await c.invoke({'op': 'devices'}); if (mounted && data is List) setState(() => devices = data.map((e) => Map<String, dynamic>.from(e as Map)).toList()); }
  Future<void> _loadRows() async {
    final data = await c.invoke(widget.index == 4 ? {'op': 'dictionary'} : {'op': 'history', 'query': query.text, 'day': day.text, 'session': session.text});
    if (mounted && data is List) setState(() => rows = data.map((e) => Map<String, dynamic>.from(e as Map)).toList());
  }

  /// 一般說明、設定與操作使用一致間距，保留清楚資訊層級。
  Widget note(String text) => Padding(padding: const EdgeInsets.only(bottom: 16), child: Text(text, style: Theme.of(context).textTheme.bodyMedium?.copyWith(height: 1.6)));
  Widget field(String label, String key, {bool numeric = false}) => Padding(padding: const EdgeInsets.only(bottom: 14), child: TextFormField(
    enabled: !managedSettings.contains(key) || (!automaticHardware && !c.running && !c.downloading),
    key: ValueKey('$key:${s[key]}'), initialValue: s[key]?.toString() ?? '', decoration: InputDecoration(labelText: label, helperText: '按 Enter 保存'),
    keyboardType: numeric ? TextInputType.number : TextInputType.text,
    onFieldSubmitted: (value) { final number = num.tryParse(value); if (!numeric || number != null) c.save({key: numeric ? number : value}); }));
  Widget check(String text, String key) => SwitchListTile.adaptive(contentPadding: EdgeInsets.zero, title: Text(text), value: s[key] == true, onChanged: (value) async {
    await c.save({key: value});
    if (key == 'overlayEnabled' && value && (c.running || c.receiving)) {
      try { await widget.subtitles.show(); } catch (_) { c.reportError('原生字幕視窗無法開啟，請查看主畫面字幕與診斷紀錄。'); }
    }
  });
  Widget choice(String label, String key, Map<String, String> values) => Padding(padding: const EdgeInsets.only(bottom: 16), child: DropdownButtonFormField<String>(
    key: ValueKey('$key:${s[key]}'), initialValue: values.containsKey(s[key]) ? s[key] as String : values.keys.first,
    decoration: InputDecoration(labelText: label), items: values.entries.map((e) => DropdownMenuItem(value: e.key, child: Text(e.value))).toList(), onChanged: managedSettings.contains(key) && (automaticHardware || c.running || c.downloading) ? null : (value) { if (value != null) c.save({key: value}); }));
  Widget section(String title) => Padding(padding: const EdgeInsets.only(top: 14, bottom: 16), child: Text(title, style: Theme.of(context).textTheme.titleLarge));

  @override
  Widget build(BuildContext context) => Column(crossAxisAlignment: CrossAxisAlignment.stretch, children: switch (widget.index) {
    0 => _live(), 1 => _audio(), 2 => _models(), 3 => _appearance(), 4 => _dictionary(), 5 => _history(),
    6 => _performance(), 7 => _usage(), 8 => _devices(), 9 => _settings(), _ => _about(),
  });

  /// 即時頁只有擷取後的字幕與波形，空白狀態明確說明設定步驟。
  List<Widget> _live() => [
    note(c.state['captionSource'] == 'remote' ? '正在顯示另一台裝置傳來的文字字幕；這台不擷取音訊、不執行辨識或翻譯模型。' : '將正在播放的內容，轉為看得懂的繁體中文字幕。'),
    Wrap(spacing: 12, runSpacing: 10, children: [
      FilledButton.icon(onPressed: c.busy ? null : () async {
        await c.toggle();
        if (c.running && Platform.isWindows && s['overlayEnabled'] == true) {
          try { await widget.subtitles.show(); } catch (_) { c.reportError('字幕子視窗無法開啟，主畫面仍可顯示字幕。'); }
        }
      }, icon: Icon(c.running || c.receiving ? Icons.stop : Icons.play_arrow), label: Text(c.receiving ? '停止接收' : c.running ? '停止翻譯' : '開始本機翻譯')),
      OutlinedButton.icon(onPressed: () => widget.onNavigate(2), icon: const Icon(Icons.memory), label: const Text('設定 AI 模型')),
    ]),
    const SizedBox(height: 22),
    note(c.state['captionSource'] == 'remote' ? '字幕來源：${c.syncReceiver['host'] ?? '先前接收的內容'}\n${c.syncReceiver['status'] ?? '接收已停止'}。顯示的模型與延遲資料屬於來源端，未量測跨裝置延遲。' : '辨識：whisper.cpp（本機）　翻譯：${s['translationProvider'] == 'local' ? s['localTranslationEngine'] == 'hy' ? 'HY-MT 白話直譯（本機）' : 'Argos＋OpenCC（本機）' : '僅辨識原文'}\n來源：${s['sourceLanguage']}　目標：繁體中文（台灣）'),
    SizedBox(height: 88, child: CustomPaint(painter: _Waveform((c.live['waveform'] as List? ?? []).map((e) => (e as num).toDouble()).toList(), Theme.of(context).colorScheme.primary))),
    if (Platform.isWindows) check('顯示桌面字幕', 'overlayEnabled'),
    if (c.state['captionSource'] != 'remote') check('保存完成字幕的文字歷史（不保存音訊或暫譯）', 'saveHistory'),
    if (c.state['captionSource'] == 'remote') note('接收字幕只顯示在本次工作階段，不寫入本機文字歷史。'),
    if (c.state['captionSource'] != 'remote' && s['saveHistory'] != true) note('文字歷史目前關閉；關閉程式後將無法回查本次原文與譯文。'),
    if (c.displayCaptions.isEmpty) Padding(padding: const EdgeInsets.symmetric(vertical: 35), child: note(c.state['captionSource'] == 'remote' ? '尚未收到新字幕。請確認來源端已核准配對，並開始翻譯。' : c.offlineTranslation['ready'] == true ? '模型檔案已連結。按「開始本機翻譯」才會載入模型與擷取播放裝置。' : '尚無字幕。首次使用請到「AI 模型」準備辨識與離線翻譯環境。\n開始前不會擷取音訊，也不會產生付費請求。')),
    if (c.live['error'] != null) note('工作階段已停止：${c.live['error']}\n資料目錄的 diagnostics 資料夾保留不含字幕的階段與退出碼。'),
    for (final caption in c.displayCaptions.reversed.take(10)) Container(margin: const EdgeInsets.only(bottom: 16), padding: const EdgeInsets.all(18),
      decoration: BoxDecoration(color: Theme.of(context).colorScheme.surfaceContainerLow, borderRadius: BorderRadius.circular(12)),
      child: Column(crossAxisAlignment: CrossAxisAlignment.start, children: [
        Text('${(caption['startSeconds'] as num).toStringAsFixed(1)}s · ${caption['language']}${caption['partial'] == true ? ' · 暫譯，可隨句尾修正' : ''}', style: Theme.of(context).textTheme.labelSmall),
        const SizedBox(height: 6), SelectableText(caption['source'].toString(), style: Theme.of(context).textTheme.bodyMedium),
        const SizedBox(height: 10), SelectableText(caption['translation'].toString().isEmpty ? '翻譯中…' : caption['translation'].toString(), style: Theme.of(context).textTheme.titleLarge?.copyWith(height: 1.5)),
      ])),
  ];

  List<Widget> _audio() => [
    note(Platform.isWindows ? 'WASAPI Loopback 直接擷取所選裝置正在播放的音訊，不需要麥克風。設定在下一次開始時生效。' : '此平台尚未接入原生麥克風或 ReplayKit 擷取。'),
    if (devices != null && devices!.isNotEmpty) choice('播放裝置', 'audioDeviceId', {for (final d in devices!) d['id'] as String: d['name'] as String}),
    Align(alignment: Alignment.centerLeft, child: OutlinedButton.icon(onPressed: _loadDevices, icon: const Icon(Icons.refresh), label: const Text('重新整理裝置'))),
    const SizedBox(height: 20), note('預設裝置切換或中斷時會嘗試恢復。指定應用程式擷取與專用神經 VAD 尚未實作；背景音樂及多人說話仍可能影響辨識品質。'),
  ];

  List<Widget> _models() => [
    note('免費本機模式不需要 API Key。模型第一次需要下載，準備完成後可離線辨識與翻譯。'),
    HardwarePanel(controller: c),
    choice('來源語言', 'sourceLanguage', {'auto': '自動辨識', 'ko': '韓文', 'ja': '日文', 'en': '英文', 'zh': '中文'}),
    choice('翻譯引擎', 'translationProvider', {'local': '免費本機翻譯', 'source': '僅辨識原文（不翻譯）'}),
    choice('本機翻譯模型', 'localTranslationEngine', {'hy': 'HY-MT 白話直譯（建議韓文）', 'argos': 'Argos 舊版轉譯'}),
    check('低延遲辨識／HY 暫譯逐步修正（停止後切換）', 'speechRealtime'),
    Align(alignment: Alignment.centerLeft, child: OutlinedButton(onPressed: c.running || c.downloading ? null : () => c.save({'sourceLanguage': 'ko', 'speechRealtime': true}), child: const Text('套用韓文即時設定'))),
    section('本機語音辨識'),
    if (automaticHardware) note('安裝硬體建議：${c.hardwarePlan['recommended']?['backend'] ?? 'cpu'}／${c.hardwarePlan['recommended']?['model'] ?? 'tiny'}。CUDA 安裝會一併準備 CPU／tiny 備援；只在按下安裝後下載。'),
    if (!automaticHardware) ...[
    DropdownButtonFormField<String>(initialValue: runtime, decoration: const InputDecoration(labelText: '要安裝的辨識引擎'),
      items: const [DropdownMenuItem(value: 'cpu', child: Text('CPU（通用）')), DropdownMenuItem(value: 'cuda', child: Text('NVIDIA CUDA 12.4（引擎約 640 MB）'))],
      onChanged: c.running || c.downloading ? null : (value) { if (value != null) setState(() => runtime = value); }),
    const SizedBox(height: 12),
    DropdownButtonFormField<String>(initialValue: model, decoration: const InputDecoration(labelText: '下載多語言模型'),
      items: ['tiny', 'base', 'small', 'medium', 'large-v3'].map((value) => DropdownMenuItem(value: value, child: Text(value))).toList(), onChanged: c.running || c.downloading ? null : (value) { if (value != null) setState(() => model = value); }),
    ],
    const SizedBox(height: 12), Align(alignment: Alignment.centerLeft, child: FilledButton.icon(onPressed: c.downloading || c.running ? null : () => c.invoke({'op': 'setupSpeech', 'model': model, 'runtime': automaticHardware ? 'auto' : runtime}, snapshot: true), icon: const Icon(Icons.download), label: Text(c.downloading ? '下載及驗證中…' : automaticHardware ? '安裝自動建議與 CPU 備援' : '安裝選定引擎並下載模型'))),
    const SizedBox(height: 18), note('來源為 whisper.cpp 官方發布與 Hugging Face，啟用前核對 SHA-256。CPU 可先試 tiny／base。NVIDIA 顯卡可選 CUDA 引擎，需相容驅動；是否成功加速須於該機驗證。'),
    field('whisper-server.exe 路徑', 'localServerPath'), field('辨識模型路徑', 'localModelPath'),
    section('免費離線翻譯'),
    if (s['localTranslationEngine'] == 'hy') DirectPanel(controller: c),
    if (s['localTranslationEngine'] != 'hy') OfflinePanel(controller: c),
    choice('翻譯運算裝置（下一次開始生效）', 'translationDevice', {'auto': '自動：GPU 可用時優先，失敗回 CPU', 'cpu': 'CPU（Argos INT8／HY 量化）', 'cuda': 'NVIDIA CUDA（缺依賴時回報錯誤）'}),
    note('本次翻譯裝置：${c.live['translationDevice'] ?? '未載入'}。辨識與翻譯分開運作，GPU 依賴不齊時可保留 CPU 翻譯。'),
    if (s['localTranslationEngine'] != 'hy') note('開發版本請執行 scripts/setup-offline.ps1，安裝 Argos、OpenCC 及英／韓／日翻譯模型。韓文、日文會經英文轉譯，品質可能低於大型語言模型。'),
    if (s['localTranslationEngine'] != 'hy') ...[field('翻譯 Python 路徑', 'offlinePythonPath'), field('Argos bridge 路徑', 'offlineBridgePath'), field('翻譯語言模型資料夾', 'offlineModelsPath')],
    section('選用雲端服務'), note('雲端 Provider 尚未移植到 Flutter／Rust 版本，目前沒有可觸發付費請求的操作。'),
  ];

  List<Widget> _appearance() => [
    note(Platform.isWindows ? '桌面字幕使用獨立、置頂、透明且不主動搶焦點的視窗。' : '此平台提供 App 內字幕；不提供 Windows 式跨 App 懸浮視窗。'),
    check('雙語字幕', 'bilingual'), field('譯文字型大小', 'fontSize', numeric: true), field('原文字型大小', 'sourceFontSize', numeric: true),
    field('字型名稱（留白使用系統字型）', 'fontFamily'), field('譯文色碼（#RRGGBB）', 'textColor'), field('原文色碼（#RRGGBB）', 'sourceColor'),
    field('背景不透明度（0～1）', 'backgroundOpacity', numeric: true), field('字幕行數', 'subtitleLines', numeric: true), field('字幕保留秒數', 'subtitleSeconds', numeric: true),
    if (Platform.isWindows) ...[check('滑鼠穿透（可回此頁解除）', 'clickThrough'), check('鎖定字幕位置及大小', 'overlayLocked'),
      Align(alignment: Alignment.centerLeft, child: OutlinedButton(onPressed: () async { await c.save({'overlayBounds': <double>[]}); await widget.subtitles.close(); await widget.subtitles.show(); }, child: const Text('重設字幕位置')))],
  ];

  List<Widget> _dictionary() => [
    note('設定檔：${s['dictionaryProfile']}。人名與譯名由你維護，存入本機 SQLite。'),
    field('目前使用的字典設定檔', 'dictionaryProfile'),
    Wrap(spacing: 10, children: [OutlinedButton(onPressed: _importTerms, child: const Text('匯入 JSON')), OutlinedButton(onPressed: _exportTerms, child: const Text('匯出 JSON')), TextButton(onPressed: _loadRows, child: const Text('重新整理'))]),
    const SizedBox(height: 16),
    for (final term in rows ?? <Map<String, dynamic>>[]) ListTile(contentPadding: EdgeInsets.zero, title: Text('${term['source']} → ${term['target']}'), subtitle: Text('${term['language']} · ${term['profile']}'),
      onTap: () { editing = term; termSource.text = term['source'] as String; termTarget.text = term['target'] as String; termLanguage.text = term['language'] as String; termProfile.text = term['profile'] as String; },
      trailing: IconButton(tooltip: '刪除此詞', icon: const Icon(Icons.delete_outline), onPressed: () async { if (await _confirm('刪除此詞？')) { await c.invoke({'op': 'deleteTerm', 'term': term}); await _loadRows(); } })),
    section('新增／編輯詞彙'),
    _input('原文', termSource), _input('優先譯名', termTarget), _input('語言碼', termLanguage), _input('設定檔', termProfile),
    Align(alignment: Alignment.centerLeft, child: FilledButton(onPressed: () async {
      final term = {'source': termSource.text, 'target': termTarget.text, 'language': termLanguage.text, 'topic': '自訂', 'profile': termProfile.text};
      final saved = await c.invoke({'op': 'putTerm', 'term': term});
      if (saved != null) { if (editing != null && (editing!['source'] != term['source'] || editing!['profile'] != term['profile'] || editing!['language'] != term['language'])) await c.invoke({'op': 'deleteTerm', 'term': editing}); editing = null; termSource.clear(); termTarget.clear(); await _loadRows(); }
    }, child: const Text('保存詞彙'))),
  ];

  /// 檔案由系統選擇器明確選取，匯入大小在讀取及核心兩邊受限。
  Future<void> _importTerms() async {
    final file = await openFile(acceptedTypeGroups: [const XTypeGroup(label: 'JSON 字典', extensions: ['json'])]);
    if (file == null) return;
    if (await file.length() > 5000000) { c.reportError('字典檔案超過 5MB'); return; }
    try { await c.invoke({'op': 'importDictionary', 'entries': jsonDecode(await file.readAsString())}); await _loadRows(); }
    catch (error) { c.reportError('字典 JSON 格式錯誤：$error'); }
  }
  Future<void> _exportTerms() async {
    final location = await getSaveLocation(suggestedName: 'LiveCaption-dictionary.json'); if (location == null) return;
    final entries = await c.invoke({'op': 'dictionary'}); if (entries == null) return;
    await XFile.fromData(utf8.encode(const JsonEncoder.withIndent('  ').convert(entries)), mimeType: 'application/json').saveTo(location.path);
    if (mounted) ScaffoldMessenger.of(context).showSnackBar(const SnackBar(content: Text('字典已匯出')));
  }

  List<Widget> _history() => [
    note(s['saveHistory'] == true ? '已啟用文字歷史；沒有保存原始音訊。' : '新字幕目前不保存歷史。可在系統設定啟用。'),
    _input('搜尋原文或譯文', query), _input('日期（yyyy-MM-dd，可留白）', day), _input('工作階段 ID（可留白）', session),
    Wrap(spacing: 10, children: [FilledButton(onPressed: _loadRows, child: const Text('搜尋')),
      for (final format in ['txt', 'srt', 'vtt', 'json', 'csv']) OutlinedButton(onPressed: () async {
        final data = await c.invoke({'op': 'export', 'format': format, 'query': query.text, 'day': day.text, 'session': session.text});
        if (data != null && mounted) ScaffoldMessenger.of(context).showSnackBar(SnackBar(content: SelectableText('已匯出：${data['path']}')));
      }, child: Text(format.toUpperCase()))]),
    const SizedBox(height: 16),
    for (final caption in rows ?? <Map<String, dynamic>>[]) ListTile(contentPadding: EdgeInsets.zero,
      title: Text(caption['translation'].toString()), subtitle: Text('${caption['source']}\n${caption['sessionId']} · ${caption['startSeconds']}s'), isThreeLine: true,
      onTap: () { session.text = caption['sessionId'] as String; _loadRows(); },
      trailing: IconButton(tooltip: '刪除此工作階段', icon: const Icon(Icons.delete_outline), onPressed: () async { if (await _confirm('刪除此工作階段全部文字？')) { await c.invoke({'op': 'deleteSession', 'session': caption['sessionId']}); await _loadRows(); } })),
    if (rows?.isEmpty == true) note('沒有符合條件的文字歷史。'),
  ];

  List<Widget> _performance() => [
    HardwarePanel(controller: c),
    if (!automaticHardware) Align(alignment: Alignment.centerLeft, child: OutlinedButton.icon(onPressed: c.running || c.downloading ? null : () => c.save({'autoHardware': false, 'segmentSeconds': 1.5, 'silenceSeconds': .35, 'overlapSeconds': .2, 'queueLimit': 2, 'cpuThreads': 0}), icon: const Icon(Icons.speed), label: const Text('套用手動 CPU 低延遲設定'))),
    note('原文先更新，譯文完成後補上。過載時略過舊片段以跟上現場；略過數：${c.live['overloads'] ?? 0}。實際速度取決於 CPU、語言及模型大小。'),
    note('等待佇列：${c.live['queued']} 段　過載略過：${c.live['overloads']} 段'),
    note(c.captions.isEmpty ? '尚無可測量的字幕延遲。' : '平均字幕處理延遲：${(c.live['averageMs'] as num).toStringAsFixed(0)} ms\nP95：${(c.live['p95Ms'] as num).toStringAsFixed(0)} ms'),
    if (c.state['captionSource'] == 'remote') note('接收模式的字幕延遲來自來源端資料；本機沒有執行模型，也尚未量測跨裝置傳輸延遲。'),
    if (c.state['captionSource'] != 'remote') note('最近一次：音訊視窗 ${c.live['lastAudioMs'] ?? 0} ms；辨識 ${c.live['lastSpeechMs'] ?? 0} ms；翻譯 ${c.live['lastTranslationMs'] ?? 0} ms。\n翻譯首字 ${c.live['lastFirstTokenMs'] ?? 0} ms；辨識等候 ${c.live['lastSpeechQueueMs'] ?? 0} ms；翻譯等候 ${c.live['lastTranslationQueueMs'] ?? 0} ms。\n已合併暫稿 ${c.live['draftUpdatesSkipped'] ?? 0} 次；首字時間不等於整體字幕延遲。'),
    note('此軟體計時包含分段等待至譯文可用，不等同螢幕呈現或聲卡硬體延遲。CPU／GPU／記憶體監測尚未接入。'),
    field('最大分段秒數', 'segmentSeconds', numeric: true), field('語句結束靜音秒數', 'silenceSeconds', numeric: true), field('重疊秒數', 'overlapSeconds', numeric: true),
    field('語音前置能量門檻', 'voiceThreshold', numeric: true), field('最大等待片段數', 'queueLimit', numeric: true),
    field('模型 CPU 執行緒（0＝自動）', 'cpuThreads', numeric: true), field('辨識逾時秒數', 'speechTimeoutSeconds', numeric: true), field('翻譯逾時秒數', 'translationTimeoutSeconds', numeric: true),
  ];
  List<Widget> _usage() => [note('目前全部使用本機辨識與本機翻譯，沒有 API 使用費，也沒有付費請求。'), note('此版本未提供雲端用量統計。之後啟用付費 Provider 時，必須先設定憑證、同意資料傳輸並確認模型費率與預算。')];
  List<Widget> _devices() => [DeviceSyncPanel(controller: c, onViewCaptions: () => widget.onNavigate(0), onShowOverlay: () async { await c.save({'overlayEnabled': true}); if (c.error.isNotEmpty) return; try { await widget.subtitles.show(); } catch (_) { c.reportError('桌面接收字幕無法開啟，請查看主畫面的接收字幕。'); } })];
  List<Widget> _settings() => [check('淺色主題', 'lightTheme'), check('保存文字歷史（不保存原始音訊）', 'saveHistory'), field('裝置顯示名稱', 'deviceName'),
    section('進階功能'), for (final index in [1, 2, 3, 4, 6, 7, 10]) ListTile(contentPadding: EdgeInsets.zero, title: Text(['', '音訊來源', 'AI 模型', '字幕外觀', '專有名詞', '', '效能監控', '使用量統計', '', '', '關於程式'][index]), trailing: const Icon(Icons.chevron_right), onTap: () => widget.onNavigate(index)),
    section('本機資料位置'), SelectableText(c.state['dataDirectory'].toString()), TextButton.icon(onPressed: () => Clipboard.setData(ClipboardData(text: c.state['dataDirectory'].toString())), icon: const Icon(Icons.copy), label: const Text('複製資料路徑')),
  ];
  List<Widget> _about() => [section('LiveCaption AI 0.1.6 開發版'), note('Flutter／Dart 共用介面 + Rust 共用核心\n平台：${c.state['platform']} · ${c.state['architecture']}'),
    note('版本識別：Flutter／Rust · 永久配對與字典同步版\n核心：${c.state['coreVersion'] ?? '未知'} · 建置：${c.state['build'] ?? '開發工作區'}'),
    note('依原 TXT 的跨平台方向開發，目前仍有未完成的驗收項目，並非已通過全部測試的商品發布版。'),
    for (final limitation in c.state['limitations'] as List? ?? []) note('• $limitation'),
    note('隱私：不自動錄音、不自動開啟雲端，也不保存原始音訊。模型下載會連線到官方來源，擷取與模型工作可明確停止。'),
  ];
  Widget _input(String title, TextEditingController controller) => Padding(padding: const EdgeInsets.only(bottom: 12), child: TextField(controller: controller, decoration: InputDecoration(labelText: title)));
  Future<bool> _confirm(String text) async => await showDialog<bool>(context: context, builder: (context) => AlertDialog(title: Text(text), actions: [TextButton(onPressed: () => Navigator.pop(context, false), child: const Text('取消')), FilledButton(onPressed: () => Navigator.pop(context, true), child: const Text('刪除'))])) ?? false;
  @override
  void dispose() { for (final controller in [query, day, session, termSource, termTarget, termLanguage, termProfile]) { controller.dispose(); } super.dispose(); }
}

/// 波形完全由 Rust 最近擷取到的音訊樣本繪製，靜音時保持平線。
class _Waveform extends CustomPainter {
  const _Waveform(this.samples, this.color);
  final List<double> samples;
  final Color color;
  @override
  void paint(Canvas canvas, Size size) {
    canvas.drawRRect(RRect.fromRectAndRadius(Offset.zero & size, const Radius.circular(12)), Paint()..color = color.withValues(alpha: .07));
    final path = Path()..moveTo(0, size.height / 2);
    for (var i = 0; i < samples.length; i++) { path.lineTo(i * size.width / (samples.length - 1).clamp(1, 64), size.height / 2 - samples[i] * size.height * .45); }
    canvas.drawPath(path, Paint()..color = color..strokeWidth = 2..style = PaintingStyle.stroke);
  }
  @override
  bool shouldRepaint(covariant _Waveform oldDelegate) => true;
}
