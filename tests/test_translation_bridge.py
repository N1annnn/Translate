"""測試分句、路徑與 GPU 失敗處理；模擬 GPU 不是實際 GPU 或翻譯品質驗證。"""
from collections import OrderedDict
import importlib.util
from pathlib import Path
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

_spec = importlib.util.spec_from_file_location("caption_bridge", Path(__file__).resolve().parents[1] / "providers/local/argos_bridge.py")
bridge = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(bridge)


class BridgeTests(unittest.TestCase):
    def test_short_segments_are_bounded_and_unicode_safe(self):
        text = "今天很好。" + "測試內容" * 400
        rows = bridge.ShortSegmentSentencizer().split_sentences(text)
        self.assertTrue(all(0 < len(row) <= 250 for row in rows))
        self.assertEqual("".join(rows), text)

    def test_shortest_installed_route_and_missing_language(self):
        with patch.multiple(bridge, _packages={("ko", "en"): None, ("en", "zh"): None, ("ko", "zh"): None}, _routes={}):
            self.assertEqual(bridge._route("ko"), [("ko", "zh")])
            self.assertEqual(bridge._route("zh"), [])
            with self.assertRaises(ValueError):
                bridge._route("ja")

    def test_auto_cuda_model_failure_falls_back_to_cpu(self):
        cpu_model = object()
        def create_model(_path, **kwargs):
            if kwargs["device"] == "cuda":
                raise RuntimeError("unit missing CUDA runtime")
            return cpu_model
        module = SimpleNamespace(Translator=Mock(side_effect=create_model), get_supported_compute_types=lambda _device: {"int8", "float32"})
        with patch.dict("sys.modules", {"ctranslate2": module}), patch.multiple(bridge, _packages={("en", "zh"): SimpleNamespace(package_path=Path("unit"))}, _models=OrderedDict(), _device="cuda", _compute_type="int8_float16", _requested_device="auto", _warnings=[]):
            self.assertIs(bridge._model(("en", "zh")), cpu_model)
            self.assertEqual(bridge._device, "cpu")
            self.assertIn("cuda_initialization_failed_cpu_fallback", bridge._warnings)

    def test_explicit_cuda_failure_is_reported(self):
        module = SimpleNamespace(Translator=Mock(side_effect=RuntimeError("unit CUDA failure")))
        with patch.dict("sys.modules", {"ctranslate2": module}), patch.multiple(bridge, _packages={("en", "zh"): SimpleNamespace(package_path=Path("unit"))}, _models=OrderedDict(), _device="cuda", _compute_type="int8_float16", _requested_device="cuda"):
            with self.assertRaises(RuntimeError):
                bridge._model(("en", "zh"))


if __name__ == "__main__":
    unittest.main()
