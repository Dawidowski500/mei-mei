"""Tests for the Discord launcher's rendering of the watcher's scan report.

The fixture is also serialised exactly by a Rust test, so a change to the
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

FIXTURE = ROOT / "tests" / "fixtures" / "scan_report.json"
REPORT = json.loads(FIXTURE.read_text(encoding="utf-8"))


class PanelTests(unittest.TestCase):
    def test_panels_are_current_best_and_status(self):
        panels = gateway.panel_embeds(discord, REPORT)
        self.assertEqual(set(panels), {"current_best", "status"})
        self.assertEqual(panels["current_best"].title, "Current Best")

    def test_panels_before_the_first_scan(self):
        panels = gateway.panel_embeds(discord, None)
        self.assertEqual(set(panels), {"current_best", "status"})
        self.assertIn("Waiting", panels["current_best"].description)

    def test_comparison_lists_the_watch(self):
        embed = gateway.current_best_embed(discord, REPORT)
        self.assertEqual([field.name for field in embed.fields], ["RX 9070 XT"])

    def test_status_lists_every_target(self):
        _, targets = gateway.scan_status(REPORT)
        self.assertEqual(
            targets, "RX 9070 XT under €850, 16 GB DDR5 under €150, 32 GB DDR5 under €300"
        )

    def test_deals_reply_lists_gpu_deals(self):
        reply = gateway.scan_reply(FIXTURE, "deals")
        self.assertIn("RX 9070 XT · €849.99 · Paradigit", reply)

    def test_status_reply_includes_targets(self):
        self.assertIn("Targets: RX 9070 XT under €850", gateway.scan_reply(FIXTURE, "status"))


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
    def test_commands_are_defined_and_launcher_compiles(self):
        source = (ROOT / "discord_gateway.py").read_text(encoding="utf-8")
        compile(source, "discord_gateway.py", "exec")
        for name in ("status", "deals", "current-best"):
            self.assertIn(f'"{name}":', source)
            self.assertIn(f'name="{name}"', source)


if __name__ == "__main__":
    unittest.main()
