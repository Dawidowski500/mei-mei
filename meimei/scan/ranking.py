"""Ranking listings and deciding which ones to alert on."""

from dataclasses import dataclass

from ..models import RAM_CAPACITIES, Availability, Category, RamTier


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
