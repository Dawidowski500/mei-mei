"""Persist fake listings and alert messages waiting for the next scan to delete them."""

import time

from .files import read_json, save_json


def read(path):
    """Return blocked listing URLs and queued message IDs, migrating the old URL-list format."""
    data = read_json(path, [])
    if isinstance(data, list):
        blocked, pending = data, {}
    elif isinstance(data, dict):
        blocked = data.get("blocked_urls", [])
        pending = data.get("pending_deletes", {})
    else:
        raise ValueError("expected a list of blocked URLs or a fake-listing object")
    if not isinstance(blocked, list) or any(not isinstance(url, str) for url in blocked):
        raise ValueError("expected blocked_urls to be a list of URLs")
    if not isinstance(pending, dict):
        raise ValueError("expected pending_deletes to be a message-ID map")
    queued = {}
    for message_id, marked_at in pending.items():
        try:
            parsed_id = int(message_id)
        except (TypeError, ValueError):
            raise ValueError("expected pending delete keys to be Discord message IDs") from None
        if parsed_id <= 0 or type(marked_at) is not int or marked_at <= 0:
            raise ValueError("expected pending delete values to be positive timestamps")
        queued[parsed_id] = marked_at
    return set(blocked), queued


def _save(path, blocked, pending):
    save_json(
        path,
        {
            "blocked_urls": sorted(blocked),
            "pending_deletes": {str(key): pending[key] for key in sorted(pending)},
        },
    )


def set_blocked(path, url, blocked):
    urls, pending = read(path)
    if blocked:
        urls.add(url)
    else:
        urls.discard(url)
    _save(path, urls, pending)


def set_fake(path, url, message_id, blocked):
    """Block/unblock a URL and queue/cancel its alert deletion in one atomic state write."""
    urls, pending = read(path)
    if blocked:
        urls.add(url)
        pending[message_id] = time.time_ns()
    else:
        urls.discard(url)
        pending.pop(message_id, None)
    _save(path, urls, pending)


def pending_before(path, scan_started_at):
    """Message IDs faked before this scan started."""
    _, pending = read(path)
    return sorted(
        message_id
        for message_id, marked_at in pending.items()
        if marked_at < scan_started_at
    )


def deleted(path, message_id):
    """Forget a queued deletion after Discord confirms deletion or says it is already gone."""
    urls, pending = read(path)
    if message_id in pending:
        pending.pop(message_id)
        _save(path, urls, pending)
