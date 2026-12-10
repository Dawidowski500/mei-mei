"""Where data lives, and safe reading and writing of it."""

import fcntl
import json
import os
from contextlib import contextmanager
from pathlib import Path
from tempfile import NamedTemporaryFile

# The folder name predates the rewrite, so existing data is picked up.
APP_DIR = "ram-gpu-watch"


def _base_dir(variable, fallback):
    root = Path(os.environ.get(variable) or "")
    if not root.is_absolute():
        root = Path.home() / fallback
    return root / APP_DIR


def state_dir():
    return _base_dir("XDG_STATE_HOME", ".local/state")


def config_dir():
    return _base_dir("XDG_CONFIG_HOME", ".config")


def read_json(path, default=None):
    """The parsed file, or `default` if it doesn't exist."""
    try:
        return json.loads(path.read_text(encoding="utf-8"))
    except FileNotFoundError:
        return default


def save_text(path, text):
    """Replaces a file in one step, so a power cut can't leave half of it."""
    path.parent.mkdir(parents=True, exist_ok=True)
    with NamedTemporaryFile(mode="w", encoding="utf-8", dir=path.parent, delete=False) as temporary:
        pending = Path(temporary.name)
        try:
            temporary.write(text)
            temporary.flush()
            os.fsync(temporary.fileno())
        except BaseException:
            pending.unlink(missing_ok=True)
            raise
    try:
        pending.replace(path)
    finally:
        pending.unlink(missing_ok=True)


def save_json(path, value):
    save_text(path, json.dumps(value, ensure_ascii=False, separators=(",", ":")))


@contextmanager
def locked(path, busy_message=None):
    """Holds a file lock. With `busy_message`, fails instead of waiting for it."""
    path.parent.mkdir(parents=True, exist_ok=True)
    with path.open("a") as file:
        try:
            fcntl.flock(file, fcntl.LOCK_EX | (fcntl.LOCK_NB if busy_message else 0))
        except BlockingIOError:
            raise RuntimeError(busy_message) from None
        yield
