"""Tests for the Discord launcher's rendering of the watcher's scan report.

The fixture is also serialised exactly by a Rust test, so a change to the
report shape on either side fails CI.
"""

import json
import sys
import unittest
from pathlib import Path
from tempfile import TemporaryDirectory
from types import SimpleNamespace
from unittest.mock import AsyncMock

import discord

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT))
import discord_gateway as gateway  # noqa: E402

FIXTURE = ROOT / "tests" / "fixtures" / "scan_report.json"
REPORT = json.loads(FIXTURE.read_text(encoding="utf-8"))


class DashboardTests(unittest.TestCase):
    def test_amazon_and_other_stores_are_separate(self):
        text = gateway.dashboard_embed(discord, REPORT).description
        amazon, rest = text.split("### 🏬 Other stores")
        other, gpu = rest.split("### 🎮 GPU · RX 9070 XT")
        self.assertNotIn("example.com/gpu", amazon + other)
        self.assertIn("**Other stores**  **€850** [Paradigit](https://example.com/gpu) ✅", gpu)

    def test_ram_tiers_share_a_line_per_size(self):
        def deal(watch, cents, retailer):
            return {"watch": watch, "cents": cents, "retailer": retailer,
                    "url": "https://example.com/ram", "estimated": False}

        text = gateway.store_section(
            "📦 Amazon",
            [deal("32 GB DDR5 · Good", 43900, "Amazon DE"), deal("32 GB DDR5 · Mid", 29900, "Amazon IE")],
            ["32 GB DDR5 · Good", "32 GB DDR5 · Mid", "64 GB DDR5 · Good"],
            REPORT["targets"],
        )
        self.assertEqual(
            text,
            "### 📦 Amazon\n**RAM 32 GB**  🟢 **€439** [DE](https://example.com/ram)"
            "  ·  🟡 **€299** [IE](https://example.com/ram) ✅",
        )

    def test_before_the_first_scan(self):
        self.assertIn("Waiting", gateway.dashboard_embed(discord, None).description)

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


class FakeListingTests(unittest.TestCase):
    def test_reads_the_link_from_an_alert(self):
        content = "**Deal · Elara**\nSome RAM\n<https://example.com/ram>"
        self.assertEqual(gateway.alert_url(content), "https://example.com/ram")
        self.assertIsNone(gateway.alert_url("no link here"))

    def test_blocking_and_undo_are_saved(self):
        with TemporaryDirectory() as directory:
            path = Path(directory) / "blocked.json"
            gateway.set_blocked(path, "https://example.com/a", True)
            gateway.set_blocked(path, "https://example.com/b", True)
            gateway.set_blocked(path, "https://example.com/a", False)
            self.assertEqual(json.loads(path.read_text()), ["https://example.com/b"])


class ButtonTests(unittest.IsolatedAsyncioTestCase):
    async def test_fake_button_blocks_the_listing(self):
        interaction = SimpleNamespace(
            type=discord.InteractionType.component,
            data={"custom_id": "fake"},
            channel_id=1,
            message=SimpleNamespace(content="", embeds=[SimpleNamespace(url="https://example.com/ram")]),
            response=SimpleNamespace(edit_message=AsyncMock()),
        )
        with TemporaryDirectory() as directory:
            path = Path(directory) / "blocked.json"
            await gateway.handle_button(interaction, discord, 1, path)
            self.assertEqual(json.loads(path.read_text()), ["https://example.com/ram"])
        view = interaction.response.edit_message.await_args.kwargs["view"]
        self.assertEqual(view.children[0].url, "https://example.com/ram")
        self.assertEqual(view.children[1].custom_id, "unfake")


class CommandRegistrationTests(unittest.TestCase):
    def test_commands_are_defined_and_launcher_compiles(self):
        source = (ROOT / "discord_gateway.py").read_text(encoding="utf-8")
        compile(source, "discord_gateway.py", "exec")
        for name in ("status", "deals", "current-best"):
            self.assertIn(f'"{name}":', source)
            self.assertIn(f'name="{name}"', source)


if __name__ == "__main__":
    unittest.main()
