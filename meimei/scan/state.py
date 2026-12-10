"""Saved listings and price history."""

import time

from .files import locked, read_json, save_json
from ..models import Category, Offer, Retailer, is_laptop_ram


class Snapshot:
    """What is known about one category."""

    def __init__(self):
        self.offers: list[Offer] = []
        self.history: dict[str, dict[str, int]] = {}
        self.checked: dict[Retailer, int] = {}

    def offers_from(self, retailer):
        return [offer for offer in self.offers if offer.retailer is retailer]

    def record(self, retailer, offers, complete):
        for offer in offers:
            price = offer.tracked_price
            if price is None:
                continue
            history = self.history.setdefault(
                offer.history_key, {"low": price, "last": price, "change": 0}
            )
            history["change"] = price - history["last"]
            history["last"] = price
            history["low"] = min(history["low"], price)
        refreshed = {offer.id for offer in offers}
        # A partial refresh keeps older listings that it didn't see again.
        self.offers = [
            offer
            for offer in self.offers
            if offer.retailer is not retailer or (not complete and offer.id not in refreshed)
        ] + list(offers)
        if complete:
            self.checked[retailer] = int(time.time())

    def to_json(self):
        return {
            "offers": [offer.to_json() for offer in self.offers],
            "history": self.history,
            "checked": {retailer.key: at for retailer, at in self.checked.items()},
        }

    @classmethod
    def from_json(cls, data):
        snapshot = cls()
        snapshot.offers = [Offer.from_json(offer) for offer in data["offers"]]
        snapshot.history = data["history"]
        snapshot.checked = {
            Retailer.from_key(key): at for key, at in data.get("checked", {}).items()
        }
        # Very old files had a single timestamp, from when Paradigit was the only store.
        if data.get("updated") is not None:
            snapshot.checked.setdefault(Retailer.PARADIGIT, data["updated"])
        return snapshot


def load(path):
    """One snapshot per category, indexed by `Category`."""
    sections = read_json(path)
    snapshots = [Snapshot() for _ in Category]
    if sections is None:
        return snapshots
    try:
        # Any extra sections, left by an old experimental branch, are ignored.
        for index, section in enumerate(sections[: len(snapshots)]):
            snapshots[index] = Snapshot.from_json(section)
    except (KeyError, TypeError, AttributeError) as error:
        raise ValueError(f"reading saved prices: {error!r}") from error
    ram = snapshots[Category.RAM]
    ram.offers = [offer for offer in ram.offers if not is_laptop_ram(offer.title)]
    for offer in ram.offers:
        if offer.ram_gb is None:
            offer.ram_gb = Category.RAM.ram_capacity(offer.title)
    return snapshots


def update(path, category, retailer, offers, complete):
    """Merges one store's results into the saved file."""
    with locked(path.with_name("prices.lock")):
        snapshots = load(path)
        snapshots[category].record(retailer, offers, complete)
        save_json(path, [snapshot.to_json() for snapshot in snapshots])
