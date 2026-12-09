"""Tests for the Discord launcher's rendering of the watcher's scan report.

The fixture is also serialised byte-for-byte by a Rust test, so a change to the
report shape on either side fails CI.
"""

import json
import sys
import unittest
from pathlib import Path

import discord

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT))
import discord_gateway as gateway  # noqa: E402

REPORT = json.loads((ROOT / "tests" / "fixtures" / "scan_report.json").read_text(encoding="utf-8"))


def without(key):
    return {name: value for name, value in REPORT.items() if name != key}


class PanelTests(unittest.TestCase):
    def test_panels_keep_existing_keys_and_add_ps5_pro(self):
        panels = gateway.panel_embeds(discord, REPORT)
        self.assertEqual(set(panels), {"current_best", "ps5_pro", "status"})
        self.assertEqual(panels["current_best"].title, "Current Best")

    def test_panels_before_the_first_scan(self):
        panels = gateway.panel_embeds(discord, None)
        self.assertEqual(set(panels), {"current_best", "ps5_pro", "status"})
        self.assertIn("Waiting", panels["ps5_pro"].description)

    def test_gpu_and_ram_comparison_is_unchanged_by_ps5_pro(self):
        embed = gateway.current_best_embed(discord, REPORT)
        self.assertEqual([field.name for field in embed.fields], ["RX 9070 XT"])

    def test_status_lists_every_target(self):
        _, targets = gateway.scan_status(REPORT)
        self.assertEqual(
            targets,
            "RX 9070 XT under €850, 16 GB DDR5 under €150, 32 GB DDR5 under €300, PS5 Pro under €750",
        )

    def test_status_still_works_with_a_report_from_before_ps5_pro(self):
        old = dict(REPORT, targets={"gpu_under_eur": 850, "ram_under_eur": {"16": 150}})
        self.assertEqual(
            gateway.scan_status(old)[1], "RX 9070 XT under €850, 16 GB DDR5 under €150"
        )

    def test_deals_reply_still_lists_gpu_deals(self):
        report_file = ROOT / "tests" / "fixtures" / "scan_report.json"
        reply = gateway.scan_reply(report_file, "deals")
        self.assertIn("RX 9070 XT · €849.99 · Paradigit", reply)


class Ps5ProEmbedTests(unittest.TestCase):
    def setUp(self):
        self.embed = gateway.ps5_pro_embed(discord, REPORT)

    def test_one_field_per_retailer_in_report_order(self):
        self.assertEqual([f.name for f in self.embed.fields], ["Smyths", "DID Electrical", "Very"])

    def test_in_stock_row_shows_price_and_buy_link(self):
        value = self.embed.fields[0].value
        self.assertIn("🟢 In stock", value)
        self.assertIn("€749.99", value)
        self.assertIn("[Buy at Smyths](https://www.smythstoys.com/ps5-pro)", value)

    def test_cached_row_is_marked_and_keeps_its_stock_state(self):
        value = self.embed.fields[1].value
        self.assertIn("🔴 Out of stock", value)
        self.assertIn("cached <t:1796799000:R>", value)

    def test_failed_row_without_a_listing_has_no_link_or_price(self):
        value = self.embed.fields[2].value
        self.assertIn("price unavailable", value)
        self.assertIn("check failed, no saved listing", value)
        self.assertNotIn("](", value)

    def test_failed_checks_show_the_reason(self):
        for index in (1, 2):
            self.assertIn("⚠️ requesting the PS5 Pro listing: http status: 403", self.embed.fields[index].value)
        self.assertNotIn("⚠️", self.embed.fields[0].value)

    def test_reports_without_an_error_field_still_render(self):
        listing = {key: value for key, value in REPORT["ps5_pro"][2].items() if key != "error"}
        self.assertNotIn("⚠️", gateway.console_line(listing))

    def test_alert_target_is_shown_or_reported_off(self):
        self.assertIn("under €750", self.embed.description)
        off = dict(REPORT, targets=dict(REPORT["targets"], ps5_pro_under_eur=None))
        self.assertIn("Price alerts are off", gateway.ps5_pro_embed(discord, off).description)

    def test_old_scan_without_ps5_pro_asks_for_a_rebuild(self):
        embed = gateway.ps5_pro_embed(discord, without("ps5_pro"))
        self.assertIn("older watcher build", embed.description)
        self.assertEqual(len(embed.fields), 0)

    def test_urls_with_markdown_characters_cannot_break_the_link(self):
        listing = dict(REPORT["ps5_pro"][0], url="https://example.com/a(b) c")
        line = gateway.console_line(listing)
        self.assertIn("(https://example.com/a%28b%29%20c)", line)

    def test_embed_fits_discord_limits(self):
        self.assertLessEqual(len(self.embed), 6000)
        self.assertLessEqual(len(self.embed.fields), 25)
        for field in self.embed.fields:
            self.assertLessEqual(len(field.value), 1024)


class MarkdownLinkTests(unittest.TestCase):
    def test_links_escape_brackets_and_spaces(self):
        self.assertEqual(
            gateway.markdown_link("Shop", "https://e.com/a(b) c"), "[Shop](https://e.com/a%28b%29%20c)"
        )

    def test_missing_or_oversized_urls_fall_back_to_plain_text(self):
        self.assertEqual(gateway.markdown_link("Shop", None), "Shop")
        self.assertEqual(gateway.markdown_link("Shop", ""), "Shop")
        self.assertEqual(gateway.markdown_link("Shop", "https://e.com/" + "a" * 300), "Shop")

    def test_comparison_line_links_the_retailer(self):
        deal = REPORT["current_best"][0]
        self.assertIn("[Paradigit](https://example.com/gpu)", gateway.comparison_line("All stores", deal))


class CommandRegistrationTests(unittest.TestCase):
    def test_all_four_commands_are_defined_and_launcher_compiles(self):
        source = (ROOT / "discord_gateway.py").read_text(encoding="utf-8")
        compile(source, "discord_gateway.py", "exec")
        for name in ("status", "deals", "current-best", "ps5-pro"):
            self.assertIn(f'"{name}":', source)
            self.assertIn(f'name="{name}"', source)


if __name__ == "__main__":
    unittest.main()
