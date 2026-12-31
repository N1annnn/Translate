import 'dart:io';

import 'package:material_ui/material_ui.dart';
import 'package:flutter/services.dart';

import 'app_controller.dart';
import 'dictionary_sync_panel.dart';

/// 同一套介面提供傳送、人工核准與接收；一般載入畫面不開啟連線。
class DeviceSyncPanel extends StatefulWidget {
  const DeviceSyncPanel({
    super.key,
    required this.controller,
    required this.onViewCaptions,
    this.onShowOverlay,
  });
  final AppController controller;
  final VoidCallback onViewCaptions;
  final Future<void> Function()? onShowOverlay;
  @override
  State<DeviceSyncPanel> createState() => _DeviceSyncPanelState();
}

class _DeviceSyncPanelState extends State<DeviceSyncPanel> {
  final address = TextEditingController(text: '127.0.0.1');
  final port = TextEditingController(text: '51060');
  final invitationInput = TextEditingController();
  late final TextEditingController name;
  String invitation = '';
  bool working = false, remember = true;
  AppController get c => widget.controller;
  @override
  void initState() {
    super.initState();
    name = TextEditingController(
      text: '${c.settings['deviceName'] ?? 'LiveCaption'} 接收端',
    );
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

  Widget _note(String text) => Padding(
    padding: const EdgeInsets.only(bottom: 14),
    child: Text(text, style: const TextStyle(height: 1.6)),
  );
  Future<bool> _confirm(String title, String text) async =>
      await showDialog<bool>(
        context: context,
        builder: (context) => AlertDialog(
          title: Text(title),
          content: Text(text),
          actions: [
            TextButton(
              onPressed: () => Navigator.pop(context, false),
              child: const Text('取消'),
            ),
            FilledButton(
              onPressed: () => Navigator.pop(context, true),
              child: const Text('確認'),
            ),
          ],
        ),
      ) ??
      false;

  /// IP 改變仍需通過原配對憑證驗證，不修改系統信任或自動連線。
  Future<void> _reconnect(
    Map<String, dynamic> source, {
    bool edit = false,
  }) async {
    final command = <String, dynamic>{
      'op': 'syncReconnect',
      'id': source['id'],
    };
    if (edit) {
      final values = await showDialog<Map<String, dynamic>>(
        context: context,
        builder: (context) => _EndpointDialog(source: source),
      );
      if (values == null) return;
      command.addAll(values);
    }
    await c.invoke(command, snapshot: true);
  }

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: c,
    builder: (context, _) => _content(context),
  );
  Widget _content(BuildContext context) {
    final host = c.syncHost, receiver = c.syncReceiver;
    final sending = host['running'] == true;
    final pairing = Map<String, dynamic>.from(c.state['pairing'] as Map? ?? {});
    final canRemember =
        pairing['supported'] == true && pairing['error'] == null;
    final peers = ((sending ? host['peers'] : pairing['peers']) as List? ?? [])
        .map((e) => Map<String, dynamic>.from(e as Map))
        .toList();
    final sources = (pairing['sources'] as List? ?? [])
        .map((e) => Map<String, dynamic>.from(e as Map))
        .toList();
    final pending = (host['pending'] as List? ?? [])
        .map((e) => Map<String, dynamic>.from(e as Map))
        .toList();
    final addresses = (c.state['syncAddresses'] as List? ?? ['127.0.0.1'])
        .cast<String>();
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        _note('將來源裝置的字幕，以加密連線傳到同一區網的另一台裝置。接收端不需要語音模型，也不擷取本機音訊。'),
        if (Platform.isIOS)
          _note('iOS 的程式碼共用介面已準備；macOS／Xcode 編譯、簽署、區網權限與實機接收尚未驗證。'),
        if (pairing['error'] != null) _note('永久配對無法使用：${pairing['error']}'),
        if (canRemember)
          CheckboxListTile(
            contentPadding: EdgeInsets.zero,
            value: remember,
            onChanged: working
                ? null
                : (value) => setState(() => remember = value!),
            title: const Text('記住配對，供重開後手動重連'),
            subtitle: const Text('雙方都選擇並核准才保存；由 Windows 帳戶保護，不會隨程式啟動自動連線。'),
          ),
        const SizedBox(height: 12),
        Text('傳送這台的字幕', style: Theme.of(context).textTheme.titleLarge),
        const SizedBox(height: 16),
        if (!sending) ...[
          if (addresses.isNotEmpty)
            DropdownButtonFormField<String>(
              initialValue: addresses.contains(address.text)
                  ? address.text
                  : null,
              decoration: const InputDecoration(labelText: '已偵測位址（選擇後仍須按開啟）'),
              items: addresses
                  .map(
                    (value) => DropdownMenuItem(
                      value: value,
                      child: Text(value == '127.0.0.1' ? '$value（僅本機）' : value),
                    ),
                  )
                  .toList(),
              onChanged: working || c.receiving
                  ? null
                  : (value) {
                      if (value != null) setState(() => address.text = value);
                    },
            ),
          const SizedBox(height: 12),
          TextField(
            controller: address,
            enabled: !working && !c.receiving,
            decoration: const InputDecoration(
              labelText: '來源電腦的區網 IPv4',
              helperText: '另一台裝置需選實際區網位址；127.0.0.1 僅供本機測試',
            ),
          ),
          const SizedBox(height: 12),
          TextField(
            controller: port,
            enabled: !working && !c.receiving,
            keyboardType: TextInputType.number,
            decoration: const InputDecoration(
              labelText: '連接埠',
              helperText: '預設 51060；0 可自動選擇可用連接埠',
            ),
          ),
          const SizedBox(height: 12),
        ],
        Wrap(
          spacing: 12,
          runSpacing: 10,
          children: [
            FilledButton.icon(
              onPressed: working || c.receiving
                  ? null
                  : () => _action(() async {
                      if (sending) {
                        await c.invoke({'op': 'syncHostStop'}, snapshot: true);
                        if (mounted) setState(() => invitation = '');
                      } else {
                        final number = int.tryParse(port.text);
                        if (number == null || number < 0 || number > 65535) {
                          c.reportError('連接埠請填 0～65535');
                          return;
                        }
                        await c.invoke({
                          'op': 'syncHostStart',
                          'address': address.text.trim(),
                          'port': number,
                        }, snapshot: true);
                      }
                    }),
              icon: Icon(sending ? Icons.stop : Icons.cast),
              label: Text(sending ? '停止字幕傳送' : '開啟字幕傳送'),
            ),
            OutlinedButton(
              onPressed: working || sending
                  ? null
                  : () => c.invoke({
                      'op': 'syncRefreshAddresses',
                    }, snapshot: true),
              child: const Text('重新偵測位址'),
            ),
            if (sending)
              OutlinedButton(
                onPressed: working
                    ? null
                    : () => _action(() async {
                        final result = await c.invoke({'op': 'syncInvitation'});
                        if (mounted &&
                            result is Map &&
                            result['invitation'] is String) {
                          setState(
                            () => invitation = result['invitation'] as String,
                          );
                        }
                      }),
                child: const Text('產生一次性配對邀請'),
              ),
          ],
        ),
        const SizedBox(height: 14),
        if (sending) ...[
          _note(
            '正在傳送：${host['address']}:${host['port']}。停止只關閉連線，已記住的授權可在下次開啟後重連。',
          ),
          SelectableText('憑證指紋：${host['fingerprint']}'),
          const SizedBox(height: 12),
          if (invitation.isNotEmpty) ...[
            _note('邀請五分鐘內有效且只能使用一次。請僅交給要接收字幕的裝置，貼上後仍需在此核准。'),
            OutlinedButton.icon(
              onPressed: () =>
                  Clipboard.setData(ClipboardData(text: invitation)),
              icon: const Icon(Icons.copy),
              label: const Text('複製配對邀請'),
            ),
            const SizedBox(height: 12),
            SelectableText(invitation, maxLines: 3),
            const SizedBox(height: 14),
          ],
          for (final request in pending)
            Padding(
              padding: const EdgeInsets.only(bottom: 14),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Text('${request['name']} 要求接收字幕'),
                  Text(
                    request['rememberRequested'] == true
                        ? '對方要求記住配對；雙方同意才保存。'
                        : '對方僅要求本次配對。',
                  ),
                  Wrap(
                    spacing: 8,
                    children: [
                      TextButton(
                        onPressed: working
                            ? null
                            : () => _action(() async {
                                await c.invoke({
                                  'op': 'syncApprove',
                                  'id': request['id'],
                                  'allow': false,
                                }, snapshot: true);
                              }),
                        child: const Text('拒絕'),
                      ),
                      FilledButton(
                        onPressed: working
                            ? null
                            : () => _action(() async {
                                await c.invoke({
                                  'op': 'syncApprove',
                                  'id': request['id'],
                                  'allow': true,
                                  'remember': remember && canRemember,
                                }, snapshot: true);
                              }),
                        child: const Text('核准'),
                      ),
                    ],
                  ),
                ],
              ),
            ),
        ],
        if (peers.isNotEmpty) ...[
          const Text('已核准的接收裝置'),
          for (final peer in peers)
            Padding(
              padding: const EdgeInsets.symmetric(vertical: 8),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Text(
                    '${peer['name']} · ${peer['connected'] == true ? '已連線' : '未連線'} · ${peer['remembered'] == true ? '已記住' : '僅本次'}',
                  ),
                  TextButton(
                    onPressed: working
                        ? null
                        : () => _action(() async {
                            if (await _confirm(
                              '撤銷這台裝置？',
                              '立即停止傳送給這台裝置；未來需要重新配對。',
                            )) {
                              await c.invoke({
                                'op': 'syncRevoke',
                                'id': peer['id'],
                              }, snapshot: true);
                            }
                          }),
                    child: const Text('撤銷授權'),
                  ),
                ],
              ),
            ),
        ],
        const Divider(height: 40),
        Text('接收另一台的字幕', style: Theme.of(context).textTheme.titleLarge),
        const SizedBox(height: 16),
        for (final source in sources)
          Padding(
            padding: const EdgeInsets.only(bottom: 16),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text('已記住的來源：${source['address']}:${source['port']}'),
                SelectableText('指紋：${source['fingerprint']}'),
                Wrap(
                  spacing: 8,
                  runSpacing: 8,
                  children: [
                    OutlinedButton(
                      onPressed: working || sending || c.running || c.receiving
                          ? null
                          : () => _action(() => _reconnect(source)),
                      child: const Text('重連'),
                    ),
                    TextButton(
                      onPressed: working || sending || c.running || c.receiving
                          ? null
                          : () => _action(() => _reconnect(source, edit: true)),
                      child: const Text('變更位址'),
                    ),
                    TextButton(
                      onPressed: working
                          ? null
                          : () => _action(() async {
                              if (await _confirm(
                                '移除已記住的來源？',
                                '停止此來源的接收並移除這台電腦保存的授權；對方仍可自行撤銷其授權紀錄。',
                              )) {
                                await c.invoke({
                                  'op': 'syncForget',
                                  'id': source['id'],
                                }, snapshot: true);
                              }
                            }),
                      child: const Text('移除來源'),
                    ),
                  ],
                ),
              ],
            ),
          ),
        if (canRemember)
          Align(
            alignment: Alignment.centerLeft,
            child: TextButton(
              onPressed: working
                  ? null
                  : () =>
                        c.invoke({'op': 'syncRefreshPairing'}, snapshot: true),
              child: const Text('重新讀取已記住裝置'),
            ),
          ),
        if (!c.receiving) ...[
          TextField(
            controller: name,
            enabled: !working && !sending && !c.running,
            decoration: const InputDecoration(labelText: '這台接收裝置的名稱'),
          ),
          const SizedBox(height: 12),
          TextField(
            controller: invitationInput,
            enabled: !working && !sending && !c.running,
            maxLines: 3,
            autocorrect: false,
            enableSuggestions: false,
            decoration: const InputDecoration(labelText: '貼上來源裝置的完整配對邀請'),
          ),
          const SizedBox(height: 12),
        ],
        Wrap(
          spacing: 12,
          runSpacing: 10,
          children: [
            FilledButton.icon(
              onPressed: working || sending || c.running
                  ? null
                  : () => _action(() async {
                      if (c.receiving) {
                        await c.invoke({
                          'op': 'syncDisconnect',
                        }, snapshot: true);
                      } else {
                        await c.invoke({
                          'op': 'syncConnect',
                          'invitation': invitationInput.text.trim(),
                          'name': name.text.trim(),
                          'remember': remember && canRemember,
                        }, snapshot: true);
                        if (c.receiving) invitationInput.clear();
                      }
                    }),
              icon: Icon(c.receiving ? Icons.stop : Icons.connected_tv),
              label: Text(c.receiving ? '停止字幕接收' : '連線並等待來源核准'),
            ),
            if (c.receiving || c.state['captionSource'] == 'remote')
              OutlinedButton(
                onPressed: widget.onViewCaptions,
                child: const Text('查看接收字幕'),
              ),
            if (c.receiving &&
                Platform.isWindows &&
                widget.onShowOverlay != null)
              OutlinedButton(
                onPressed: widget.onShowOverlay,
                child: const Text('顯示桌面接收字幕'),
              ),
          ],
        ),
        const SizedBox(height: 14),
        _note(receiver['status']?.toString() ?? '尚未開始字幕接收。'),
        if (receiver['error'] != null) _note(receiver['error'].toString()),
        if (receiver['connected'] == true)
          _note(
            receiver['remembered'] == true
                ? '配對已安全保存，下次可手動重連。'
                : '目前僅本次連線；任一方未選擇記住時，不保存永久配對。',
          ),
        const Divider(height: 40),
        DictionarySyncPanel(controller: c),
        const SizedBox(height: 18),
        _note(
          '啟動程式不自動監聽或重連。字幕只傳新的文字與暫譯，不傳音訊或舊歷史；斷線期間不補送，接收字幕不寫入本機歷史。0.1.6 配對需雙方使用相同版本。',
        ),
      ],
    );
  }

  @override
  void dispose() {
    address.dispose();
    port.dispose();
    invitationInput.dispose();
    name.dispose();
    super.dispose();
  }
}

/// 對話框擁有輸入欄位的生命週期，取消不修改已保存的端點。
class _EndpointDialog extends StatefulWidget {
  const _EndpointDialog({required this.source});
  final Map<String, dynamic> source;
  @override
  State<_EndpointDialog> createState() => _EndpointDialogState();
}

class _EndpointDialogState extends State<_EndpointDialog> {
  late final ip = TextEditingController(
    text: widget.source['address'].toString(),
  );
  late final port = TextEditingController(
    text: widget.source['port'].toString(),
  );
  String? error;
  @override
  Widget build(BuildContext context) => AlertDialog(
    title: const Text('更新來源位址後重連'),
    content: SizedBox(
      width: 400,
      child: Column(
        mainAxisSize: MainAxisSize.min,
        children: [
          const Text('先在來源電腦開啟字幕傳送。這裡仍會驗證原配對憑證。'),
          const SizedBox(height: 12),
          TextField(
            controller: ip,
            decoration: const InputDecoration(labelText: '來源區網 IPv4'),
          ),
          const SizedBox(height: 12),
          TextField(
            controller: port,
            keyboardType: TextInputType.number,
            decoration: InputDecoration(labelText: '來源連接埠', errorText: error),
          ),
        ],
      ),
    ),
    actions: [
      TextButton(
        onPressed: () => Navigator.pop(context),
        child: const Text('取消'),
      ),
      FilledButton(
        onPressed: () {
          final value = int.tryParse(port.text);
          if (value == null || value < 1 || value > 65535) {
            setState(() => error = '請填 1～65535');
            return;
          }
          Navigator.pop(context, {'address': ip.text.trim(), 'port': value});
        },
        child: const Text('更新並重連'),
      ),
    ],
  );
  @override
  void dispose() {
    ip.dispose();
    port.dispose();
    super.dispose();
  }
}
