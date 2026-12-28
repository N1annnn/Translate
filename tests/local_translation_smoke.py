"""以已安裝的英／韓／日模型實測橋接；不下載模型、不擷取音訊、不呼叫付費 API。"""
import json
import os
from pathlib import Path
import queue
import subprocess
import threading
import time


def main():
    root = Path(__file__).resolve().parents[1]
    output = root / "artifacts" / "latency-fix"
    output.mkdir(parents=True, exist_ok=True)
    models = root / "runtime-data" / "translation-models"
    python = root / ".tools" / "offline-python" / "Scripts" / "python.exe"
    if not models.is_dir() or not python.is_file():
        raise RuntimeError("請先明確執行 scripts/setup-offline.ps1 安裝本機翻譯")
    env = os.environ.copy()
    env.update({
        "PYTHONIOENCODING": "utf-8", "ARGOS_PACKAGES_DIR": str(models),
        "ARGOS_CHUNK_TYPE": "NONE",  # 驗證舊啟動器也由橋接修正。
        "ARGOS_DEVICE_TYPE": "cpu", "ARGOS_MODEL_PROVIDER": "OPENNMT",
        "ARGOS_INTRA_THREADS": "2", "ARGOS_INTER_THREADS": "1",
        "OMP_NUM_THREADS": "2", "MKL_NUM_THREADS": "2", "OPENBLAS_NUM_THREADS": "2",
        "XDG_DATA_HOME": str(root / "runtime-data/.argos-state/data"),
        "XDG_CACHE_HOME": str(root / "runtime-data/.argos-state/cache"),
        "XDG_CONFIG_HOME": str(root / "runtime-data/.argos-state/config"),
    })
    requests = [
        {"op": "initialize"},
        {"language": "en", "source": "Hello. It is good to see you today."},
        {"language": "en", "source": "Please wait here for a moment."},
        {"language": "ja", "source": "今日は良い天気です。"},
        {"language": "ja", "source": "少し待ってください。"},
        {"language": "ko", "source": "오늘 날씨가 좋습니다."},
        {"language": "ko", "source": "잠시 기다려 주세요."},
    ]
    report = {"kind": "real-local-translation", "audioCaptured": False, "paidRequests": False, "qualityValidated": False, "assertionScope": "protocol and nonempty Han output, not semantic accuracy", "threads": 2, "responses": [], "passed": False}
    with (output / "translation-stderr.log").open("w", encoding="utf-8") as stderr:
        process = subprocess.Popen([str(python), "-u", str(root / "providers/local/argos_bridge.py")], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=stderr, text=True, encoding="utf-8", env=env)
        lines = queue.Queue()

        def read():
            for line in process.stdout:
                lines.put(line)
            lines.put(None)

        reader = threading.Thread(target=read, daemon=True)
        reader.start()
        try:
            for request_id, request in enumerate(requests, 1):
                request["requestId"] = request_id
                clock = time.monotonic()
                process.stdin.write(json.dumps(request, ensure_ascii=False) + "\n")
                process.stdin.flush()
                line = lines.get(timeout=60 if request_id == 1 else 30)
                if line is None:
                    raise RuntimeError("翻譯行程提前退出")
                value = json.loads(line)
                value["milliseconds"] = round((time.monotonic() - clock) * 1000, 1)
                value["language"] = request.get("language", "initialization")
                report["responses"].append(value)
                assert value.get("requestId") == request_id and "error" not in value
                if request_id == 1:
                    assert value.get("ready") is True
                else:
                    assert any("\u3400" <= char <= "\u9fff" for char in value.get("translation", ""))
            process.stdin.close()
            process.wait(timeout=5)
            report["exitCode"] = process.returncode
            report["passed"] = process.returncode == 0
        finally:
            if process.poll() is None:
                process.kill()
                process.wait(timeout=5)
            reader.join(timeout=2)
            (output / "translation-smoke.json").write_text(json.dumps(report, ensure_ascii=False, indent=2), encoding="utf-8")
    print(json.dumps(report, ensure_ascii=True))
    assert report["passed"]


if __name__ == "__main__":
    main()
