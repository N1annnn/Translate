import 'dart:io';
import 'package:material_ui/material_ui.dart';
import 'package:flutter/services.dart';
import 'app_controller.dart';

/// 同一套介面提供傳送、人工核准與接收；一般載入畫面不開啟連線。
class DeviceSyncPanel extends StatefulWidget {
  const DeviceSyncPanel({super.key, required this.controller, required this.onViewCaptions, this.onShowOverlay});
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
  bool working = false;
  AppController get c => widget.controller;
  @override
  void initState() { super.initState(); name = TextEditingController(text: '${c.settings['deviceName'] ?? 'LiveCaption'} 接收端'); }
  Future<void> _action(Future<void> Function() action) async {
    if (working) return; setState(() => working = true);
    try { await action(); } finally { if (mounted) setState(() => working = false); }
  }
  Widget _note(String text) => Padding(padding: const EdgeInsets.only(bottom: 14), child: Text(text, style: const TextStyle(height: 1.6)));
  @override
  Widget build(BuildContext context) => ListenableBuilder(listenable: c, builder: (context, _) => _content(context));
  Widget _content(BuildContext context) {
    final host = c.syncHost, receiver = c.syncReceiver;
    final sending = host['running'] == true;
    final peers = (host['peers'] as List? ?? []).map((e) => Map<String, dynamic>.from(e as Map)).toList();
    final pending = (host['pending'] as List? ?? []).map((e) => Map<String, dynamic>.from(e as Map)).toList();
    final addresses = (c.state['syncAddresses'] as List? ?? ['127.0.0.1']).cast<String>();
    return Column(crossAxisAlignment: CrossAxisAlignment.stretch, children: [
      _note('將來源裝置的字幕，以加密連線傳到同一區網的另一台裝置。接收端不需要語音模型，也不擷取本機音訊。'),
      if (Platform.isIOS) _note('iOS 的程式碼共用介面已準備；macOS／Xcode 編譯、簽署、區網權限與實機接收尚未驗證。'),
      Text('傳送這台的字幕', style: Theme.of(context).textTheme.titleLarge), const SizedBox(height: 16),
      if (!sending) ...[
        if (addresses.isNotEmpty) DropdownButtonFormField<String>(initialValue: addresses.contains(address.text) ? address.text : null,
          decoration: const InputDecoration(labelText: '已偵測位址（選擇後仍須按開啟）'),
          items: addresses.map((value) => DropdownMenuItem(value: value, child: Text(value == '127.0.0.1' ? '$value（僅本機）' : value))).toList(),
          onChanged: working || c.receiving ? null : (value) { if (value != null) setState(() => address.text = value); }),
        const SizedBox(height: 12),
        TextField(controller: address, enabled: !working && !c.receiving, decoration: const InputDecoration(labelText: '來源電腦的區網 IPv4', helperText: '另一台裝置需選實際區網位址；127.0.0.1 僅供本機測試')),
        const SizedBox(height: 12), TextField(controller: port, enabled: !working && !c.receiving, keyboardType: TextInputType.number, decoration: const InputDecoration(labelText: '連接埠', helperText: '預設 51060；0 可自動選擇可用連接埠')),
        const SizedBox(height: 12),
      ],
      Wrap(spacing: 12, runSpacing: 10, children: [
        FilledButton.icon(onPressed: working || c.receiving ? null : () => _action(() async {
          if (sending) { await c.invoke({'op': 'syncHostStop'}, snapshot: true); if (mounted) setState(() => invitation = ''); }
          else { final number = int.tryParse(port.text); if (number == null || number < 0 || number > 65535) { c.reportError('連接埠請填 0～65535'); return; } await c.invoke({'op': 'syncHostStart', 'address': address.text.trim(), 'port': number}, snapshot: true); }
        }), icon: Icon(sending ? Icons.stop : Icons.cast), label: Text(sending ? '停止字幕傳送' : '開啟字幕傳送')),
        OutlinedButton(onPressed: working || sending ? null : () => c.invoke({'op': 'syncRefreshAddresses'}, snapshot: true), child: const Text('重新偵測位址')),
        if (sending) OutlinedButton(onPressed: working ? null : () => _action(() async {
          final result = await c.invoke({'op': 'syncInvitation'});
          if (mounted && result is Map && result['invitation'] is String) setState(() => invitation = result['invitation'] as String);
        }), child: const Text('產生一次性配對邀請')),
      ]),
      const SizedBox(height: 14),
      if (sending) ...[
        _note('正在傳送：${host['address']}:${host['port']}。停止傳送會使本次所有配對失效。'),
        SelectableText('憑證指紋：${host['fingerprint']}'), const SizedBox(height: 12),
        if (invitation.isNotEmpty) ...[
          _note('邀請五分鐘內有效且只能使用一次。請僅交給要接收字幕的裝置，貼上後仍需在此核准。'),
          OutlinedButton.icon(onPressed: () => Clipboard.setData(ClipboardData(text: invitation)), icon: const Icon(Icons.copy), label: const Text('複製配對邀請')),
          const SizedBox(height: 12), SelectableText(invitation, maxLines: 3), const SizedBox(height: 14),
        ],
        for (final request in pending) ListTile(contentPadding: EdgeInsets.zero, title: Text('${request['name']} 要求接收字幕'),
          subtitle: const Text('只有核准後才會收到內容'), trailing: Wrap(spacing: 8, children: [
            TextButton(onPressed: working ? null : () => _action(() async { await c.invoke({'op': 'syncApprove', 'id': request['id'], 'allow': false}, snapshot: true); }), child: const Text('拒絕')),
            FilledButton(onPressed: working ? null : () => _action(() async { await c.invoke({'op': 'syncApprove', 'id': request['id'], 'allow': true}, snapshot: true); }), child: const Text('核准')),
          ])),
        for (final peer in peers) ListTile(contentPadding: EdgeInsets.zero, title: Text(peer['name'].toString()), subtitle: Text(peer['connected'] == true ? '已連線' : '本次工作階段已授權，目前未連線'),
          trailing: TextButton(onPressed: working ? null : () => _action(() async { await c.invoke({'op': 'syncRevoke', 'id': peer['id']}, snapshot: true); }), child: const Text('撤銷授權'))),
      ],
      const Divider(height: 40), Text('接收另一台的字幕', style: Theme.of(context).textTheme.titleLarge), const SizedBox(height: 16),
      if (!c.receiving) ...[
        TextField(controller: name, enabled: !working && !sending && !c.running, decoration: const InputDecoration(labelText: '這台接收裝置的名稱')),
        const SizedBox(height: 12), TextField(controller: invitationInput, enabled: !working && !sending && !c.running, maxLines: 3, autocorrect: false, enableSuggestions: false,
          decoration: const InputDecoration(labelText: '貼上來源裝置的完整配對邀請')),
        const SizedBox(height: 12),
      ],
      Wrap(spacing: 12, runSpacing: 10, children: [
        FilledButton.icon(onPressed: working || sending || c.running ? null : () => _action(() async {
          if (c.receiving) { await c.invoke({'op': 'syncDisconnect'}, snapshot: true); }
          else { await c.invoke({'op': 'syncConnect', 'invitation': invitationInput.text.trim(), 'name': name.text.trim()}, snapshot: true); if (c.receiving) invitationInput.clear(); }
        }), icon: Icon(c.receiving ? Icons.stop : Icons.connected_tv), label: Text(c.receiving ? '停止字幕接收' : '連線並等待來源核准')),
        if (c.receiving || c.state['captionSource'] == 'remote') OutlinedButton(onPressed: widget.onViewCaptions, child: const Text('查看接收字幕')),
        if (c.receiving && Platform.isWindows && widget.onShowOverlay != null) OutlinedButton(onPressed: widget.onShowOverlay, child: const Text('顯示桌面接收字幕')),
      ]),
      const SizedBox(height: 14), _note(receiver['status']?.toString() ?? '尚未開始字幕接收。'),
      if (receiver['error'] != null) _note(receiver['error'].toString()),
      _note('配對及授權只留在本次工作階段，不保存連線密鑰。只傳送新的文字字幕與暫譯；不傳音訊、舊字幕歷史或字典，斷線期間內容不補送。接收字幕不會寫入本機歷史。'),
    ]);
  }
  @override
  void dispose() { address.dispose(); port.dispose(); invitationInput.dispose(); name.dispose(); super.dispose(); }
}
