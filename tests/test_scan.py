"""Ranking, alert decisions and saved price history."""

import json
import os
import unittest
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest.mock import patch

from meimei.models import Availability, Category, Offer, RamTier, Retailer
from meimei.scan import fakes, ranking, scanner, state
from meimei.scan.targets import Thresholds
from meimei.stores import fx
from meimei.stores.fetch import Catalog

RAM, GPU = Category.RAM, Category.GPU
RATE = fx.parse('<Cube time="2026-12-09"><Cube currency="GBP" rate="0.8"/></Cube>')
FIXTURE = Path(__file__).parent / "fixtures" / "scan_report.json"


def offer(retailer, price, **changes):
    fields = {
        "id": "1",
        "title": "Test part DDR5 6000MHz CL30",
        "url": "https://example.com/product",
        "price": price,
        "stock": Availability.IN_STOCK,
        "retailer": retailer,
        **changes,
    }
    return Offer(**fields)


class AlertTests(unittest.TestCase):
    def test_targets_distinguish_delivered_from_checkout_prices(self):
        limits = Thresholds.default()
        gpu = offer(Retailer.PARADIGIT, 84_005)
        target = limits.target(GPU, gpu)
        self.assertEqual(target, 85_000)
        self.assertEqual(
            ranking.under(ranking.observe(gpu, None), target), ranking.ABOVE_OR_UNAVAILABLE
        )
        gpu.price = 84_004
        self.assertEqual(
            ranking.under(ranking.observe(gpu, None), target), ranking.Priced(84_999, True)
        )
        uk = offer(Retailer.OVERCLOCKERS, 60_000)
        self.assertEqual(ranking.observe(uk, None), ranking.UNKNOWN)
        self.assertEqual(ranking.observe(uk, RATE), ranking.Priced(75_000, False))
        for size, target in [(16, 15_000), (32, 30_000), (64, 60_000)]:
            ram = offer(Retailer.MEMORYC, target, ram_gb=size)
            self.assertEqual(limits.target(RAM, ram), target)
            self.assertEqual(
                ranking.under(ranking.observe(ram, None), target), ranking.ABOVE_OR_UNAVAILABLE
            )
        self.assertIsNone(limits.target(RAM, offer(Retailer.MEMORYC, 1, ram_gb=8)))

    def test_amazon_is_compared_above_target_and_unavailable_offers_are_not(self):
        amazon = offer(Retailer.AMAZON_IE, 86_000, stock=Availability.UNKNOWN)
        unavailable = offer(Retailer.AMAZON_DE, 70_000, stock=Availability.UNAVAILABLE)
        uk = offer(Retailer.AMAZON_UK, 69_600)
        other = offer(Retailer.PARADIGIT, 84_105)
        best = ranking.BestListings(Thresholds.default())
        for listing in (unavailable, other, uk, amazon):
            self.assertEqual(
                best.consider(GPU, listing, 85_000, RATE), ranking.ABOVE_OR_UNAVAILABLE
            )
        self.assertEqual(best.all[ranking.GPU_WATCH][0]["retailer"], "Paradigit")
        self.assertEqual(best.other[ranking.GPU_WATCH][0]["retailer"], "Paradigit")
        deal = best.amazon[ranking.GPU_WATCH][0]
        self.assertEqual((deal["retailer"], deal["cents"]), ("Amazon IE", 86_000))
        self.assertFalse(deal["delivered"])

    def test_eight_gb_is_compared_without_enabling_alerts(self):
        thresholds = Thresholds.default()
        listing = offer(Retailer.AMAZON_DE, 12_000, ram_gb=8)
        best = ranking.BestListings(thresholds)
        self.assertEqual(
            best.consider(RAM, listing, thresholds.target(RAM, listing), None),
            ranking.ABOVE_OR_UNAVAILABLE,
        )
        self.assertEqual(best.amazon[(8, RamTier.GOOD)][0]["cents"], 12_000)
        self.assertEqual(
            best.watch_labels(),
            ["RX 9070 XT"]
            + [f"{size} GB DDR5 · {tier}" for size in (8, 16, 32, 64) for tier in ("Good", "Mid")],
        )

    def test_failed_amazon_checks_only_fill_missing_comparisons(self):
        snapshots = [state.Snapshot(), state.Snapshot()]
        snapshots[RAM].checked = {Retailer.AMAZON_DE: 100, Retailer.AMAZON_IE: 200}
        snapshots[RAM].offers = [
            offer(Retailer.AMAZON_DE, 10_000, ram_gb=16),
            offer(Retailer.AMAZON_DE, 20_000, ram_gb=32),
            offer(Retailer.AMAZON_IE, 19_000, ram_gb=32),
            offer(Retailer.AMAZON_DE, 8_000, ram_gb=64, stock=Availability.UNAVAILABLE),
        ]
        best = ranking.BestListings(Thresholds.default())
        best.consider(RAM, offer(Retailer.AMAZON_IE, 13_000, ram_gb=16), 15_000, None)
        best.add_amazon_fallbacks(snapshots, [(RAM, Retailer.AMAZON_DE)], None)
        fresh = best.amazon[(16, RamTier.GOOD)][0]
        self.assertEqual((fresh["cents"], fresh.get("cached_at")), (13_000, None))
        cached = best.amazon[(32, RamTier.GOOD)][0]
        self.assertEqual((cached["cents"], cached["cached_at"]), (20_000, 100))
        self.assertNotIn((64, RamTier.GOOD), best.amazon)
        self.assertNotIn((32, RamTier.GOOD), best.all)

    def test_slow_ram_and_fake_listings_are_not_shown_or_alerted(self):
        def ram(name, title, price):
            url = f"https://example.com/{name}"
            return offer(Retailer.AMAZON_DE, price, url=url, title=title, ram_gb=32)

        fake = ram("fake", "DDR5 6000MHz CL30", 1_000)
        slow = ram("slow", "DDR5 4800MHz CL40", 2_000)
        mid = ram("mid", "DDR5 5600MHz CL40", 3_000)
        good = ram("good", "DDR5 6000MHz CL30", 4_000)
        best = ranking.BestListings(Thresholds.default(), {fake.url})
        for listing, alerted in [(fake, False), (slow, False), (mid, True), (good, True)]:
            observation = best.consider(RAM, listing, 30_000, None)
            self.assertEqual(observation != ranking.ABOVE_OR_UNAVAILABLE, alerted)
        self.assertEqual(best.all[(32, RamTier.GOOD)][0]["url"], good.url)
        self.assertEqual(best.all[(32, RamTier.MID)][0]["url"], mid.url)
        self.assertEqual(len(best.all), 2)

    def test_alerts_are_sent_once_and_rearm_after_stock_or_price_changes(self):
        priced = ranking.Priced(70_000, False)
        active = set()

        def broken(_):
            raise RuntimeError("Discord unavailable")

        def unexpected(_):
            raise AssertionError("should not notify")

        with self.assertRaises(RuntimeError):
            ranking.record(active, "key", priced, broken)
        self.assertEqual(active, set())
        self.assertIs(ranking.record(active, "key", priced, lambda _: None), True)
        self.assertIsNone(ranking.record(active, "key", ranking.UNKNOWN, unexpected))
        self.assertIsNone(ranking.record(active, "key", priced, unexpected))
        self.assertIs(
            ranking.record(active, "key", ranking.ABOVE_OR_UNAVAILABLE, unexpected), False
        )
        self.assertIs(ranking.record(active, "key", priced, lambda _: None), True)

    def test_config_with_an_old_ps5_target_loads_and_typos_are_rejected(self):
        config = Thresholds.from_json({"gpu_under_eur": 800, "ps5_pro_under_eur": 750})
        self.assertEqual(config.gpu_under_eur, 800)
        self.assertNotIn("ps5_pro_under_eur", config.to_json())
        for bad in ({"gpu_under": 800}, {"gpu_under_eur": "800"}, {"ram_under_eur": {"16": -1}}):
            with self.assertRaises(ValueError):
                Thresholds.from_json(bad)

    def test_scan_report_matches_the_shape_the_dashboard_reads(self):
        thresholds = Thresholds(850, {16: 150, 32: 300})
        best = ranking.BestListings(thresholds)
        gpu = offer(
            Retailer.PARADIGIT, 84_004, title="Test RX 9070 XT", url="https://example.com/gpu"
        )
        best.consider(GPU, gpu, 85_000, None)
        report = ranking.scan_report(
            thresholds,
            best,
            checked_at=1_796_800_000,
            complete=14,
            partial=1,
            failed=2,
            sent=1,
            notification_failed=False,
            amazon_failed=[],
            amazon_uk_rate_missing=False,
        )
        expected = json.loads(FIXTURE.read_text(encoding="utf-8"))
        expected["comparison_watches"] = best.watch_labels()
        self.assertEqual(report, expected)


class FakePoster:
    channel_id = 1

    def __init__(self):
        self.sent = []
        self.deleted = []

    def notify(self, offer, cents, delivered, target):
        self.sent.append((offer.url, cents, target))

    def delete_message(self, message_id):
        self.deleted.append(message_id)


class ScanTests(unittest.TestCase):
    def test_a_scan_alerts_once_and_saves_its_results(self):
        gpu = offer(Retailer.PARADIGIT, 70_000, title="Radeon RX 9070 XT")

        def stores(pages):
            yield GPU, Retailer.PARADIGIT, Catalog([gpu])
            yield GPU, Retailer.AMAZON_IE, RuntimeError("blocked")

        poster = FakePoster()
        with TemporaryDirectory() as directory:
            environment = {"XDG_STATE_HOME": directory, "XDG_CONFIG_HOME": directory}
            with (
                patch.dict(os.environ, environment),
                patch.object(scanner, "fetch_all", stores),
                patch.object(scanner.fx, "fetch", side_effect=OSError("offline")),
            ):
                self.assertEqual(scanner.check(3, poster), 1)
                self.assertEqual(scanner.check(3, poster), 0)
            saved = Path(directory) / "ram-gpu-watch"
            report = json.loads((saved / "discord-1.scan.json").read_text())
            self.assertEqual((report["complete"], report["failed"]), (1, 1))
            self.assertEqual(report["amazon_failed"], ["Amazon IE RX 9070 XT"])
            self.assertEqual(json.loads((saved / "discord-1.json").read_text()), ["RX 9070 XT:1"])
            self.assertEqual(state.load(saved / "prices.json")[GPU].history["1"]["low"], 70_995)
        self.assertEqual(poster.sent, [(gpu.url, 70_995, 85_000)])

    def test_fake_alert_is_deleted_after_the_next_scan_updates(self):
        gpu = offer(Retailer.PARADIGIT, 70_000, title="Radeon RX 9070 XT")

        def stores(pages):
            yield GPU, Retailer.PARADIGIT, Catalog([gpu])

        poster = FakePoster()
        with TemporaryDirectory() as directory:
            environment = {"XDG_STATE_HOME": directory, "XDG_CONFIG_HOME": directory}
            with patch.dict(os.environ, environment):
                blocked_path = Path(directory) / "ram-gpu-watch" / "discord-1.blocked.json"
                fakes.set_fake(blocked_path, gpu.url, 123, True)
                with (
                    patch.object(scanner, "fetch_all", stores),
                    patch.object(scanner.fx, "fetch", side_effect=OSError("offline")),
                ):
                    scanner.check(3, poster)
                blocked, pending = fakes.read(blocked_path)
        self.assertEqual(blocked, {gpu.url})
        self.assertEqual(pending, {})
        self.assertEqual(poster.deleted, [123])

    def test_fake_marked_during_a_scan_waits_for_the_following_scan(self):
        gpu = offer(Retailer.PARADIGIT, 70_000, title="Radeon RX 9070 XT")
        poster = FakePoster()
        with TemporaryDirectory() as directory:
            environment = {"XDG_STATE_HOME": directory, "XDG_CONFIG_HOME": directory}
            with patch.dict(os.environ, environment):
                blocked_path = Path(directory) / "ram-gpu-watch" / "discord-1.blocked.json"
                marked = False

                def stores(pages):
                    nonlocal marked
                    if not marked:
                        fakes.set_fake(blocked_path, gpu.url, 123, True)
                        marked = True
                    yield GPU, Retailer.PARADIGIT, Catalog([gpu])

                with (
                    patch.object(scanner, "fetch_all", stores),
                    patch.object(scanner.fx, "fetch", side_effect=OSError("offline")),
                ):
                    scanner.check(3, poster)
                    self.assertEqual(poster.deleted, [])
                    scanner.check(3, poster)
        self.assertEqual(poster.deleted, [123])


class StateTests(unittest.TestCase):
    def setUp(self):
        directory = TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.path = Path(directory.name) / "prices.json"

    def test_refresh_keeps_history_and_other_stores_and_categories(self):
        paradigit, amazon = Retailer.PARADIGIT, Retailer.AMAZON_UK
        state.update(self.path, RAM, paradigit, [offer(paradigit, 10000)], True)
        state.update(self.path, GPU, paradigit, [offer(paradigit, 80000)], True)
        state.update(self.path, RAM, amazon, [offer(amazon, 9500)], True)
        state.update(self.path, RAM, paradigit, [offer(paradigit, 12000)], True)
        ram, gpu = state.load(self.path)
        self.assertEqual(len(ram.offers), 2)
        self.assertEqual(ram.history["1"]["low"], 10995)
        self.assertEqual(ram.history["1"]["change"], 2000)
        self.assertEqual(ram.history["Amazon UK:1"]["low"], 9500)
        self.assertEqual(gpu.offers[0].delivered, 80995)

    def test_partial_refresh_keeps_cached_rows_and_check_time(self):
        store = Retailer.MEMORYC
        snapshot = state.Snapshot()
        snapshot.checked[store] = 10
        snapshot.offers.append(offer(store, 15000, id="2"))
        snapshot.record(store, [offer(store, 9000)], False)
        self.assertEqual(len(snapshot.offers), 2)
        self.assertEqual(snapshot.checked[store], 10)

    def test_old_files_load_as_paradigit_with_their_history(self):
        self.path.write_text(
            '[{"offers":[{"id":"1","title":"DDR5 2x16GB RAM kit","url":"https://www.paradigit.ie/",'
            '"price":10000,"stock":"InStock"},{"id":"2","title":"DDR5 32GB SO DIMM",'
            '"url":"https://www.amazon.ie/","price":3000,"stock":"InStock","retailer":"AmazonIe",'
            '"ram_gb":32}],"history":{"1":{"low":10995,"last":10995,"change":0}},"updated":10},'
            '{"offers":[],"history":{},"updated":null}]'
        )
        ram = state.load(self.path)[RAM]
        (listing,) = ram.offers
        self.assertEqual(listing.retailer, Retailer.PARADIGIT)
        self.assertEqual(listing.delivered, 10995)
        self.assertEqual(ram.history[listing.history_key]["low"], 10995)
        self.assertEqual(ram.checked[Retailer.PARADIGIT], 10)
        self.assertEqual(listing.ram_gb, 32)

    def test_a_third_section_is_ignored(self):
        self.path.write_text(
            '[{"offers":[],"history":{"k":{"low":1,"last":2,"change":3}}},'
            '{"offers":[],"history":{"g":{"low":7,"last":8,"change":9}}},'
            '{"offers":[{"retailer":"Smyths"}],"history":{}}]'
        )
        ram, gpu = state.load(self.path)
        self.assertEqual(ram.history["k"]["low"], 1)
        self.assertEqual(gpu.history["g"]["low"], 7)


if __name__ == "__main__":
    unittest.main()
