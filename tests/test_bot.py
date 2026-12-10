"""Tests for the dashboard, command replies, alert cards and the Fake button."""

import json
import unittest
from pathlib import Path
from tempfile import TemporaryDirectory
from types import SimpleNamespace
from unittest.mock import AsyncMock

import discord

from meimei.bot import buttons, cards, client, dashboard
from meimei.models import Availability, Offer, Retailer
from meimei.scan import fakes

FIXTURE = Path(__file__).parent / "fixtures" / "scan_report.json"
REPORT = json.loads(FIXTURE.read_text(encoding="utf-8"))


class DashboardTests(unittest.TestCase):
    def test_amazon_and_other_stores_are_separate(self):
        text = dashboard.dashboard_embed(REPORT).description
        amazon, rest = text.split("### 🏬 Other stores")
        other, gpu = rest.split("### 🎮 GPU · RX 9070 XT")
        self.assertNotIn("example.com/gpu", amazon + other)
        self.assertIn("**Other stores**  **€850** [Paradigit](https://example.com/gpu) ✅", gpu)

    def test_ram_tiers_share_a_line_per_size(self):
        def deal(watch, cents, retailer):
            return {
                "watch": watch,
                "cents": cents,
                "retailer": retailer,
                "url": "https://example.com/ram",
                "estimated": False,
            }

        text = dashboard.store_section(
            "📦 Amazon",
            [
                deal("32 GB DDR5 · Good", 43900, "Amazon DE"),
                deal("32 GB DDR5 · Mid", 29900, "Amazon IE"),
            ],
            ["32 GB DDR5 · Good", "32 GB DDR5 · Mid", "64 GB DDR5 · Good"],
            REPORT["targets"],
        )
        self.assertEqual(
            text,
            "### 📦 Amazon\n**RAM 32 GB**  🟢 **€439** [DE](https://example.com/ram)"
            "  ·  🟡 **€299** [IE](https://example.com/ram) ✅",
        )

    def test_before_the_first_scan(self):
        self.assertIn("Waiting", dashboard.dashboard_embed(None).description)

    def test_status_lists_every_target(self):
        _, targets = dashboard.scan_status(REPORT)
        self.assertEqual(
            targets, "RX 9070 XT under €850, 16 GB DDR5 under €150, 32 GB DDR5 under €300"
        )

    def test_deals_reply_lists_gpu_deals(self):
        reply = dashboard.scan_reply(FIXTURE, "deals")
        self.assertIn("RX 9070 XT · €849.99 · Paradigit", reply)

    def test_status_reply_includes_targets(self):
        self.assertIn("Targets: RX 9070 XT under €850", dashboard.scan_reply(FIXTURE, "status"))


class MarkdownLinkTests(unittest.TestCase):
    def test_links_escape_brackets_and_spaces(self):
        self.assertEqual(
            dashboard.markdown_link("Shop", "https://e.com/a(b) c"),
            "[Shop](https://e.com/a%28b%29%20c)",
        )

    def test_missing_or_oversized_urls_fall_back_to_plain_text(self):
        self.assertEqual(dashboard.markdown_link("Shop", None), "Shop")
        self.assertEqual(dashboard.markdown_link("Shop", ""), "Shop")
        self.assertEqual(dashboard.markdown_link("Shop", "https://e.com/" + "a" * 300), "Shop")


class FakeListingTests(unittest.TestCase):
    def test_reads_the_link_from_an_alert(self):
        content = "**Deal · Elara**\nSome RAM\n<https://example.com/ram>"
        self.assertEqual(buttons.alert_url(content), "https://example.com/ram")
        self.assertIsNone(buttons.alert_url("no link here"))

    def test_blocking_and_undo_are_saved(self):
        with TemporaryDirectory() as directory:
            path = Path(directory) / "blocked.json"
            buttons.set_blocked(path, "https://example.com/a", True)
            buttons.set_blocked(path, "https://example.com/b", True)
            buttons.set_blocked(path, "https://example.com/a", False)
            blocked, pending = fakes.read(path)
            self.assertEqual(blocked, {"https://example.com/b"})
            self.assertEqual(pending, {})

    def test_existing_blocked_url_lists_are_migrated(self):
        with TemporaryDirectory() as directory:
            path = Path(directory) / "blocked.json"
            path.write_text(json.dumps(["https://example.com/a"]))
            buttons.set_blocked(path, "https://example.com/b", True)
            blocked, pending = fakes.read(path)
            self.assertEqual(blocked, {"https://example.com/a", "https://example.com/b"})
            self.assertEqual(pending, {})


class ButtonTests(unittest.IsolatedAsyncioTestCase):
    async def test_fake_button_blocks_the_listing(self):
        interaction = SimpleNamespace(
            type=discord.InteractionType.component,
            data={"custom_id": "fake"},
            channel_id=1,
            message=SimpleNamespace(
                id=123,
                content="",
                embeds=[SimpleNamespace(url="https://example.com/ram")],
            ),
            response=SimpleNamespace(edit_message=AsyncMock()),
        )
        with TemporaryDirectory() as directory:
            path = Path(directory) / "blocked.json"
            await buttons.handle_button(interaction, 1, path)
            blocked, pending = fakes.read(path)
            self.assertEqual(blocked, {"https://example.com/ram"})
            self.assertEqual(set(pending), {123})
        view = interaction.response.edit_message.await_args.kwargs["view"]
        self.assertEqual(view.children[0].url, "https://example.com/ram")
        self.assertEqual(view.children[1].custom_id, "unfake")

    async def test_unfake_cancels_the_queued_deletion(self):
        interaction = SimpleNamespace(
            type=discord.InteractionType.component,
            data={"custom_id": "unfake"},
            channel_id=1,
            message=SimpleNamespace(
                id=123,
                content="",
                embeds=[SimpleNamespace(url="https://example.com/ram")],
            ),
            response=SimpleNamespace(edit_message=AsyncMock()),
        )
        with TemporaryDirectory() as directory:
            path = Path(directory) / "blocked.json"
            fakes.set_fake(path, "https://example.com/ram", 123, True)
            await buttons.handle_button(interaction, 1, path)
            blocked, pending = fakes.read(path)
            self.assertEqual(blocked, set())
            self.assertEqual(pending, {})


class AlertCardTests(unittest.TestCase):
    def test_cards_show_the_price_basis_link_and_disable_mentions(self):
        offer = Offer(
            id="1",
            title="Test DDR5 @everyone",
            url="https://www.amazon.co.uk/dp/B0DSWJL78F",
            price=19999,
            stock=Availability.IN_STOCK,
            retailer=Retailer.AMAZON_UK,
            ram_gb=16,
        )
        message = cards.payload(offer, 23499, False, 30000)
        card = message["embeds"][0]
        self.assertEqual(card["title"], "🎮 RX 9070 XT · ≈€234.99")
        self.assertEqual(card["url"], offer.url)
        self.assertIn("**Amazon UK** · check delivery at checkout", card["description"])
        self.assertTrue(card["description"].endswith("€65.01 under your €300.00 target"))
        self.assertEqual(message["allowed_mentions"]["parse"], [])
        link, fake = message["components"][0]["components"]
        self.assertEqual(link["url"], offer.url)
        self.assertEqual(fake["custom_id"], "fake")

        offer.title, offer.retailer = "Test DDR5 6000MHz CL30", Retailer.ELARA
        card = cards.payload(offer, 23499, True, None)["embeds"][0]
        self.assertEqual(card["title"], "🟢 16 GB Good RAM · €234.99")
        self.assertTrue(card["description"].endswith("**Elara** · delivered"))

    def test_short_rate_limits_retry_and_long_ones_wait_for_the_next_scan(self):
        self.assertEqual(cards.retry_delay(b'{"retry_after":0.5}'), 0.5)
        self.assertIsNone(cards.retry_delay(b'{"retry_after":120}'))
        self.assertIsNone(cards.retry_delay(b'{"retry_after":-1}'))


class ClientTests(unittest.IsolatedAsyncioTestCase):
    async def test_the_discord_client_can_be_created(self):
        created = client.create_client("token", 1)
        self.assertEqual(created.intents, discord.Intents.none())
        await created.close()


if __name__ == "__main__":
    unittest.main()
