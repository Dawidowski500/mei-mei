"""Running a scan: read every store, post new alerts and save the results."""

import sys
import time
from concurrent.futures import ThreadPoolExecutor, as_completed

from ..models import Availability, Category, Retailer
from ..stores import fx
from ..stores.fetch import fetch
from . import fakes, state
from .files import locked, read_json, save_json, save_text, state_dir
from .ranking import BestListings, record, scan_report
from .targets import Thresholds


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
        scan_started_at = time.time_ns()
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
        blocked_path = directory / f"discord-{channel}.blocked.json"
        blocked_urls, _ = fakes.read(blocked_path)
        best = BestListings(thresholds, blocked_urls)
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
        for message_id in fakes.pending_before(blocked_path, scan_started_at):
            try:
                poster.delete_message(message_id)
            except Exception as error:
                log(f"Could not delete fake alert {message_id}: {error}")
            else:
                fakes.deleted(blocked_path, message_id)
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
