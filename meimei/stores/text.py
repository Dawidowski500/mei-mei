"""Helpers for reading store pages."""

import re

from ..models import Availability

_TAGS = re.compile(
    r"<!--.*?-->|<script\b[^>]*>.*?</script\s*>|<style\b[^>]*>.*?</style\s*>|<[^>]+>", re.I | re.S
)
_ENTITY = re.compile(r"&(#x[0-9a-fA-F]+|#\d+|[a-zA-Z]+);")
_ENTITIES = {
    "amp": "&",
    "quot": '"',
    "apos": "'",
    "nbsp": " ",
    "thinsp": " ",
    "lt": "<",
    "gt": ">",
    "euro": "€",
    "pound": "£",
    "ndash": "-",
    "mdash": "-",
    "minus": "-",
}


def _decode(match):
    name = match[1]
    if name in _ENTITIES:
        return _ENTITIES[name]
    if name.startswith("#"):
        try:
            return chr(int(name[2:], 16) if name.startswith("#x") else int(name[1:]))
        except (ValueError, OverflowError):
            pass
    return match[0]


def plain_text(html):
    """The visible text of an HTML fragment, with whitespace collapsed."""
    return " ".join(_ENTITY.sub(_decode, _TAGS.sub(" ", html)).split())


def money_parts(whole, fraction):
    """Cents from the two halves of a price, ignoring thousands separators."""
    try:
        cents = int(re.sub(r"[,. ]", "", whole)) * 100 + int(fraction)
    except ValueError:
        return None
    return cents if 0 < cents <= 100_000_000 else None


def stock_status(text):
    unavailable = (
        "out of stock",
        "not in stock",
        "not available",
        "sold out",
        "no longer available",
        "temporarily unavailable",
    )
    incoming = ("expected in", "expected today", "expected tomorrow", "expected on", "pre-order")
    if any(phrase in text for phrase in unavailable):
        return Availability.UNAVAILABLE
    if any(phrase in text for phrase in incoming):
        return Availability.INCOMING
    if "expected delivery:" in text or "in stock" in text:
        return Availability.IN_STOCK
    return Availability.UNKNOWN
