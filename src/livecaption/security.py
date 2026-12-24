"""Windows DPAPI 憑證儲存；密文只可由目前 Windows 使用者解密。"""
import ctypes
from ctypes import wintypes
from pathlib import Path
import sys


class Blob(ctypes.Structure):
    """對應 Win32 DATA_BLOB，避免以字串截斷包含零位元組的密文。"""
    _fields_ = [("cbData", wintypes.DWORD), ("pbData", ctypes.POINTER(ctypes.c_ubyte))]


def _crypt(data: bytes, decrypt: bool = False) -> bytes:
    """呼叫 DPAPI 並釋放 LocalAlloc 配置的輸出緩衝區。"""
    if sys.platform != "win32":
        raise RuntimeError("憑證儲存只支援 Windows DPAPI")
    buffer = ctypes.create_string_buffer(data)
    source = Blob(len(data), ctypes.cast(buffer, ctypes.POINTER(ctypes.c_ubyte)))
    target = Blob()
    crypt32 = ctypes.WinDLL("crypt32", use_last_error=True)
    kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)
    kernel32.LocalFree.argtypes = [ctypes.c_void_p]
    kernel32.LocalFree.restype = ctypes.c_void_p
    if decrypt:
        ok = crypt32.CryptUnprotectData(ctypes.byref(source), None, None, None, None, 1, ctypes.byref(target))
    else:
        ok = crypt32.CryptProtectData(ctypes.byref(source), "LiveCaption AI", None, None, None, 1, ctypes.byref(target))
    if not ok:
        raise ctypes.WinError(ctypes.get_last_error())
    try:
        return ctypes.string_at(target.pbData, target.cbData)
    finally:
        kernel32.LocalFree(target.pbData)


class CredentialStore:
    """只在必要呼叫時解密；不回傳至介面或記錄 Log。"""
    def __init__(self, root: Path):
        """指定目前使用者的加密檔案位置。"""
        self.path = root / "openai.dpapi"

    def set(self, key: str) -> None:
        """加密後原子保存；空字串代表刪除憑證。"""
        if not key.strip():
            self.path.unlink(missing_ok=True)
            return
        temporary = self.path.with_suffix(".tmp")
        temporary.write_bytes(_crypt(key.strip().encode("utf-8")))
        temporary.replace(self.path)

    def get(self) -> str:
        """取得目前帳戶可解密的 API Key，沒有憑證則回傳空字串。"""
        return _crypt(self.path.read_bytes(), True).decode("utf-8") if self.path.exists() else ""

