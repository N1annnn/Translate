"""Argos 真正離線翻譯；以 JSON Lines 與 .NET 核心通訊。"""
import contextlib
import json
import sys


def translate(request):
    """使用已安裝的翻譯路徑，字典先替換並以 OpenCC 轉換台灣繁體。"""
    # 將第三方函式庫輸出導向 stderr，避免破壞 stdout 的 JSON 協定。
    with contextlib.redirect_stdout(sys.stderr):
        import argostranslate.translate
        from opencc import OpenCC
        source = request["source"]
        language = request["language"]
        if language == "auto":
            raise ValueError("離線翻譯需明確來源語言或辨識引擎回傳語言")
        for entry in sorted(request.get("glossary", []), key=lambda e: -len(e["source"])):
            source = source.replace(entry["source"], entry["target"])
        if language != "zh":
            source = argostranslate.translate.translate(source, language, "zh")
        return OpenCC("s2twp").convert(source)


def main():
    """單一行程持續服務，錯誤不回顯原文或路徑。"""
    sys.stdin.reconfigure(encoding="utf-8")
    sys.stdout.reconfigure(encoding="utf-8")
    for line in sys.stdin:
        try:
            if len(line) > 100_000:
                raise ValueError("輸入過大")
            result = {"translation": translate(json.loads(line))}
        except Exception as error:
            result = {"error": type(error).__name__}
        print(json.dumps(result, ensure_ascii=False), flush=True)


if __name__ == "__main__":
    main()
