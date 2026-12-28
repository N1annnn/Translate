"""以 Argos 官方模型／tokenizer 執行 CTranslate2，避免載入無關的 Torch／分句模型。"""
from collections import OrderedDict, deque
import contextlib
import json
import os
import re
import sys

_MAX_LINE = 100_000
_packages = None
_converter = None
_routes = {}
_models = OrderedDict()
_device = "cpu"
_compute_type = "int8"
_requested_device = "auto"
_warnings = []
_dll_handles = []


class ShortSegmentSentencizer:
    """音訊已短分段；以標點與有界文字切句，不額外載入分句神經網路。"""
    def split_sentences(self, text):
        result = []
        for sentence in re.split(r"(?<=[.!?。！？])\s*", text):
            sentence = sentence.strip()
            while sentence:
                end = min(250, len(sentence))
                if end < len(sentence):
                    space = sentence.rfind(" ", 0, end)
                    if space > end // 2:
                        end = space
                result.append(sentence[:end])
                sentence = sentence[end:].lstrip()
        return result


def _choose_device(device):
    """只偵測既有執行依賴，不安裝驅動或 CUDA。"""
    global _device, _compute_type
    import ctranslate2
    supported = ctranslate2.get_supported_compute_types(device)
    if device == "cuda":
        _compute_type = "int8_float16" if "int8_float16" in supported else "float16" if "float16" in supported else "auto"
    else:
        _compute_type = "int8" if "int8" in supported else "float32"
    _device = device


def initialize():
    """讀取已安裝的官方 Argos 套件；模型僅在第一次需要時載入並常駐重用。"""
    global _packages, _converter, _requested_device
    if _packages is not None:
        return
    cuda_directory = os.environ.get("LIVE_CAPTION_CUDA_DIR")
    if sys.platform == "win32" and cuda_directory and os.path.isdir(cuda_directory):
        _dll_handles.append(os.add_dll_directory(cuda_directory))
    import ctranslate2
    from argostranslate import package
    from opencc import OpenCC
    _requested_device = os.environ.get("LIVE_CAPTION_TRANSLATION_DEVICE", "auto")
    if _requested_device not in ("auto", "cpu", "cuda"):
        raise ValueError("UnsupportedDevice")
    try:
        gpu_count = ctranslate2.get_cuda_device_count() if _requested_device != "cpu" else 0
    except RuntimeError:
        if _requested_device == "cuda":
            raise
        gpu_count = 0
        _warnings.append("cuda_detection_failed_cpu_fallback")
    if _requested_device == "cuda" and not gpu_count:
        raise RuntimeError("CudaUnavailable")
    try:
        _choose_device("cuda" if gpu_count else "cpu")
    except RuntimeError:
        if _requested_device == "cuda":
            raise
        _choose_device("cpu")
        _warnings.append("cuda_unavailable_cpu_fallback")
    installed = {(p.from_code, p.to_code): p for p in package.get_installed_packages() if p.type == "translate"}
    if not installed:
        raise ValueError("LanguageModelMissing")
    _converter = OpenCC("s2twp")
    _packages = installed


def _route(language):
    """優先直接翻譯，缺少直達模型時才沿既有語言模型尋找最短路徑。"""
    if language in _routes:
        return _routes[language]
    pending = deque([(language, [])])
    visited = {language}
    while pending:
        current, path = pending.popleft()
        if current == "zh":
            _routes[language] = path
            return path
        for pair in _packages:
            if pair[0] == current and pair[1] not in visited:
                visited.add(pair[1])
                pending.append((pair[1], path + [pair]))
    raise ValueError("TranslationRouteMissing")


def _model(pair):
    """最多常駐四條語言邊；自動模式遇到 CUDA 依賴錯誤時回到 CPU。"""
    global _models
    import ctranslate2
    if pair in _models:
        _models.move_to_end(pair)
        return _models[pair]
    pkg = _packages[pair]
    options = dict(device=_device, compute_type=_compute_type, inter_threads=1,
                   intra_threads=max(1, min(16, int(os.environ.get("ARGOS_INTRA_THREADS", "2")))))
    try:
        model = ctranslate2.Translator(str(pkg.package_path / "model"), **options)
    except RuntimeError:
        if _device != "cuda" or _requested_device != "auto":
            raise
        _models.clear()
        _choose_device("cpu")
        _warnings.append("cuda_initialization_failed_cpu_fallback")
        options.update(device=_device, compute_type=_compute_type)
        model = ctranslate2.Translator(str(pkg.package_path / "model"), **options)
    _models[pair] = model
    while len(_models) > 4:
        _models.popitem(last=False)
    return model


def translate(request):
    """固定 beam=2，使用正式 tokenizer 與 NMT 權重；限制輸出長度防止退化重複。"""
    with contextlib.redirect_stdout(sys.stderr):
        initialize()
        source = request["source"]
        language = request["language"]
        if not isinstance(source, str) or not source.strip() or len(source) > 20_000:
            raise ValueError("InvalidSource")
        if language == "auto":
            raise ValueError("ExplicitLanguageRequired")
        for entry in sorted(request.get("glossary", []), key=lambda e: -len(e["source"])):
            if entry["source"]:
                source = source.replace(entry["source"], entry["target"])
        for pair in _route(language):
            pkg = _packages[pair]
            model = _model(pair)
            sentences = ShortSegmentSentencizer().split_sentences(source)
            if not sentences:
                raise ValueError("EmptySource")
            tokens = [pkg.tokenizer.encode(sentence) for sentence in sentences]
            prefix = [[pkg.target_prefix]] * len(tokens) if pkg.target_prefix else None
            options = dict(target_prefix=prefix, replace_unknowns=True,
                max_batch_size=32, batch_type="tokens", beam_size=2, num_hypotheses=1,
                length_penalty=0.2, return_scores=False, max_decoding_length=256,
            )
            try:
                batches = model.translate_batch(tokens, **options)
            except RuntimeError:
                if _device != "cuda" or _requested_device != "auto":
                    raise
                _models.clear()
                _choose_device("cpu")
                _warnings.append("cuda_execution_failed_cpu_fallback")
                batches = _model(pair).translate_batch(tokens, **options)
            source = pkg.tokenizer.decode([token for batch in batches for token in batch.hypotheses[0]])
            if pkg.target_prefix:
                source = source.removeprefix(pkg.target_prefix)
            source = source.lstrip()
        return _converter.convert(source)


def main():
    """序號配對與有界 JSON 協定仍與 Rust、保留的 .NET 啟動器相容。"""
    sys.stdin.reconfigure(encoding="utf-8")
    sys.stdout.reconfigure(encoding="utf-8")
    while True:
        line = sys.stdin.readline(_MAX_LINE + 1)
        if not line:
            break
        request = {}
        try:
            if len(line.encode("utf-8")) > _MAX_LINE:
                raise ValueError("InputTooLarge")
            request = json.loads(line)
            if request.get("op") == "initialize":
                with contextlib.redirect_stdout(sys.stderr):
                    initialize()
                result = {"ready": True}
            else:
                result = {"translation": translate(request)}
            result.update(device=_device, computeType=_compute_type, warnings=_warnings)
        except Exception as error:
            result = {"error": type(error).__name__, "device": _device, "computeType": _compute_type}
        if isinstance(request, dict) and "requestId" in request:
            result["requestId"] = request["requestId"]
        print(json.dumps(result, ensure_ascii=False), flush=True)
        if len(line) > _MAX_LINE or not line.endswith("\n"):
            break


if __name__ == "__main__":
    main()
