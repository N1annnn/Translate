using System.Runtime.InteropServices;
using System.Text;

namespace LiveCaption.Windows.Native;

/// <summary>Windows DPAPI 使用者範圍加密；不保存明文 API Key。</summary>
public sealed class CredentialStore(string root)
{
    private readonly string _path = Path.Combine(root, "openai.dpapi");
    public bool Exists => File.Exists(_path);
    /// <summary>供同步憑證使用相同 Windows 使用者範圍保護。</summary>
    public static byte[] Protect(byte[] value) => Crypt(value, false);
    /// <summary>解密本機同步憑證，不允許匯出明文私鑰到 UI。</summary>
    public static byte[] Unprotect(byte[] value) => Crypt(value, true);

    /// <summary>只在使用憑證時解密，不回填到 UI。</summary>
    public string Get() => Exists ? Encoding.UTF8.GetString(Crypt(File.ReadAllBytes(_path), true)) : "";

    /// <summary>空值刪除，其他值加密後原子替換。</summary>
    public void Set(string value)
    {
        if (string.IsNullOrWhiteSpace(value)) { File.Delete(_path); return; }
        File.WriteAllBytes(_path + ".tmp", Crypt(Encoding.UTF8.GetBytes(value.Trim()), false));
        File.Move(_path + ".tmp", _path, true);
    }

    /// <summary>所有非受控緩衝區均在 finally 釋放。</summary>
    private static byte[] Crypt(byte[] value, bool decrypt)
    {
        var input = new Blob { Size = value.Length, Data = Marshal.AllocHGlobal(value.Length) };
        var output = new Blob();
        try
        {
            Marshal.Copy(value, 0, input.Data, value.Length);
            bool success = decrypt ? CryptUnprotectData(ref input, IntPtr.Zero, IntPtr.Zero, IntPtr.Zero, IntPtr.Zero, 1, out output)
                : CryptProtectData(ref input, "LiveCaption AI", IntPtr.Zero, IntPtr.Zero, IntPtr.Zero, 1, out output);
            if (!success) throw new System.ComponentModel.Win32Exception(Marshal.GetLastWin32Error());
            var result = new byte[output.Size];
            Marshal.Copy(output.Data, result, 0, result.Length);
            return result;
        }
        finally { Marshal.FreeHGlobal(input.Data); if (output.Data != IntPtr.Zero) LocalFree(output.Data); }
    }

    [StructLayout(LayoutKind.Sequential)] private struct Blob { public int Size; public IntPtr Data; }
    [DllImport("crypt32.dll", CharSet = CharSet.Unicode, SetLastError = true)] [return: MarshalAs(UnmanagedType.Bool)]
    private static extern bool CryptProtectData(ref Blob data, string description, IntPtr entropy, IntPtr reserved, IntPtr prompt, uint flags, out Blob result);
    [DllImport("crypt32.dll", SetLastError = true)] [return: MarshalAs(UnmanagedType.Bool)]
    private static extern bool CryptUnprotectData(ref Blob data, IntPtr description, IntPtr entropy, IntPtr reserved, IntPtr prompt, uint flags, out Blob result);
    [DllImport("kernel32.dll")] private static extern IntPtr LocalFree(IntPtr memory);
}
