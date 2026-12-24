using System.Diagnostics;
using System.Runtime.InteropServices;
using LiveCaption.Core;

namespace LiveCaption.Windows.Native;

/// <summary>可供選擇的 Windows 輸出端點，使用穩定裝置 ID。</summary>
public sealed record AudioDevice(string Id, string Name);

/// <summary>直接使用公開 WASAPI COM；沒有麥克風、注入或虛擬音效驅動依賴。</summary>
public sealed class WasapiCapture
{
    public event Action<float[]>? Samples;
    public event Action<string>? Status;
    public event Action<double, double[]>? Meter;

    /// <summary>列出啟用中的播放裝置，不列出麥克風輸入。</summary>
    public static IReadOnlyList<AudioDevice> GetDevices()
    {
        var enumerator = (IMMDeviceEnumerator)new DeviceEnumerator();
        IMMDeviceCollection? collection = null;
        try
        {
            Check(enumerator.EnumAudioEndpoints(0, 1, out collection));
            Check(collection.GetCount(out uint count));
            var results = new List<AudioDevice> { new("default", "跟隨系統預設輸出") };
            for (uint i = 0; i < count; i++)
            {
                Check(collection.Item(i, out IMMDevice device));
                IPropertyStore? properties = null;
                try
                {
                    Check(device.GetId(out string id));
                    Check(device.OpenPropertyStore(0, out properties));
                    var key = new PropertyKey { Format = new("A45C254E-DF1C-4EFD-8020-67D146A850E0"), Id = 14 };
                    Check(properties.GetValue(ref key, out PropVariant value));
                    string name = value.Type == 31 ? Marshal.PtrToStringUni(value.Pointer) ?? id : id;
                    PropVariantClear(ref value);
                    results.Add(new(id, name));
                }
                finally { Release(properties); Release(device); }
            }
            return results;
        }
        finally { Release(collection); Release(enumerator); }
    }

    /// <summary>專用 MTA 執行緒維持 COM 與音訊資源的同執行緒生命週期。</summary>
    public Task RunAsync(string deviceId, CancellationToken token)
    {
        var completion = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        var thread = new Thread(() =>
        {
            try { CaptureLoop(deviceId, token); completion.TrySetResult(); }
            catch (Exception error) { completion.TrySetException(error); }
        }) { IsBackground = true, Name = "WASAPI Loopback" };
        thread.SetApartmentState(ApartmentState.MTA);
        thread.Start();
        return completion.Task;
    }

    /// <summary>裝置中斷及預設輸出切換時重新開啟；停止訊號可打斷等待。</summary>
    private void CaptureLoop(string selectedId, CancellationToken token)
    {
        while (!token.IsCancellationRequested)
        {
            try { CaptureDevice(selectedId, token); }
            catch (Exception error) when (error is COMException or InvalidOperationException)
            {
                Status?.Invoke($"音訊裝置暫不可用，正在恢復（{error.GetType().Name}）");
                token.WaitHandle.WaitOne(1000);
            }
        }
    }

    /// <summary>讀取播放引擎的原生格式，轉為單聲道後以有界狀態重取樣。</summary>
    private void CaptureDevice(string selectedId, CancellationToken token)
    {
        var enumerator = (IMMDeviceEnumerator)new DeviceEnumerator();
        IMMDevice? device = null;
        IAudioClient? client = null;
        IAudioCaptureClient? capture = null;
        IntPtr format = IntPtr.Zero;
        bool started = false;
        try
        {
            Check(selectedId == "default" ? enumerator.GetDefaultAudioEndpoint(0, 1, out device) : enumerator.GetDevice(selectedId, out device));
            Check(device.GetId(out string openedId));
            Guid audioId = typeof(IAudioClient).GUID;
            Check(device.Activate(ref audioId, 23, IntPtr.Zero, out object audioObject));
            client = (IAudioClient)audioObject;
            Check(client.GetMixFormat(out format));
            var wave = Marshal.PtrToStructure<WaveFormat>(format);
            bool ieeeFloat = wave.Tag == 3 || (wave.Tag == 0xfffe && Marshal.PtrToStructure<Guid>(format + 24) == new Guid("00000003-0000-0010-8000-00aa00389b71"));
            if (wave.Channels == 0 || wave.Rate is < 8000 or > 384000 || wave.Bits is not (16 or 24 or 32))
                throw new InvalidOperationException("音效裝置提供不支援的 PCM 格式");
            Guid session = Guid.Empty;
            Check(client.Initialize(0, 0x00020000, 1_000_000, 0, format, ref session));
            Guid captureId = typeof(IAudioCaptureClient).GUID;
            Check(client.GetService(ref captureId, out object captureObject));
            capture = (IAudioCaptureClient)captureObject;
            var resampler = new StreamingResampler((int)wave.Rate);
            Check(client.Start());
            started = true;
            Status?.Invoke($"音訊擷取中 · {wave.Rate} Hz · {wave.Channels} 聲道");
            var clock = Stopwatch.StartNew();
            double lastData = 0, lastCheck = 0, lastMeter = 0;
            while (!token.IsCancellationRequested)
            {
                Check(capture.GetNextPacketSize(out uint packet));
                while (packet > 0)
                {
                    Check(capture.GetBuffer(out IntPtr pointer, out uint frames, out uint flags, out _, out _));
                    float[] mono;
                    try { mono = Decode(pointer, checked((int)frames), wave, ieeeFloat, (flags & 2) != 0); }
                    finally { Check(capture.ReleaseBuffer(frames)); }
                    float[] normalized = resampler.Convert(mono);
                    if (normalized.Length > 0) Samples?.Invoke(normalized);
                    if (clock.Elapsed.TotalSeconds - lastMeter >= .08)
                    {
                        double peak = mono.Length == 0 ? 0 : mono.Max(x => Math.Abs((double)x));
                        double[] points = Enumerable.Range(0, 64).Select(i => mono.Length == 0 ? 0d : (double)mono[Math.Min(mono.Length - 1, i * mono.Length / 64)]).ToArray();
                        Meter?.Invoke(peak, points);
                        lastMeter = clock.Elapsed.TotalSeconds;
                    }
                    lastData = clock.Elapsed.TotalSeconds;
                    Check(capture.GetNextPacketSize(out packet));
                }
                // 未播放音訊時 WASAPI 可能不送封包；補上對應靜音以完成尾句。
                if (clock.Elapsed.TotalSeconds - lastData > .05)
                {
                    Samples?.Invoke(new float[320]);
                    Meter?.Invoke(0, new double[64]);
                    lastData += .02;
                }
                if (selectedId == "default" && clock.Elapsed.TotalSeconds - lastCheck > 1)
                {
                    Check(enumerator.GetDefaultAudioEndpoint(0, 1, out IMMDevice current));
                    try { Check(current.GetId(out string id)); if (id != openedId) { Status?.Invoke("偵測到預設輸出切換"); return; } }
                    finally { Release(current); }
                    lastCheck = clock.Elapsed.TotalSeconds;
                }
                token.WaitHandle.WaitOne(10);
            }
        }
        finally
        {
            if (started) client?.Stop();
            if (format != IntPtr.Zero) Marshal.FreeCoTaskMem(format);
            Release(capture); Release(client); Release(device); Release(enumerator);
        }
    }

    /// <summary>支援常見 PCM16/24/32 與 Float32，無音訊封包不讀取空指標。</summary>
    private static float[] Decode(IntPtr pointer, int frames, WaveFormat wave, bool ieeeFloat, bool silent)
    {
        float[] mono = new float[frames];
        if (silent || pointer == IntPtr.Zero) return mono;
        byte[] bytes = new byte[checked(frames * wave.Align)];
        Marshal.Copy(pointer, bytes, 0, bytes.Length);
        int width = wave.Bits / 8;
        for (int frame = 0; frame < frames; frame++)
        {
            double sum = 0;
            for (int channel = 0; channel < wave.Channels; channel++)
            {
                int i = frame * wave.Align + channel * width;
                double sample = wave.Bits switch
                {
                    16 => BitConverter.ToInt16(bytes, i) / 32768d,
                    24 => ((bytes[i] | bytes[i + 1] << 8 | bytes[i + 2] << 16) << 8 >> 8) / 8388608d,
                    _ when ieeeFloat => BitConverter.ToSingle(bytes, i),
                    _ => BitConverter.ToInt32(bytes, i) / 2147483648d
                };
                sum += double.IsFinite(sample) ? sample : 0;
            }
            mono[frame] = (float)Math.Clamp(sum / wave.Channels, -1, 1);
        }
        return mono;
    }

    /// <summary>將 HRESULT 轉為可控的 COM 錯誤。</summary>
    private static void Check(int result) { if (result < 0) Marshal.ThrowExceptionForHR(result); }

    /// <summary>只在擁有 COM 物件的執行緒上釋放。</summary>
    private static void Release(object? value) { if (value is not null && Marshal.IsComObject(value)) Marshal.FinalReleaseComObject(value); }

    [StructLayout(LayoutKind.Sequential, Pack = 2)] private struct WaveFormat { public ushort Tag, Channels; public uint Rate, BytesPerSecond; public ushort Align, Bits, Extra; }
    [StructLayout(LayoutKind.Sequential)] private struct PropertyKey { public Guid Format; public uint Id; }
    [StructLayout(LayoutKind.Explicit, Size = 24)] private struct PropVariant { [FieldOffset(0)] public ushort Type; [FieldOffset(8)] public IntPtr Pointer; }
    [DllImport("ole32.dll")] private static extern int PropVariantClear(ref PropVariant value);

    // COM 宣告順序必須完全符合 Windows SDK 的介面 vtable。
    [ComImport, Guid("BCDE0395-E52F-467C-8E3D-C4579291692E")] private class DeviceEnumerator { }
    [ComImport, Guid("A95664D2-9614-4F35-A746-DE8DB63617E6"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    private interface IMMDeviceEnumerator
    {
        [PreserveSig] int EnumAudioEndpoints(int flow, uint mask, out IMMDeviceCollection devices);
        [PreserveSig] int GetDefaultAudioEndpoint(int flow, int role, out IMMDevice device);
        [PreserveSig] int GetDevice([MarshalAs(UnmanagedType.LPWStr)] string id, out IMMDevice device);
    }
    [ComImport, Guid("0BD7A1BE-7A1A-44DB-8397-CC5392387B5E"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    private interface IMMDeviceCollection { [PreserveSig] int GetCount(out uint count); [PreserveSig] int Item(uint index, out IMMDevice device); }
    [ComImport, Guid("D666063F-1587-4E43-81F1-B948E807363F"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    private interface IMMDevice
    {
        [PreserveSig] int Activate(ref Guid id, uint context, IntPtr parameters, [MarshalAs(UnmanagedType.IUnknown)] out object instance);
        [PreserveSig] int OpenPropertyStore(uint access, out IPropertyStore store);
        [PreserveSig] int GetId([MarshalAs(UnmanagedType.LPWStr)] out string id);
        [PreserveSig] int GetState(out uint state);
    }
    [ComImport, Guid("886D8EEB-8CF2-4446-8D02-CDBA1DBDCF99"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    private interface IPropertyStore
    {
        [PreserveSig] int GetCount(out uint count); [PreserveSig] int GetAt(uint index, out PropertyKey key);
        [PreserveSig] int GetValue(ref PropertyKey key, out PropVariant value);
    }
    [ComImport, Guid("1CB9AD4C-DBFA-4C32-B178-C2F568A703B2"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    private interface IAudioClient
    {
        [PreserveSig] int Initialize(int share, uint flags, long duration, long periodicity, IntPtr format, ref Guid session);
        [PreserveSig] int GetBufferSize(out uint frames); [PreserveSig] int GetStreamLatency(out long latency);
        [PreserveSig] int GetCurrentPadding(out uint frames); [PreserveSig] int IsFormatSupported(int mode, IntPtr format, out IntPtr closest);
        [PreserveSig] int GetMixFormat(out IntPtr format); [PreserveSig] int GetDevicePeriod(out long normal, out long minimum);
        [PreserveSig] int Start(); [PreserveSig] int Stop(); [PreserveSig] int Reset(); [PreserveSig] int SetEventHandle(IntPtr handle);
        [PreserveSig] int GetService(ref Guid id, [MarshalAs(UnmanagedType.IUnknown)] out object service);
    }
    [ComImport, Guid("C8ADBD64-E71E-48A0-A4DE-185C395CD317"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    private interface IAudioCaptureClient
    {
        [PreserveSig] int GetBuffer(out IntPtr buffer, out uint frames, out uint flags, out ulong position, out ulong timestamp);
        [PreserveSig] int ReleaseBuffer(uint frames); [PreserveSig] int GetNextPacketSize(out uint frames);
    }
}
