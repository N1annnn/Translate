"""分級及輪替日誌；不記錄原始字幕、音訊或請求內容。"""
import logging
from logging.handlers import RotatingFileHandler
from pathlib import Path
import re


class RedactFilter(logging.Filter):
    """遮蔽常見憑證樣式並移除例外 traceback 中的第三方 payload。"""
    def filter(self, record: logging.LogRecord) -> bool:
        """在格式化前遮蔽訊息；日誌僅保留安全錯誤摘要。"""
        text = record.getMessage()
        text = re.sub(r"sk-[A-Za-z0-9_\-]+", "[REDACTED]", text)
        text = re.sub(r"(?i)(Bearer\s+)\S+", r"\1[REDACTED]", text)
        record.msg, record.args, record.exc_info = text, (), None
        return True


def configure_logs(root: Path) -> Path:
    """建立最大 5 × 2 MB 的檔案日誌，避免長時間執行耗盡磁碟。"""
    directory = root / "logs"
    directory.mkdir(exist_ok=True)
    handler = RotatingFileHandler(directory / "app.log", maxBytes=2_000_000, backupCount=4, encoding="utf-8")
    handler.setFormatter(logging.Formatter("%(asctime)s %(levelname)s %(name)s %(message)s"))
    handler.addFilter(RedactFilter())
    logger = logging.getLogger("livecaption")
    logger.setLevel(logging.DEBUG)
    logger.addHandler(handler)
    return directory
