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
    if "ps5_pro_under_eur" in targets and targets["ps5_pro_under_eur"]:
        limits.append(f"PS5 Pro under €{targets['ps5_pro_under_eur']}")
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


def comparison_line(label, deal):
    if deal is None:
        return f"**{label}** · No in-stock listing found"
    price, basis, title, url = listing_text(deal)
    retailer = markdown_link(deal["retailer"], url)
    cached = ""
    if deal.get("cached_at") is not None:
        cached = f" · cached <t:{deal['cached_at']}:R>"
    return f"**{label}** · **{price}** · {retailer} · {basis}{cached}\n{title}"


def current_best_embed(discord, report):
    current = discord.Embed(title="Current Best", color=0x16877A)
    if report is None:
        current.description = "Waiting for the first price scan."
        return current

    current.description = f"In-stock listings from the last scan <t:{report['checked_at']}:R>."
    all_stores = {deal["watch"]: deal for deal in report.get("current_best", [])}
    amazon = {deal["watch"]: deal for deal in report.get("amazon_best", [])}
    watches = report.get("comparison_watches", list(all_stores))
    if "amazon_best" not in report:
        current.description += "\nThis scan is from an older watcher build. Rebuild and restart it for Amazon comparisons."
    elif report.get("amazon_failed"):
        current.description += "\nAmazon checks that failed: " + ", ".join(report["amazon_failed"])
    if report.get("amazon_uk_rate_missing"):
        current.description += "\nAmazon UK prices couldn’t be compared because the GBP exchange rate was unavailable."
    for watch in watches:
        rows = [comparison_line("All stores", all_stores.get(watch))]
        if "amazon_best" in report:
            rows.append(comparison_line("Amazon", amazon.get(watch)))
        value = "\n".join(rows)
        if len(current.fields) == 25 or len(current) + len(watch) + len(value) > 5800:
            current.set_footer(text="Additional watch sizes were omitted to fit the embed.")
            break
        current.add_field(name=watch, value=value, inline=False)
    return current


STOCK_LABELS = {
    "InStock": "🟢 In stock",
    "Incoming": "🟡 Pre-order / incoming",
    "Unavailable": "🔴 Out of stock",
}


def console_line(listing):
    stock = STOCK_LABELS.get(listing["stock"], "⚪ Stock unknown")
    price = "price unavailable"
    if listing["cents"] is not None:
        euros, cents = divmod(listing["cents"], 100)
        price = f"€{euros}.{cents:02d}"
    retailer = markdown_link(f"Buy at {listing['retailer']}", listing["url"])
    if retailer == f"Buy at {listing['retailer']}":
        retailer = listing["retailer"]
    line = f"{stock} · **{price}** · {retailer}"
    if listing.get("cached_at") is not None:
        line += f" · cached <t:{listing['cached_at']}:R>"
    elif listing.get("check_failed"):
        line += " · last check failed" if listing["url"] else " · check failed, no saved listing"
    if listing.get("error"):
        line += f"\n⚠️ {listing['error']}"
    return line


def ps5_pro_embed(discord, report):
    embed = discord.Embed(title="PS5 Pro", color=0x2F5BEA)
    if report is None:
        embed.description = "Waiting for the first price scan."
        return embed
    listings = report.get("ps5_pro")
    if listings is None:
        embed.description = "This scan is from an older watcher build. Rebuild and restart it for PS5 Pro prices."
        return embed
    target = report["targets"].get("ps5_pro_under_eur")
    embed.description = f"Irish retailers, last scan <t:{report['checked_at']}:R>."
    embed.description += (
        f"\nAlerts when in stock under €{target}." if target else "\nPrice alerts are off."
    )
    embed.description += "\nPrices are item prices. Check delivery and stock at checkout."
    for listing in listings:
        title = " ".join((listing["title"] or "No listing found").split())[:110]
        value = f"{console_line(listing)}\n{title}"
        embed.add_field(name=listing["retailer"], value=value[:1024], inline=False)
    return embed


def panel_embeds(discord, report):
    current = current_best_embed(discord, report)
    status = discord.Embed(title="Bot Status", color=0x3273D5)
    if report is None:
        status.description = "Watcher started. The first scan is in progress."
        return {"current_best": current, "ps5_pro": ps5_pro_embed(discord, report), "status": status}
    status.description, limits = scan_status(report)
    status.add_field(name="Alert targets", value=limits[:1024], inline=False)
    if report["partial"] or report["failed"] or report["notification_failed"]:
        status.color = 0xD78614
    return {"current_best": current, "ps5_pro": ps5_pro_embed(discord, report), "status": status}


def save_panel_ids(path, ids):
    with NamedTemporaryFile(mode="w", encoding="utf-8", dir=path.parent, delete=False) as temporary:
        pending = Path(temporary.name)
        try:
            json.dump(ids, temporary)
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
    save_panel_ids(path, ids)


async def watch_panels(client, discord, scan, path):
    await client.wait_until_ready()
    try:
        ids = json.loads(path.read_text(encoding="utf-8"))
        if not isinstance(ids, dict) or any(type(value) is not int or value <= 0 for value in ids.values()):
            raise ValueError("expected two Discord message IDs")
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
                for key, embed in panel_embeds(discord, report).items():
                    await update_panel(client.alert_channel, discord, embed, ids, key, path)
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
        "current-best": "Compare the cheapest in-stock prices across all stores and Amazon",
        "ps5-pro": "Show PS5 Pro prices, stock and buy links at Irish retailers",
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
                        embed = current_best_embed(discord, read_scan(path))
                        content = None
                    except (OSError, ValueError):
                        content = "The last scan summary couldn’t be read."
                elif command == "ps5-pro":
                    try:
                        embed = ps5_pro_embed(discord, read_scan(path))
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

            @tree.command(name="ps5-pro", description=definitions["ps5-pro"], guild=guild)
            async def ps5_pro(interaction: discord.Interaction):
                await reply(interaction, "ps5-pro")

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

        async def on_ready(self):
            print("Discord Gateway connected. /status, /deals, /current-best and /ps5-pro are ready.", flush=True)

    program = Path(__file__).resolve().parent / "target" / "release" / "ram-gpu-watch"
    if not program.is_file():
        raise RuntimeError("Build the Rust watcher first with cargo build --release --locked.")

    client = PriceWatchClient(
        intents=discord.Intents.none(),
        status=discord.Status.online,
        activity=discord.Activity(type=discord.ActivityType.watching, name="RAM, GPU & PS5 Pro prices"),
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
