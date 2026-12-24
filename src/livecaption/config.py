"""設定、資料路徑及效能預設；設定異常時保留損壞原檔。"""
from __future__ import annotations

from dataclasses import asdict, dataclass, field, fields
from pathlib import Path
import json
import os
import sys
import time

PRESETS = {
    "極速": {"segment_seconds": 2.2, "silence_ms": 350, "context_chars": 800},
    "平衡": {"segment_seconds": 4.0, "silence_ms": 600, "context_chars": 2000},
    "精準": {"segment_seconds": 8.0, "silence_ms": 900, "context_chars": 4500},
}


def data_dir() -> Path:
    """取得可寫資料夾；可攜版不需要開發者絕對路徑。"""
    override = os.environ.get("LIVECAPTION_DATA_DIR")
    exe_dir = Path(sys.executable).parent
    if override:
        root = Path(override).expanduser().resolve()
    elif getattr(sys, "frozen", False) and (exe_dir / "portable.flag").exists():
        root = exe_dir / "data"
    else:
        root = Path(os.environ.get("LOCALAPPDATA", str(Path.home()))) / "LiveCaptionAI"
    root.mkdir(parents=True, exist_ok=True)
    return root


@dataclass
class Settings:
    """所有可持續保存的設定；不包含任何明文憑證。"""
    device_name: str = "default"
    source_language: str = "auto"
    stt_provider: str = "local"
    translator: str = "openai"
    whisper_model: str = "tiny"
    compute_device: str = "auto"
    cloud_stt_model: str = "gpt-transcribe"
    realtime_model: str = "gpt-live-transcribe"
    translation_model: str = ""
    cloud_consent: bool = False
    save_history: bool = False
    theme: str = "dark"
    minimize_to_tray: bool = True
    mode: str = "平衡"
    segment_seconds: float = 4.0
    silence_ms: int = 600
    vad_threshold: float = 0.5
    overlap_ms: int = 200
    context_chars: int = 2000
    queue_limit: int = 6
    subtitle_seconds: float = 7.0
    font_family: str = "Microsoft JhengHei UI"
    font_size: int = 32
    source_font_size: int = 20
    text_color: str = "#ffffff"
    source_color: str = "#b6c5df"
    background_opacity: float = 0.72
    outline_width: int = 2
    bilingual: bool = True
    subtitle_lines: int = 3
    overlay_enabled: bool = True
    click_through: bool = False
    overlay_locked: bool = False
    overlay_geometry: list[int] = field(default_factory=list)
    dictionary_profile: str = "NMIXX"
    daily_budget: float = 1.0
    monthly_budget: float = 10.0
    fallback_local: bool = False
    input_per_million: float = 0.0
    cached_per_million: float = 0.0
    output_per_million: float = 0.0
    audio_per_minute: float = 0.0
    pricing_model: str = ""
    pricing_stt_model: str = ""
    prices_confirmed: bool = False
    max_output_tokens: int = 512

    def validate(self) -> None:
        """夾限資源與時序設定，避免損壞檔案導致無上限佇列。"""
        bounds = {"segment_seconds": (1.0, 20.0), "silence_ms": (200, 2000),
                  "vad_threshold": (0.1, 0.95), "overlap_ms": (0, 500),
                  "context_chars": (0, 8000), "queue_limit": (1, 20),
                  "subtitle_seconds": (1.0, 30.0), "font_size": (14, 80),
                  "source_font_size": (10, 64), "background_opacity": (0.0, 1.0),
                  "subtitle_lines": (1, 8), "max_output_tokens": (128, 2048),
                  "outline_width": (0, 5)}
        for name, (low, high) in bounds.items():
            setattr(self, name, min(high, max(low, getattr(self, name))))
        for name in ("daily_budget", "monthly_budget", "input_per_million",
                     "output_per_million", "cached_per_million", "audio_per_minute"):
            setattr(self, name, max(0.0, float(getattr(self, name))))
        if self.source_language not in {"auto", "ko", "ja", "en", "zh", "fr", "de", "es"}:
            self.source_language = "auto"
        if self.stt_provider not in {"local", "openai", "realtime"}:
            self.stt_provider = "local"
        if self.translator not in {"openai", "argos", "source"}:
            self.translator = "source"

    def apply_preset(self, name: str) -> None:
        """套用效能模式；其餘外觀與預算設定保持使用者選擇。"""
        self.mode = name
        for key, value in PRESETS[name].items():
            setattr(self, key, value)


def load_settings(root: Path) -> Settings:
    """驗證設定型別，失敗時保留原檔並回到安全預設值。"""
    path = root / "settings.json"
    if not path.exists():
        return Settings()
    try:
        raw = json.loads(path.read_text(encoding="utf-8"))
        default = Settings()
        clean = {}
        for f in fields(default):
            if f.name in raw:
                expected, value = getattr(default, f.name), raw[f.name]
                if isinstance(expected, float) and type(value) in (int, float):
                    clean[f.name] = float(value)
                elif type(value) is type(expected):
                    clean[f.name] = value
        result = Settings(**clean)
        result.validate()
        return result
    except (ValueError, OSError, TypeError):
        path.replace(root / f"settings.invalid-{int(time.time())}.json")
        return Settings()


def save_settings(root: Path, settings: Settings) -> None:
    """以原子替換寫入，避免異常關閉留下半份 JSON。"""
    settings.validate()
    target = root / "settings.json"
    temporary = root / "settings.json.tmp"
    temporary.write_text(json.dumps(asdict(settings), ensure_ascii=False, indent=2), encoding="utf-8")
    temporary.replace(target)

