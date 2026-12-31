"""兩個獨立 Windows 核心程式的產品命令驗證；只使用 artifacts 與 localhost。"""
import argparse
import concurrent.futures
import datetime
import json
import pathlib
import subprocess
import time
import uuid


class CoreProcess:
    """配對邀請僅透過記憶體轉交，不把命令或回覆寫入檔案。"""
    def __init__(self, executable, root):
        root.mkdir(parents=True, exist_ok=True)
        self.process = subprocess.Popen(
            [str(executable), "--data-dir", str(root)], stdin=subprocess.PIPE,
            stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True,
            encoding="utf-8", creationflags=subprocess.CREATE_NO_WINDOW,
        )
        self.reader = concurrent.futures.ThreadPoolExecutor(max_workers=1)
        try:
            self.initial = self.response()
        except BaseException:
            self.process.kill()
            self.process.wait(timeout=5)
            self.process.stdin.close()
            self.process.stdout.close()
            self.reader.shutdown(wait=False, cancel_futures=True)
            raise

    def response(self):
        line = self.reader.submit(self.process.stdout.readline).result(timeout=20)
        if not line:
            raise RuntimeError("測試核心已提前退出")
        result = json.loads(line)
        if not result.get("ok"):
            raise RuntimeError("測試命令失敗；不輸出輸入或授權內容")
        return result["data"]

    def call(self, op, **values):
        self.process.stdin.write(json.dumps({"op": op, **values}, ensure_ascii=False) + "\n")
        self.process.stdin.flush()
        return self.response()

    def close(self):
        try:
            if self.process.poll() is None:
                self.call("shutdown")
                self.process.stdin.close()
                self.process.wait(timeout=10)
            if self.process.returncode:
                raise RuntimeError("測試核心退出碼非零")
        finally:
            if self.process.poll() is None:
                self.process.kill()
                self.process.wait(timeout=5)
            self.process.stdout.close()
            self.reader.shutdown(wait=False, cancel_futures=True)


def wait(check):
    until = time.monotonic() + 15
    while time.monotonic() < until:
        result = check()
        if result:
            return result
        time.sleep(.08)
    raise RuntimeError("同步驗證逾時；不輸出授權內容")


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--cli", type=pathlib.Path, required=True)
    args = parser.parse_args()
    project = pathlib.Path(__file__).resolve().parent.parent
    output = project / "artifacts" / "permanent-sync" / ("process-" + datetime.datetime.now().strftime("%Y%m%d-%H%M%S-") + uuid.uuid4().hex[:8])
    output.mkdir(parents=True)
    cores = []
    result = {"passed": False, "audioCaptured": False, "modelsLoaded": False,
              "paidRequests": False, "transport": "real localhost TLS1.3/WSS",
              "processRestart": False, "dataDirectory": str(output), "stages": []}

    def start(name):
        core = CoreProcess(args.cli.resolve(), output / name)
        cores.append(core)
        initial = core.initial
        assert initial["syncHost"] is None and initial["syncReceiver"] is None
        assert initial["live"]["running"] is False
        assert initial["pairing"]["error"] is None
        result["coreVersion"] = initial["coreVersion"]
        return core

    try:
        source, receiver = start("source"), start("receiver")
        entry = {"source": "새로운 용어", "target": "新詞", "language": "ko", "topic": "自行編寫的命令測試", "profile": "smoke-sync"}
        source.call("putTerm", term=entry)
        source.call("syncHostStart", address="127.0.0.1", port=0)
        invitation = source.call("syncInvitation")["invitation"]
        receiver.call("syncConnect", invitation=invitation, name="獨立程式測試接收端", remember=True)
        del invitation
        pending = wait(lambda: source.call("snapshot")["syncHost"]["pending"])
        source.call("syncApprove", id=pending[0]["id"], allow=True, remember=True)
        connected = wait(lambda: (state if (state := receiver.call("snapshot"))["syncReceiver"]["connected"] else None))
        assert connected["syncReceiver"]["remembered"] is True
        source_id = connected["pairing"]["sources"][0]["id"]
        device_id = connected["syncReceiver"]["deviceId"]
        result["stages"].append("explicit pairing and both-side permanent consent")

        source.call("syncDictionarySend", peerId=device_id, profile="smoke-sync")
        incoming = wait(lambda: receiver.call("snapshot")["dictionaryInbox"])
        assert receiver.call("dictionary", profile="smoke-sync") == []
        preview = receiver.call("syncDictionaryPreview", id=incoming["id"])
        assert preview["preview"]["added"] == 1
        receiver.call("syncDictionaryApply", id=incoming["id"], revision=preview["preview"]["revision"], policy="keepLocal")
        assert receiver.call("dictionary", profile="smoke-sync") == [entry]
        result["stages"].append("source to receiver; preview without apply; explicit atomic merge")

        updated = {**entry, "target": "本機修改的譯名"}
        receiver.call("putTerm", term=updated)
        receiver.call("syncDictionarySend", profile="smoke-sync")
        incoming = wait(lambda: source.call("snapshot")["dictionaryInbox"])
        preview = source.call("syncDictionaryPreview", id=incoming["id"])
        assert preview["preview"]["conflicts"] == 1
        source.call("syncDictionaryDiscard", id=incoming["id"])
        assert source.call("dictionary", profile="smoke-sync") == [entry]
        receiver.call("syncDictionarySend", profile="smoke-sync")
        incoming = wait(lambda: source.call("snapshot")["dictionaryInbox"])
        preview = source.call("syncDictionaryPreview", id=incoming["id"])
        source.call("syncDictionaryApply", id=incoming["id"], revision=preview["preview"]["revision"], policy="useIncoming")
        assert source.call("dictionary", profile="smoke-sync") == [updated]
        assert source.call("history") == [] and receiver.call("history") == []
        result["stages"].append("receiver to source; conflict preview; discard; incoming policy; no history")

        old_pids = [source.process.pid, receiver.process.pid]
        receiver.close(); source.close()
        source, receiver = start("source"), start("receiver")
        assert all(core.process.pid not in old_pids for core in [source, receiver])
        assert len(source.initial["pairing"]["peers"]) == 1
        assert len(receiver.initial["pairing"]["sources"]) == 1
        host = source.call("syncHostStart", address="127.0.0.1", port=0)["syncHost"]
        assert host["fingerprint"] == source_id
        receiver.call("syncReconnect", id=source_id, address="127.0.0.1", port=host["port"])
        wait(lambda: receiver.call("snapshot")["syncReceiver"]["connected"])
        assert source.call("snapshot")["syncHost"]["pending"] == []
        assert receiver.call("snapshot")["dictionaryInbox"] is None
        result["processRestart"] = True
        result["stages"].append("two new processes; no auto start; stable identity; manual reconnect without new approval")

        source.call("syncRevoke", id=device_id)
        wait(lambda: not receiver.call("snapshot")["syncReceiver"]["running"])
        source.close(); source = start("source")
        assert source.initial["pairing"]["peers"] == []
        host = source.call("syncHostStart", address="127.0.0.1", port=0)["syncHost"]
        receiver.call("syncReconnect", id=source_id, port=host["port"])
        wait(lambda: not receiver.call("snapshot")["syncReceiver"]["running"])
        assert receiver.call("snapshot")["syncReceiver"]["error"] is not None
        assert source.call("snapshot")["syncHost"]["pending"] == []
        receiver.call("syncForget", id=source_id)
        assert receiver.call("snapshot")["pairing"]["sources"] == []
        result["stages"].append("revocation survives another source process restart; old token denied; forget source")
        result["passed"] = True
    finally:
        for core in reversed(cores):
            core.close()
        (output / "summary.json").write_text(json.dumps(result, ensure_ascii=False, indent=2), encoding="utf-8")
        print(json.dumps(result, ensure_ascii=False, indent=2))


if __name__ == "__main__":
    main()
