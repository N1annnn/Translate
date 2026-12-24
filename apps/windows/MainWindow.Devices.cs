using System.Net;
using System.Net.NetworkInformation;
using System.Net.Sockets;
using System.Windows;
using System.Windows.Controls;
using LiveCaption.Sync;
using LiveCaption.Windows.Native;

namespace LiveCaption.Windows;

/// <summary>區域網路連線必須主動啟用與逐一配對，預設不開放監聽埠。</summary>
public sealed partial class MainWindow
{
    /// <summary>顯示人工配對所需網址、指紋與一次性配對碼。</summary>
    private void DevicesPage()
    {
        _page.Children.Add(Label("將 Windows 產生的字幕傳到 iPhone／iPad。手機只接收字幕，不需要再次辨識。請在可信任的同一區域網路使用。"));
        string selected = "127.0.0.1";
        var addresses = new List<string> { "127.0.0.1" };
        try
        {
            addresses.AddRange(NetworkInterface.GetAllNetworkInterfaces().Where(n => n.OperationalStatus == OperationalStatus.Up)
                .SelectMany(n => n.GetIPProperties().UnicastAddresses).Where(x => x.Address.AddressFamily == AddressFamily.InterNetwork && DeviceSyncServer.IsPrivate(x.Address)).Select(x => x.Address.ToString()).Distinct());
        }
        catch (NetworkInformationException) { }
        Choice("服務綁定位址（127.0.0.1 僅供本機測試）", addresses.Distinct().Select(x => (x, x)).ToArray(), selected, x => selected = x);
        var details = new TextBox { IsReadOnly = true, AcceptsReturn = true, TextWrapping = TextWrapping.Wrap, MinHeight = 140, Margin = new Thickness(0, 10, 0, 10) };
        _page.Children.Add(Button("啟用區網服務", () =>
        {
            if (_sync is not null) throw new InvalidOperationException("同步服務已啟用，請先停止再切換位址");
            var sync = new DeviceSyncServer(_root, CredentialStore.Protect, CredentialStore.Unprotect);
            sync.ApprovePairing = name => Dispatcher.InvokeAsync(() => MessageBox.Show(this, $"允許裝置「{name}」接收即時字幕與手動同步的字典？", "裝置配對", MessageBoxButton.YesNo, MessageBoxImage.Question) == MessageBoxResult.Yes).Task;
            sync.DevicesChanged += () => Dispatcher.BeginInvoke(() => _log.Write("INFO", "跨裝置連線狀態變更"));
            sync.Start(selected); _sync = sync;
            details.Text = $"連線網址：wss://{selected}:51060/ws\nSHA-256 指紋：{sync.Fingerprint}\n一次性配對碼（5 分鐘）：{sync.NewPairingCode()}\n請在手機逐一輸入，核對指紋後在 Windows 核准。";
            UpdateStatus("區網服務已啟用；尚未修改防火牆，未授權裝置無法接收字幕");
        }));
        _page.Children.Add(Button("停止區網服務", async () => { if (_sync is not null) { await _sync.DisposeAsync(); _sync = null; } details.Text = "區網服務已停止"; }));
        _page.Children.Add(Button("產生新的配對碼", () => { if (_sync is null) throw new InvalidOperationException("請先啟用服務"); details.Text = $"憑證指紋：{_sync.Fingerprint}\n新配對碼：{_sync.NewPairingCode()}\n舊配對碼已失效。"; }));
        _page.Children.Add(details);
        var devices = new DataGrid { IsReadOnly = true, AutoGenerateColumns = false, CanUserAddRows = false, MaxHeight = 240 };
        devices.Columns.Add(new DataGridTextColumn { Header = "裝置名稱", Binding = new System.Windows.Data.Binding("Name"), Width = 230 });
        devices.Columns.Add(new DataGridTextColumn { Header = "配對時間", Binding = new System.Windows.Data.Binding("PairedAt"), Width = 230 });
        void Refresh() => devices.ItemsSource = _sync?.Devices;
        _page.Children.Add(devices); Refresh();
        _page.Children.Add(Button("重新整理連線裝置", Refresh));
        _page.Children.Add(Button("解除選取裝置配對", () => { if (devices.SelectedItem is PairedDevice peer) { _sync?.Revoke(peer.Id); Refresh(); } }));
        _page.Children.Add(Label("目前支援手動安全配對、TLS、字幕順序、多裝置接收與 token 撤銷。QR Code、區網自動探索及歷史回補尚未實作。服務不綁定 0.0.0.0 或公用 IP，也不設定路由器轉送。", 13));
    }
}
