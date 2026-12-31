import 'package:material_ui/material_ui.dart';

import 'app_controller.dart';

/// 手動雙向傳送與待確認字典；頁面載入只讀本機設定檔。
class DictionarySyncPanel extends StatefulWidget {
  const DictionarySyncPanel({super.key, required this.controller});
  final AppController controller;
  @override
  State<DictionarySyncPanel> createState() => _DictionarySyncPanelState();
}

class _DictionarySyncPanelState extends State<DictionarySyncPanel> {
  AppController get c => widget.controller;
  String profile = '', resultMessage = '';
  List<String> profiles = [];
  bool working = false;
  @override
  void initState() {
    super.initState();
    _loadProfiles();
  }

  Future<void> _loadProfiles() async {
    final rows = await c.invoke({'op': 'dictionary'});
    if (mounted && rows is List) {
      setState(() {
        profiles =
            rows
                .map((r) => (r as Map)['profile'].toString())
                .where((p) => p.isNotEmpty)
                .toSet()
                .toList()
              ..sort();
        if (!profiles.contains(profile)) {
          profile = '';
        }
      });
    }
  }

  Future<void> _action(Future<void> Function() action) async {
    if (working) return;
    setState(() => working = true);
    try {
      await action();
    } finally {
      if (mounted) setState(() => working = false);
    }
  }

  Future<void> _preview(String id) async {
    final data = await c.invoke({'op': 'syncDictionaryPreview', 'id': id});
    if (!mounted || data is! Map) return;
    final result = await showDialog<Map>(
      context: context,
      builder: (context) => _DictionaryReview(
        controller: c,
        data: Map<String, dynamic>.from(data),
      ),
    );
    if (result is Map && mounted) {
      setState(
        () => resultMessage =
            '字典已合併：新增 ${result['added']}、更新 ${result['updated']}、保留 ${result['kept']}。',
      );
      await c.refresh();
      await _loadProfiles();
    }
  }

  String _transfer(dynamic value) {
    if (value is! Map) return '';
    final status = switch (value['status']) {
      'received' => '已送達，等待對方自行確認合併',
      'busy' => '對方有待確認字典；請稍後重新傳送',
      'invalid' => '對方拒絕了無效字典',
      _ => '已排入傳送佇列；尚未確認送達',
    };
    return '${value['count']} 筆：$status';
  }

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: c,
    builder: (context, _) {
      final host = c.syncHost, receiver = c.syncReceiver;
      final peers = (host['peers'] as List? ?? [])
          .where((p) => (p as Map)['connected'] == true)
          .cast<Map>();
      final inbox = c.state['dictionaryInbox'] as Map?;
      return Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Text('字典同步', style: Theme.of(context).textTheme.titleLarge),
          const SizedBox(height: 16),
          const Text(
            '任一方都能手動傳送字典。對方先預覽再合併，預設保留原有譯名；不會自動同步或刪除詞彙。每批最多 10000 筆／2 MiB。',
          ),
          const SizedBox(height: 12),
          DropdownButtonFormField<String>(
            initialValue: profile,
            isExpanded: true,
            decoration: const InputDecoration(labelText: '要傳送的本機設定檔'),
            items: [
              const DropdownMenuItem(value: '', child: Text('全部設定檔')),
              for (final value in profiles)
                DropdownMenuItem(value: value, child: Text(value)),
            ],
            onChanged: working
                ? null
                : (value) => setState(() => profile = value!),
          ),
          const SizedBox(height: 12),
          Wrap(
            spacing: 10,
            runSpacing: 10,
            children: [
              for (final peer in peers)
                OutlinedButton(
                  onPressed: working
                      ? null
                      : () => _action(() async {
                          await c.invoke({
                            'op': 'syncDictionarySend',
                            'peerId': peer['id'],
                            'profile': profile,
                          }, snapshot: true);
                        }),
                  child: Text('傳送字典給 ${peer['name']}'),
                ),
              if (receiver['connected'] == true)
                OutlinedButton(
                  onPressed: working
                      ? null
                      : () => _action(() async {
                          await c.invoke({
                            'op': 'syncDictionarySend',
                            'profile': profile,
                          }, snapshot: true);
                        }),
                  child: const Text('傳送字典給來源'),
                ),
              TextButton(
                onPressed: working ? null : _loadProfiles,
                child: const Text('更新設定檔清單'),
              ),
            ],
          ),
          const SizedBox(height: 12),
          if (peers.isEmpty && receiver['connected'] != true)
            const Text('先連線並完成核准，才能傳送字典。'),
          for (final entry
              in (host['dictionaryTransfers'] as Map? ?? {}).entries)
            Padding(
              padding: const EdgeInsets.only(bottom: 8),
              child: Text(_transfer(entry.value)),
            ),
          if (receiver['dictionaryTransfer'] != null)
            Text(_transfer(receiver['dictionaryTransfer'])),
          if (inbox != null) ...[
            const SizedBox(height: 12),
            Text('收到 ${inbox['sender']} 的 ${inbox['count']} 筆字典，尚未套用。'),
            const SizedBox(height: 10),
            Wrap(
              spacing: 10,
              runSpacing: 10,
              children: [
                FilledButton(
                  onPressed: working
                      ? null
                      : () => _action(() => _preview(inbox['id'].toString())),
                  child: const Text('預覽並合併字典'),
                ),
                TextButton(
                  onPressed: working
                      ? null
                      : () => _action(() async {
                          await c.invoke({
                            'op': 'syncDictionaryDiscard',
                            'id': inbox['id'],
                          }, snapshot: true);
                        }),
                  child: const Text('捨棄這批字典'),
                ),
              ],
            ),
          ],
          if (resultMessage.isNotEmpty)
            Padding(
              padding: const EdgeInsets.only(top: 12),
              child: Text(resultMessage),
            ),
          const SizedBox(height: 12),
          const Text('收到或關閉預覽都不會套用。待確認字典只暫存在記憶體，關閉程式後不保留。'),
        ],
      );
    },
  );
}

/// 預覽計數涵蓋整批，明細顯示前 100 筆；核心會再確認字典版本後才原子套用。
class _DictionaryReview extends StatefulWidget {
  const _DictionaryReview({required this.controller, required this.data});
  final AppController controller;
  final Map<String, dynamic> data;
  @override
  State<_DictionaryReview> createState() => _DictionaryReviewState();
}

class _DictionaryReviewState extends State<_DictionaryReview> {
  String policy = 'keepLocal', error = '';
  bool applying = false;
  @override
  Widget build(BuildContext context) {
    final preview = widget.data['preview'] as Map;
    final rows = (preview['rows'] as List).cast<Map>();
    return AlertDialog(
      title: const Text('確認收到的字典'),
      content: SizedBox(
        width: 720,
        height: MediaQuery.sizeOf(context).height * .58,
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            Text(
              '來自 ${widget.data['sender']}，共 ${preview['total']} 筆：新增 ${preview['added']}、衝突 ${preview['conflicts']}、相同 ${preview['identical']}。',
            ),
            const SizedBox(height: 12),
            DropdownButtonFormField<String>(
              initialValue: policy,
              isExpanded: true,
              decoration: const InputDecoration(labelText: '相同原文／語言／設定檔有不同內容時'),
              items: const [
                DropdownMenuItem(
                  value: 'keepLocal',
                  child: Text('保留這台的內容（只加入新詞）'),
                ),
                DropdownMenuItem(
                  value: 'useIncoming',
                  child: Text('以收到的內容更新衝突項目'),
                ),
              ],
              onChanged: applying
                  ? null
                  : (value) => setState(() => policy = value!),
            ),
            const SizedBox(height: 12),
            const Text('以下最多顯示 100 筆；確認後處理整批，不刪除其他詞彙。'),
            if (error.isNotEmpty)
              Text(
                error,
                style: TextStyle(color: Theme.of(context).colorScheme.error),
              ),
            const SizedBox(height: 8),
            Expanded(
              child: ListView(
                children: [
                  for (final row in rows)
                    Padding(
                      padding: const EdgeInsets.symmetric(vertical: 8),
                      child: Column(
                        crossAxisAlignment: CrossAxisAlignment.start,
                        children: [
                          Text(
                            '${row['kind'] == 'added'
                                ? '新增'
                                : row['kind'] == 'conflict'
                                ? '衝突'
                                : '相同'} · ${(row['incoming'] as Map)['profile']} · ${(row['incoming'] as Map)['language']}',
                          ),
                          Text(
                            '${(row['incoming'] as Map)['source']} → ${(row['incoming'] as Map)['target']}',
                          ),
                          Text('收到主題：${(row['incoming'] as Map)['topic']}'),
                          if (row['local'] is Map)
                            Text(
                              '這台：${(row['local'] as Map)['target']}（${(row['local'] as Map)['topic']}）',
                            ),
                        ],
                      ),
                    ),
                ],
              ),
            ),
          ],
        ),
      ),
      actions: [
        TextButton(
          onPressed: applying ? null : () => Navigator.pop(context),
          child: const Text('稍後處理'),
        ),
        FilledButton(
          onPressed: applying
              ? null
              : () async {
                  setState(() {
                    applying = true;
                    error = '';
                  });
                  final result = await widget.controller.invoke({
                    'op': 'syncDictionaryApply',
                    'id': widget.data['id'],
                    'revision': preview['revision'],
                    'policy': policy,
                  });
                  if (!context.mounted) return;
                  if (result is Map) {
                    Navigator.pop(context, result);
                  } else {
                    setState(() {
                      applying = false;
                      error = widget.controller.error;
                    });
                  }
                },
          child: Text(applying ? '正在合併…' : '確認合併'),
        ),
      ],
    );
  }
}
