"""Run the Rust deal watcher alongside Discord presence and slash commands."""

import asyncio
from contextlib import suppress
import fcntl
import json
import os
import signal
import sys
from pathlib import Path
from tempfile import NamedTemporaryFile


def scan_path(channel_id):
    root = Path(os.environ.get("XDG_STATE_HOME") or "")
    if not root.is_absolute():
        root = Path.home() / ".local" / "state"
    return root / "ram-gpu-watch" / f"discord-{channel_id}.scan.json"


def read_scan(path):
    try:
        return json.loads(path.read_text(encoding="utf-8"))
    except FileNotFoundError:
        return None


def blocked_path(channel_id):
    return scan_path(channel_id).with_name(f"discord-{channel_id}.blocked.json")


def alert_url(content):
    """The listing URL on the last line of an alert message."""
    last = content.rsplit("\n", 1)[-1]
    if last.startswith("<http") and last.endswith(">"):
        return last[1:-1]
    return None


def set_blocked(path, url, blocked):
    try:
        urls = set(json.loads(path.read_text(encoding="utf-8")))
    except FileNotFoundError:
        urls = set()
    if blocked:
        urls.add(url)
    else:
        urls.discard(url)
    save_json(path, sorted(urls))


def fake_view(discord, blocked, url):
    view = discord.ui.View(timeout=None)
    if len(url) <= 512:
        view.add_item(discord.ui.Button(label="Open listing", url=url))
    if blocked:
        button = discord.ui.Button(label="Marked fake · Undo", custom_id="unfake", style=discord.ButtonStyle.secondary)
    else:
        button = discord.ui.Button(label="Fake", custom_id="fake", style=discord.ButtonStyle.danger)
    view.add_item(button)
    return view


async def handle_button(interaction, discord, channel_id, path):
    """Block or unblock an alert's listing. Other interactions are ignored."""
    if interaction.type != discord.InteractionType.component:
        return
    action = interaction.data.get("custom_id")
    if action not in ("fake", "unfake") or interaction.channel_id != channel_id:
        return
    blocked = action == "fake"
    message = interaction.message
    # Alerts posted before the card layout keep their link in the text.
    url = message.embeds[0].url if message.embeds else alert_url(message.content)
    try:
        if url is None:
            raise ValueError("the alert has no listing link")
        set_blocked(path, url, blocked)
    except (OSError, ValueError, TypeError) as error:
        print(f"Could not update blocked listings: {error}", file=sys.stderr, flush=True)
        await interaction.response.send_message("Couldn’t save that. Check the bot log.", ephemeral=True)
        return
    await interaction.response.edit_message(view=fake_view(discord, blocked, url))


def scan_status(report):
    targets = report["targets"]
    limits = []
    if targets.get("gpu_under_eur"):
        limits.append(f"RX 9070 XT under €{targets['gpu_under_eur']}")
    limits.extend(
        f"{gb} GB DDR5 under €{target}"
        for gb, target in sorted(targets["ram_under_eur"].items(), key=lambda entry: int(entry[0]))
        if target
    )
    result = (
        f"Last scan <t:{report['checked_at']}:R>\n"
        f"{report['complete']} complete · {report['partial']} partial · {report['failed']} failed\n"
        f"{report['sent']} new alerts posted"
    )
    if report["notification_failed"]:
        result += " · some posts failed"
    return result, ", ".join(limits) or "None"


def listing_text(deal):
    euros, cents = divmod(deal["cents"], 100)
    estimate = "≈" if deal["estimated"] else ""
    price = f"{estimate}€{euros}.{cents:02d}"
    basis = "delivered" if deal["delivered"] else "check checkout"
    title = " ".join(deal["title"].split())[:110]
    url = deal["url"].replace("<", "%3C").replace(">", "%3E")
    return price, basis, title, url


def scan_reply(path, command):
    try:
        report = read_scan(path)
    except (OSError, ValueError):
        return "The last scan summary couldn’t be read."
    if report is None:
        return "The watcher hasn’t finished a scan yet."

    timestamp = f"<t:{report['checked_at']}:R>"
    if command == "status":
        result, targets = scan_status(report)
        return (result + "\nTargets: " + targets)[:1900]

    deals = report["deals"]
    if not deals:
        return f"No qualifying listings were found in the results from {timestamp}."
    result = f"Best qualifying listing per target from {timestamp}"

    for deal in deals:
        price, basis, title, url = listing_text(deal)
        listing = (
            f"\n**{deal['watch']} · {price} · {deal['retailer']}** "
            f"({basis})\n{title}\n<{url}>"
        )
        if len(result) + len(listing) > 1900:
            return result + "\nMore listings were found."
        result += listing
    return result


def markdown_link(label, url):
    """Link text to a URL, or plain text when the URL is missing or too long for an embed."""
    if not url or len(url) > 300:
        return label
    url = url.replace("(", "%28").replace(")", "%29").replace(" ", "%20")
    return f"[{label}]({url})"


def price_text(deal, target_eur):
    """A compact price with a linked store name, ticked when it beats the target."""
    euros = (deal["cents"] + 50) // 100
    estimate = "≈" if deal["estimated"] else ""
    store = deal["retailer"].removeprefix("Amazon ")
    text = f"**{estimate}€{euros:,}** {markdown_link(store, deal['url'])}"
    if deal.get("cached_at") is not None:
        text += f" (from <t:{deal['cached_at']}:R>)"
    elif target_eur and deal["cents"] < target_eur * 100:
        text += " ✅"
    return text


def store_section(heading, deals, watches, targets):
    by_watch = {deal["watch"]: deal for deal in deals}
    sizes = {}
    for watch in watches:
        size, separator, tier = watch.partition(" DDR5 · ")
        if separator:
            sizes.setdefault(size, []).append((tier, watch))
    lines = [f"### {heading}"]
    for size, tiers in sizes.items():
        target = targets["ram_under_eur"].get(size.removesuffix(" GB"))
        prices = [
            f"{'🟢' if tier == 'Good' else '🟡'} {price_text(by_watch[watch], target)}"
            for tier, watch in tiers
            if watch in by_watch
        ]
        if prices:
            lines.append(f"**RAM {size}**  " + "  ·  ".join(prices))
    if len(lines) == 1:
        lines.append("Nothing in stock found.")
    return "\n".join(lines)


def gpu_section(report):
    """The RX 9070 XT from Amazon and from other stores, side by side."""
    lines = ["### 🎮 GPU · RX 9070 XT"]
    for label, key in (("Amazon", "amazon_best"), ("Other stores", "other_best")):
        deal = next((deal for deal in report[key] if deal["watch"] == "RX 9070 XT"), None)
        if deal:
            lines.append(f"**{label}**  {price_text(deal, report['targets'].get('gpu_under_eur'))}")
    if len(lines) == 1:
        lines.append("Nothing in stock found.")
    return "\n".join(lines)


def dashboard_embed(discord, report):
    embed = discord.Embed(title="Price Dashboard", color=0x16877A)
    if report is None:
        embed.description = "Waiting for the first price scan."
        return embed
    if "other_best" not in report:
        embed.description = "Rebuild and restart the watcher to fill the dashboard."
        return embed

    watches = report["comparison_watches"]
    sections = [
        store_section("📦 Amazon", report["amazon_best"], watches, report["targets"]),
        store_section("🏬 Other stores", report["other_best"], watches, report["targets"]),
        gpu_section(report),
    ]
    notes = [f"Updated <t:{report['checked_at']}:R>"]
    if report["failed"] or report["partial"]:
        embed.color = 0xD78614
        notes[0] += f" · ⚠️ {report['failed']} checks failed, {report['partial']} partial"
    else:
        notes[0] += " · all stores OK"
    if report["amazon_failed"]:
        notes.append("Amazon checks that failed: " + ", ".join(report["amazon_failed"]))
    if report["amazon_uk_rate_missing"]:
        notes.append("Amazon UK is missing because the GBP exchange rate was unavailable.")
    if report["notification_failed"]:
        embed.color = 0xD78614
        notes.append("⚠️ Some alerts couldn’t be posted.")
    embed.description = "\n".join(["\n".join(sections), "", *notes])[:4096]
    embed.set_footer(text="🟢 Good RAM · 🟡 Mid RAM · ✅ under your target · delivery may be extra")
    return embed


def save_json(path, value):
    with NamedTemporaryFile(mode="w", encoding="utf-8", dir=path.parent, delete=False) as temporary:
        pending = Path(temporary.name)
        try:
            json.dump(value, temporary)
            temporary.flush()
            os.fsync(temporary.fileno())
        except BaseException:
            pending.unlink(missing_ok=True)
            raise
    try:
        pending.replace(path)
    finally:
        pending.unlink(missing_ok=True)


async def update_panel(channel, discord, embed, ids, key, path):
    message_id = ids.get(key)
    mentions = discord.AllowedMentions.none()
    if message_id:
        try:
            await channel.get_partial_message(message_id).edit(embed=embed, allowed_mentions=mentions)
            return
        except discord.NotFound:
            pass
    message = await channel.send(embed=embed, allowed_mentions=mentions)
    ids[key] = message.id
    save_json(path, ids)


async def remove_old_panels(channel, discord, ids, path):
    """Delete the two panels that the dashboard replaced."""
    for key in ("current_best", "status"):
        if key in ids:
            with suppress(discord.NotFound):
                await channel.get_partial_message(ids[key]).delete()
            del ids[key]
            save_json(path, ids)


async def watch_panels(client, discord, scan, path):
    await client.wait_until_ready()
    try:
        ids = json.loads(path.read_text(encoding="utf-8"))
        if not isinstance(ids, dict) or any(type(value) is not int or value <= 0 for value in ids.values()):
            raise ValueError("expected Discord message IDs")
    except FileNotFoundError:
        ids = {}
    except (OSError, ValueError) as error:
        print(f"Could not load Discord panel IDs: {error}", file=sys.stderr, flush=True)
        return

    last_report = object()
    while True:
        try:
            report = read_scan(scan)
            if report != last_report:
                await client.wait_until_ready()
                embed = dashboard_embed(discord, report)
                await update_panel(client.alert_channel, discord, embed, ids, "dashboard", path)
                await remove_old_panels(client.alert_channel, discord, ids, path)
                last_report = report
        except (discord.HTTPException, OSError, ValueError) as error:
            print(f"Could not update Discord panels: {error}", file=sys.stderr, flush=True)
            await asyncio.sleep(30)
        else:
            await asyncio.sleep(5)


async def run(token, channel_id, args):
    import aiohttp
    import discord
    from discord import app_commands

    definitions = {
        "status": "Show the last price scan and alert targets",
        "deals": "Show the best qualifying listings from the last scan",
        "current-best": "Show the cheapest in-stock prices at Amazon and at other stores",
    }
    path = scan_path(channel_id)
    panels_path = path.with_name(f"discord-{channel_id}.panels.json")

    class PriceWatchClient(discord.Client):
        async def setup_hook(self):
            channel = await self.fetch_channel(channel_id)
            if not isinstance(channel, (discord.TextChannel, discord.Thread)):
                raise RuntimeError("The Discord alert channel must be a server text channel.")
            self.alert_channel = channel
            guild = discord.Object(id=channel.guild.id)
            tree = app_commands.CommandTree(self)

            async def reply(interaction, command):
                embed = None
                if interaction.channel_id != channel_id:
                    content = f"Use this command in <#{channel_id}>."
                elif command == "current-best":
                    try:
                        embed = dashboard_embed(discord, read_scan(path))
                        content = None
                    except (OSError, ValueError):
                        content = "The last scan summary couldn’t be read."
                else:
                    content = scan_reply(path, command)
                options = {"ephemeral": True, "allowed_mentions": discord.AllowedMentions.none()}
                if embed is None:
                    await interaction.response.send_message(content, suppress_embeds=True, **options)
                else:
                    await interaction.response.send_message(embed=embed, **options)

            @tree.command(name="status", description=definitions["status"], guild=guild)
            async def status(interaction: discord.Interaction):
                await reply(interaction, "status")

            @tree.command(name="deals", description=definitions["deals"], guild=guild)
            async def deals(interaction: discord.Interaction):
                await reply(interaction, "deals")

            @tree.command(name="current-best", description=definitions["current-best"], guild=guild)
            async def current_best(interaction: discord.Interaction):
                await reply(interaction, "current-best")

            # Upsert the watcher commands without overwriting the app's other commands.
            endpoint = (
                f"https://discord.com/api/v10/applications/{self.application_id}"
                f"/guilds/{guild.id}/commands"
            )
            headers = {"Authorization": f"Bot {token}"}
            async with aiohttp.ClientSession(
                headers=headers, timeout=aiohttp.ClientTimeout(total=10)
            ) as session:
                for name, description in definitions.items():
                    async with session.post(
                        endpoint, json={"name": name, "description": description, "type": 1},
                        allow_redirects=False,
                    ) as response:
                        if response.status not in (200, 201):
                            raise RuntimeError(
                                f"Discord refused to register /{name} (HTTP {response.status})."
                            )

        async def on_interaction(self, interaction):
            await handle_button(interaction, discord, channel_id, blocked_path(channel_id))

        async def on_ready(self):
            print("Discord Gateway connected. /status, /deals and /current-best are ready.", flush=True)

    program = Path(__file__).resolve().parent / "target" / "release" / "ram-gpu-watch"
    if not program.is_file():
        raise RuntimeError("Build the Rust watcher first with cargo build --release --locked.")

    client = PriceWatchClient(
        intents=discord.Intents.none(),
        status=discord.Status.online,
        activity=discord.Activity(type=discord.ActivityType.watching, name="RAM & GPU prices"),
    )
    child = await asyncio.create_subprocess_exec(str(program), "--watch-alerts", *args)
    stopping = asyncio.Event()
    asyncio.get_running_loop().add_signal_handler(signal.SIGTERM, stopping.set)
    gateway = asyncio.create_task(client.start(token))
    panels = asyncio.create_task(watch_panels(client, discord, path, panels_path))
    child_done = asyncio.create_task(child.wait())
    shutdown = asyncio.create_task(stopping.wait())
    try:
        done, _ = await asyncio.wait(
            (gateway, child_done, shutdown), return_when=asyncio.FIRST_COMPLETED
        )
        if child_done in done and child_done.result() != 0:
            raise RuntimeError(f"The Rust watcher exited with status {child_done.result()}.")
        if gateway in done:
            await gateway
    finally:
        panels.cancel()
        if child.returncode is None:
            with suppress(ProcessLookupError):
                child.terminate()
            try:
                await asyncio.wait_for(child.wait(), timeout=5)
            except asyncio.TimeoutError:
                with suppress(ProcessLookupError):
                    child.kill()
                await child.wait()
        await client.close()
        gateway.cancel()
        shutdown.cancel()
        await asyncio.gather(gateway, child_done, shutdown, panels, return_exceptions=True)


if __name__ == "__main__":
    try:
        token = os.environ.get("DISCORD_BOT_TOKEN")
        channel_id = os.environ.get("DISCORD_CHANNEL_ID", "")
        if not token or not channel_id.isascii() or not channel_id.isdigit() or int(channel_id) <= 0:
            raise RuntimeError("Set DISCORD_BOT_TOKEN and DISCORD_CHANNEL_ID before starting.")
        channel_id = int(channel_id)
        path = scan_path(channel_id)
        path.parent.mkdir(parents=True, exist_ok=True)
        with path.with_name(f"discord-{channel_id}.panels.lock").open("a") as lock:
            try:
                fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
            except BlockingIOError:
                raise RuntimeError("A Discord Gateway launcher is already running for this channel.") from None
            asyncio.run(run(token, channel_id, sys.argv[1:]))
    except ModuleNotFoundError as error:
        sys.exit(f"Install the Gateway dependencies with pip install -r requirements-gateway.txt ({error.name}).")
    except KeyboardInterrupt:
        pass
    except Exception as error:
        sys.exit(f"Discord watcher stopped: {error}")
