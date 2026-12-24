using System.Diagnostics;
using System.Runtime.InteropServices;
using System.Windows;
using System.Windows.Interop;
using LiveCaption.Core;
using Microsoft.Win32;

namespace LiveCaption.Windows;

/// <summary>系統匣、快捷鍵與使用者範圍開機啟動。</summary>
public sealed partial class MainWindow
{
    /// <summary>系統匣提供隨時停止及離開，避免主視窗隱藏後無法控制擷取。</summary>
    private void SetupTray()
    {
        try
        {
            _tray = new System.Windows.Forms.NotifyIcon { Text = "LiveCaption AI", Icon = System.Drawing.SystemIcons.Information, Visible = true };
            var menu = new System.Windows.Forms.ContextMenuStrip();
            menu.Items.Add("開啟主視窗", null, (_, _) => Dispatcher.BeginInvoke(() => { Show(); WindowState = WindowState.Normal; Activate(); }));
            menu.Items.Add("開始／停止翻譯", null, (_, _) => Dispatcher.BeginInvoke(async () => await ToggleAsync()));
            menu.Items.Add("停止翻譯", null, (_, _) => Dispatcher.BeginInvoke(async () => await StopAsync()));
            menu.Items.Add("顯示／隱藏字幕", null, (_, _) => Dispatcher.BeginInvoke(ToggleOverlay));
            menu.Items.Add("離開", null, (_, _) => Dispatcher.BeginInvoke(Quit));
            _tray.ContextMenuStrip = menu; _tray.DoubleClick += (_, _) => Dispatcher.BeginInvoke(() => { Show(); Activate(); });
        }
        catch (Exception e) { _log.Write("WARNING", "系統匣不可用 " + e.GetType().Name); }
    }

    /// <summary>快捷鍵註冊失敗會在狀態列告知，不覆寫其他應用程式。</summary>
    private void SetupHotkeys()
    {
        var source = HwndSource.FromHwnd(new WindowInteropHelper(this).Handle);
        source?.AddHook(HotkeyMessage);
        IntPtr handle = new WindowInteropHelper(this).Handle;
        foreach (var (id, key) in new[] { (1, 0x4Cu), (2, 0x4Fu), (3, 0x42u), (4, 0x53u) })
            if (!RegisterHotKey(handle, id, 0x4003, key)) UpdateStatus("部分全域快捷鍵已被其他應用程式使用");
        Closed += (_, _) => { for (int id = 1; id <= 4; id++) UnregisterHotKey(handle, id); };
    }

    /// <summary>快捷鍵只呼叫既有真實動作，不建立第二份音訊管線。</summary>
    private IntPtr HotkeyMessage(IntPtr hwnd, int message, IntPtr wParam, IntPtr lParam, ref bool handled)
    {
        if (message != 0x312) return IntPtr.Zero;
        handled = true;
        switch (wParam.ToInt32())
        {
            case 1: Dispatcher.BeginInvoke(async () => await ToggleAsync()); break;
            case 2: ToggleOverlay(); break;
            case 3: _settings.Bilingual = !_settings.Bilingual; _overlay.ApplySettings(); SaveSoon(); break;
            case 4:
                string[] styles = ["電影字幕", "Windows 即時字幕", "雙語字幕", "極簡透明字幕", "高對比字幕"];
                _settings.SubtitleStyle = styles[(Array.IndexOf(styles, _settings.SubtitleStyle) + 1) % styles.Length];
                _settings.BackgroundOpacity = _settings.SubtitleStyle == "極簡透明字幕" ? 0 : _settings.SubtitleStyle == "高對比字幕" ? .95 : .7;
                _overlay.ApplySettings(); SaveSoon(); break;
        }
        return IntPtr.Zero;
    }

    /// <summary>關閉字幕不停止擷取；停止擷取有獨立明確操作。</summary>
    private void ToggleOverlay() { _settings.OverlayEnabled = !_settings.OverlayEnabled; if (!_settings.OverlayEnabled) _overlay.Clear(); SaveSoon(); }

    /// <summary>只檢查此應用程式的使用者登入啟動項目。</summary>
    private static bool IsAutoStartEnabled() { using var key = Registry.CurrentUser.OpenSubKey(@"Software\Microsoft\Windows\CurrentVersion\Run"); return key?.GetValue("LiveCaptionAI") is string; }

    /// <summary>使用者勾選後才寫入 HKCU，不需要管理員、不自動開始錄音。</summary>
    private static void SetAutoStart(bool enabled)
    {
        using var key = Registry.CurrentUser.CreateSubKey(@"Software\Microsoft\Windows\CurrentVersion\Run");
        if (enabled) key.SetValue("LiveCaptionAI", '"' + Environment.ProcessPath! + '"'); else key.DeleteValue("LiveCaptionAI", false);
    }

    /// <summary>以系統檔案總管開啟資料夾，不使用 shell 字串拼接。</summary>
    private static void OpenDirectory(string path) => Process.Start(new ProcessStartInfo(path) { UseShellExecute = true });

    [DllImport("user32.dll", SetLastError = true)] [return: MarshalAs(UnmanagedType.Bool)] private static extern bool RegisterHotKey(IntPtr handle, int id, uint modifiers, uint key);
    [DllImport("user32.dll")] [return: MarshalAs(UnmanagedType.Bool)] private static extern bool UnregisterHotKey(IntPtr handle, int id);
}
