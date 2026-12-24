using System.Runtime.InteropServices;
using LiveCaption.Core;

namespace LiveCaption.Windows.Native;

/// <summary>只回報實際偵測的能力，無法確認的 GPU 加速不列為可用。</summary>
public static class WindowsCapabilities
{
    /// <summary>偵測系統版本、記憶體及 WASAPI 裝置可用性。</summary>
    public static PlatformCapabilities Detect()
    {
        var memory = new MemoryStatus { Length = (uint)Marshal.SizeOf<MemoryStatus>() };
        bool available = GlobalMemoryStatusEx(ref memory);
        bool audio; try { audio = WasapiCapture.GetDevices().Count > 1; } catch { audio = false; }
        return new("Windows", Environment.OSVersion.VersionString, RuntimeInformation.OSArchitecture.ToString(), available ? (long)memory.TotalPhysical : 0,
            audio, false, true, false, false, ["CPU"], ["GPU 後端需由相容 whisper.cpp 發布提供並驗證", "指定應用程式音訊擷取尚未實作", "獨佔全螢幕可能無法顯示一般桌面視窗"]);
    }
    [StructLayout(LayoutKind.Sequential)] private struct MemoryStatus { public uint Length, Load; public ulong TotalPhysical, AvailablePhysical, TotalPageFile, AvailablePageFile, TotalVirtual, AvailableVirtual, AvailableExtendedVirtual; }
    [DllImport("kernel32.dll", SetLastError = true)] [return: MarshalAs(UnmanagedType.Bool)] private static extern bool GlobalMemoryStatusEx(ref MemoryStatus status);
}
