"""The ECB's pound to euro exchange rate."""

import re
import urllib.request

from .fetch import USER_AGENT

ECB_DAILY = "https://www.ecb.europa.eu/stats/eurofxref/eurofxref-daily.xml"
_SCALE = 1_000_000
_DATE = re.compile(r"""<Cube\s+time\s*=\s*["'](\d{4}-\d{2}-\d{2})["']""")
_GBP = re.compile(r"""<Cube\b[^>]*\bcurrency\s*=\s*["']GBP["'][^>]*>""")
_RATE = re.compile(r"""\brate\s*=\s*["'](\d{1,2})\.(\d{1,6})["']""")


class Rate:
    def __init__(self, pounds_per_euro_millionths):
        self._millionths = pounds_per_euro_millionths

    def to_eur(self, pence):
        """Euro cents, rounded to the nearest cent."""
        return (pence * _SCALE + self._millionths // 2) // self._millionths


def parse(xml):
    if not _DATE.search(xml):
        raise ValueError("ECB rate date missing")
    gbp = _GBP.search(xml)
    if not gbp:
        raise ValueError("ECB GBP rate missing")
    value = _RATE.search(gbp[0])
    if not value:
        raise ValueError("invalid ECB GBP rate")
    millionths = int(value[1]) * _SCALE + int(value[2].ljust(6, "0"))
    if millionths <= 0:
        raise ValueError("ECB GBP rate must be positive")
    return Rate(millionths)


def load(path):
    """The cached rate, if there is a readable one."""
    try:
        return parse(path.read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return None


def fetch():
    """Returns today's rate and the XML to cache."""
    request = urllib.request.Request(ECB_DAILY, headers={"User-Agent": USER_AGENT})
    with urllib.request.urlopen(request, timeout=8) as response:
        xml = response.read().decode("utf-8")
    return parse(xml), xml
