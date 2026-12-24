"""從 Argos 官方套件索引安裝英、韓、日到中文所需的免費離線模型。"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import time


def main():
    """明確下載所選模型，模型、快取及設定均保存在指定目錄。"""
    parser = argparse.ArgumentParser()
    parser.add_argument("--models-dir", type=Path, required=True)
    args = parser.parse_args()
    root = args.models_dir.resolve()
    root.mkdir(parents=True, exist_ok=True)
    state = root.parent / ".argos-state"
    state.mkdir(parents=True, exist_ok=True)
    # 語言套件目錄只能包含套件；Argos 會把其中每個子目錄當作模型。
    for name in ("data", "cache", "config"):
        previous = root / ("." + name)
        destination = state / name
        if previous.is_dir() and not destination.exists():
            previous.rename(destination)
    os.environ.update({"ARGOS_PACKAGES_DIR": str(root), "XDG_DATA_HOME": str(state / "data"),
                       "XDG_CACHE_HOME": str(state / "cache"), "XDG_CONFIG_HOME": str(state / "config"),
                       "ARGOS_DEVICE_TYPE": "cpu", "ARGOS_MODEL_PROVIDER": "OPENNMT", "ARGOS_CHUNK_TYPE": "NONE"})
    import argostranslate.package
    import argostranslate.translate
    import opencc
    argostranslate.package.update_package_index()
    available = argostranslate.package.get_available_packages()
    installed = {(p.from_code, p.to_code) for p in argostranslate.package.get_installed_packages()}
    records = []
    for source, target in [("en", "zh"), ("ko", "en"), ("ja", "en")]:
        package = next(p for p in available if p.from_code == source and p.to_code == target)
        item = {"source": source, "target": target, "version": package.package_version,
                "official_links": package.links, "already_installed": (source, target) in installed}
        if (source, target) not in installed:
            print(f"Downloading offline model: {source} -> {target}", flush=True)
            path = Path(package.download())
            with path.open("rb") as model_file:
                item["sha256"] = hashlib.file_digest(model_file, "sha256").hexdigest()
            argostranslate.package.install_from_path(path)
        records.append(item)
    report = {"at": time.strftime("%Y-%m-%dT%H:%M:%S%z"), "models": records, "paid_requests": False,
              "note": "SHA-256 是本次下載的本機紀錄；Argos 索引未提供獨立上游雜湊，不能宣稱已比對上游雜湊。"}
    (root / "installed-models.json").write_text(json.dumps(report, ensure_ascii=False, indent=2), encoding="utf-8")
    print("Offline translation models ready.", flush=True)


if __name__ == "__main__":
    main()
