"""Scanning every store, ranking the results and deciding what to alert on."""

import sys
import time
from concurrent.futures import ThreadPoolExecutor, as_completed
from dataclasses import dataclass

from . import fx, state
from .fetch import fetch
from .files import config_dir, locked, read_json, save_json, save_text, state_dir
from .models import RAM_CAPACITIES, Availability, Category, RamTier, Retailer


@dataclass
class Thresholds:
    """Alert targets in whole euros."""

    gpu_under_eur: int | None
    ram_under_eur: dict[int, int]

    @classmethod
    def default(cls):
        return cls(850, {16: 150, 32: 300, 64: 600})

    @classmethod
    def from_json(cls, data):
        def euros(value):
            if type(value) is not int or value < 0:
                raise ValueError(f"alert targets must be whole euro amounts, not {value!r}")
            return value

        # ps5_pro_under_eur is accepted and ignored so that old config files still load.
        known = {"gpu_under_eur", "ram_under_eur", "ps5_pro_under_eur"}
        if not isinstance(data, dict) or set(data) - known:
            raise ValueError(f"alerts.json may only contain {', '.join(sorted(known))}")
        default = cls.default()
        gpu = data.get("gpu_under_eur", default.gpu_under_eur)
        ram = data.get("ram_under_eur", default.ram_under_eur)
        if not isinstance(ram, dict):
            raise ValueError("ram_under_eur must map kit sizes to euro amounts")
        return cls(
            None if gpu is None else euros(gpu),
            {int(size): euros(value) for size, value in ram.items()},
        )

    @classmethod
    def load(cls):
        data = read_json(config_dir() / "alerts.json")
        return cls.default() if data is None else cls.from_json(data)

    def to_json(self):
        return {
            "gpu_under_eur": self.gpu_under_eur,
            "ram_under_eur": {
                str(size): self.ram_under_eur[size] for size in sorted(self.ram_under_eur)
            },
        }

    def target(self, category, offer):
        """The target for a listing in cents, if it has one."""
        if category is Category.GPU:
            euros = self.gpu_under_eur
        else:
            euros = self.ram_under_eur.get(offer.ram_gb)
        return euros * 100 if euros else None


@dataclass(frozen=True)
class Priced:
    cents: int
    delivered: bool


# The other two things a check can observe about a listing.
UNKNOWN = "unknown"
ABOVE_OR_UNAVAILABLE = "above or unavailable"


def observe(offer, rate):
    if offer.availability in (Availability.UNAVAILABLE, Availability.INCOMING):
        return ABOVE_OR_UNAVAILABLE
    if offer.availability is Availability.UNKNOWN:
        return UNKNOWN
    delivered = offer.delivered
    price = offer.price if delivered is None else delivered
    if price is None:
        return UNKNOWN
    if offer.retailer.currency == "£":
        if rate is None:
            return UNKNOWN
        price = rate.to_eur(price)
    return Priced(price, delivered is not None)


def under(observation, target):
    if isinstance(observation, Priced) and observation.cents >= target:
        return ABOVE_OR_UNAVAILABLE
    return observation


# A watch is (kit size, tier) for RAM, or GPU_WATCH.
GPU_WATCH = (0, 0)


def watch_label(watch):
    if watch == GPU_WATCH:
        return Category.GPU.label
    size, tier = watch
    return f"{size} GB DDR5 · {tier.label}"


def deal(watch, offer, priced, cached_at=None):
    data = {
        "watch": watch_label(watch),
        "title": offer.title,
        "url": offer.url,
        "retailer": offer.retailer.label,
        "cents": priced.cents,
        "delivered": priced.delivered,
        "estimated": offer.retailer.currency == "£",
    }
    if cached_at is not None:
        data["cached_at"] = cached_at
    return data


def rank(ranking, watch, offer, priced, target, cached_at=None):
    """Keeps the cheapest deal per watch, preferring a known delivered price on a tie."""
    old = ranking.get(watch)
    if old is None or (priced.cents, not priced.delivered) < (
        old[0]["cents"],
        not old[0]["delivered"],
    ):
        ranking[watch] = (deal(watch, offer, priced, cached_at), target)


def ordered(ranking):
    return [ranking[watch][0] for watch in sorted(ranking)]


class BestListings:
    def __init__(self, thresholds, blocked=frozenset()):
        self.all = {}
        self.amazon = {}
        self.other = {}  # every store except Amazon
        self.ram_sizes = sorted(
            set(RAM_CAPACITIES)
            | {size for size, target in thresholds.ram_under_eur.items() if target > 0}
        )
        self.blocked = set(blocked)  # URLs of listings marked as fake in Discord

    def watch_labels(self):
        watches = [GPU_WATCH] + [(size, tier) for size in self.ram_sizes for tier in RamTier]
        return [watch_label(watch) for watch in watches]

    def watch(self, category, offer):
        """The watch a listing competes in, or None if it shouldn't be shown at all."""
        if offer.url in self.blocked:
            return None
        if category is Category.GPU:
            return GPU_WATCH
        tier = RamTier.from_title(offer.title)
        if offer.ram_gb not in self.ram_sizes or tier is None:
            return None
        return (offer.ram_gb, tier)

    def consider(self, category, offer, target, rate):
        """Ranks a listing and returns what it means for its alert."""
        observation = observe(offer, rate)
        if isinstance(observation, Priced):
            watch = self.watch(category, offer)
            if watch is None:
                return ABOVE_OR_UNAVAILABLE
            for ranking in (self.all, self.amazon if offer.retailer.is_amazon else self.other):
                rank(ranking, watch, offer, observation, target)
        return ABOVE_OR_UNAVAILABLE if target is None else under(observation, target)

    def add_amazon_fallbacks(self, snapshots, failed, rate):
        """Shows saved prices for failed Amazon checks where there is nothing fresh."""
        cached = {}
        for category, retailer in failed:
            snapshot = snapshots[category]
            cached_at = snapshot.checked.get(retailer)
            if cached_at is None:
                continue
            for offer in snapshot.offers_from(retailer):
                watch = self.watch(category, offer)
                if watch is None or watch in self.amazon:
                    continue
                observation = observe(offer, rate)
                if isinstance(observation, Priced):
                    rank(cached, watch, offer, observation, None, cached_at)
        self.amazon.update(cached)


def record(active, key, observation, notify):
    """True if an alert was sent, False if the listing was rearmed, otherwise None.

    `notify` raises if the alert couldn't be sent, so it is retried next time.
    """
    if isinstance(observation, Priced) and key not in active:
        notify(observation)
        active.add(key)
        return True
    if observation == ABOVE_OR_UNAVAILABLE and key in active:
        active.remove(key)
        return False
    return None


def scan_report(thresholds, best, **fields):
    """The summary of a scan that the dashboard and commands read."""
    return {
        **fields,
        "targets": thresholds.to_json(),
        "deals": [
            best.all[watch][0]
            for watch in sorted(best.all)
            if best.all[watch][1] is not None and best.all[watch][0]["cents"] < best.all[watch][1]
        ],
        "current_best": ordered(best.all),
        "amazon_best": ordered(best.amazon),
        "other_best": ordered(best.other),
        "comparison_watches": best.watch_labels(),
    }


def log(message):
    print(message, file=sys.stderr, flush=True)


def fetch_all(pages):
    """Reads every store at once. Yields (category, retailer, catalog or error)."""

    def store(retailer):
        results = []
        for category in Category:
            try:
                results.append((category, retailer, fetch(retailer, category, pages)))
            except Exception as error:  # one broken store must not stop the scan
                results.append((category, retailer, error))
        return results

    with ThreadPoolExecutor(max_workers=len(Retailer)) as pool:
        for future in as_completed([pool.submit(store, retailer) for retailer in Retailer]):
            yield from future.result()


def check(pages, poster):
    """Runs one scan and posts any new alerts. Returns how many were sent."""
    directory = state_dir()
    channel = poster.channel_id
    with locked(directory / f"discord-{channel}.check.lock"):
        thresholds = Thresholds.load()
        alert_path = directory / f"discord-{channel}.json"
        active = set(read_json(alert_path, []))
        rate_path = directory / "eur-gbp.xml"
        rate = fx.load(rate_path)
        price_path = directory / "prices.json"
        snapshots = state.load(price_path)

        try:
            rate, xml = fx.fetch()
        except Exception as error:  # fall back to the cached rate
            if rate is None:
                log(f"GBP alerts need an ECB exchange rate: {error}")
        else:
            try:
                save_text(rate_path, xml)
            except OSError as error:
                log(f"Could not save ECB rate: {error}")

        catalogs = []
        failed = []
        for category, retailer, result in fetch_all(pages):
            if isinstance(result, Exception):
                failed.append((category, retailer))
                log(f"{retailer.label} {category.label}: {result}")
            else:
                if result.warning:
                    log(f"{retailer.label} {category.label}: {result.warning}")
                catalogs.append((category, retailer, result))

        sent = 0
        notification_error = None
        best = BestListings(
            thresholds, read_json(directory / f"discord-{channel}.blocked.json", [])
        )
        for category, _, catalog in catalogs:
            for offer in catalog.offers:
                target = thresholds.target(category, offer)
                observation = best.consider(category, offer, target, rate)

                def notify(priced, offer=offer, target=target, paused=notification_error):
                    if paused:
                        raise RuntimeError("Discord delivery paused until the next check")
                    poster.notify(offer, priced.cents, priced.delivered, target)

                key = f"{category.label}:{offer.history_key}"
                try:
                    changed = record(active, key, observation, notify)
                except Exception as error:
                    notification_error = notification_error or error
                    continue
                if changed is not None:
                    save_json(alert_path, sorted(active))
                    sent += changed

        amazon_failed = sorted(
            (pair for pair in failed if pair[1].is_amazon),
            key=lambda pair: (pair[0], list(Retailer).index(pair[1])),
        )
        best.add_amazon_fallbacks(snapshots, amazon_failed, rate)
        partial = sum(1 for _, _, catalog in catalogs if catalog.warning)
        report = scan_report(
            thresholds,
            best,
            checked_at=int(time.time()),
            complete=len(catalogs) - partial,
            partial=partial,
            failed=len(failed),
            sent=sent,
            notification_failed=notification_error is not None,
            amazon_failed=[
                f"{retailer.label} {category.label}" for category, retailer in amazon_failed
            ],
            amazon_uk_rate_missing=rate is None
            and any(
                retailer is Retailer.AMAZON_UK
                and any(
                    offer.availability is Availability.IN_STOCK and offer.price is not None
                    for offer in catalog.offers
                )
                for _, retailer, catalog in catalogs
            ),
        )
        try:
            save_json(directory / f"discord-{channel}.scan.json", report)
        except OSError as error:
            log(f"Could not save Discord scan summary: {error}")
        if not catalogs:
            raise RuntimeError("none of the stores could be refreshed")
        for category, retailer, catalog in catalogs:
            try:
                state.update(price_path, category, retailer, catalog.offers, not catalog.warning)
            except (OSError, ValueError) as error:
                log(f"Could not save {retailer.label} {category.label} prices: {error}")
        print(f"Alert check finished. {sent} notifications sent.", flush=True)
        if notification_error:
            raise notification_error
        return sent


def watch(pages, interval_seconds, poster):
    """Scans forever."""
    while True:
        started = time.monotonic()
        try:
            check(pages, poster)
        except Exception as error:  # try again at the next interval
            log(f"Alert check failed: {error}")
        time.sleep(max(0, interval_seconds - (time.monotonic() - started)))
