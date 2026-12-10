"""The Discord bot: slash commands, the dashboard message and the background scanner."""

import asyncio
import signal
import sys
import threading
from contextlib import suppress

import aiohttp
import discord
from discord import app_commands

from ..scan import scanner
from ..scan.files import locked, read_json, save_json, state_dir
from ..scan.targets import Thresholds
from .buttons import handle_button
from .dashboard import dashboard_embed, scan_reply

COMMANDS = {
    "status": "Show the last price scan and alert targets",
    "deals": "Show the best qualifying listings from the last scan",
    "current-best": "Show the cheapest in-stock prices at Amazon and at other stores",
}


async def update_panel(channel, embed, ids, key, path):
    message_id = ids.get(key)
    mentions = discord.AllowedMentions.none()
    if message_id:
        try:
            await channel.get_partial_message(message_id).edit(
                embed=embed, allowed_mentions=mentions
            )
            return
        except discord.NotFound:
            pass
    message = await channel.send(embed=embed, allowed_mentions=mentions)
    ids[key] = message.id
    save_json(path, ids)


async def remove_old_panels(channel, ids, path):
    """Delete the two panels that the dashboard replaced."""
    for key in ("current_best", "status"):
        if key in ids:
            with suppress(discord.NotFound):
                await channel.get_partial_message(ids[key]).delete()
            del ids[key]
            save_json(path, ids)


async def watch_panels(client, scan, path):
    await client.wait_until_ready()
    try:
        ids = read_json(path, {})
        if not isinstance(ids, dict) or any(
            type(value) is not int or value <= 0 for value in ids.values()
        ):
            raise ValueError("expected Discord message IDs")
    except (OSError, ValueError) as error:
        print(f"Could not load Discord panel IDs: {error}", file=sys.stderr, flush=True)
        return

    last_report = object()
    while True:
        try:
            report = read_json(scan)
            if report != last_report:
                await client.wait_until_ready()
                embed = dashboard_embed(report)
                await update_panel(client.alert_channel, embed, ids, "dashboard", path)
                await remove_old_panels(client.alert_channel, ids, path)
                last_report = report
        except (discord.HTTPException, OSError, ValueError) as error:
            print(f"Could not update Discord panels: {error}", file=sys.stderr, flush=True)
            await asyncio.sleep(30)
        else:
            await asyncio.sleep(5)


def create_client(token, channel_id):
    path = state_dir() / f"discord-{channel_id}.scan.json"
    blocked_path = state_dir() / f"discord-{channel_id}.blocked.json"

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
                        embed = dashboard_embed(read_json(path))
                        content = None
                    except (OSError, ValueError):
                        content = "The last scan summary couldn’t be read."
                else:
                    content = scan_reply(path, command)
                options = {"ephemeral": True, "allowed_mentions": discord.AllowedMentions.none()}
                if embed is None:
                    await interaction.response.send_message(
                        content, suppress_embeds=True, **options
                    )
                else:
                    await interaction.response.send_message(embed=embed, **options)

            @tree.command(name="status", description=COMMANDS["status"], guild=guild)
            async def status(interaction: discord.Interaction):
                await reply(interaction, "status")

            @tree.command(name="deals", description=COMMANDS["deals"], guild=guild)
            async def deals(interaction: discord.Interaction):
                await reply(interaction, "deals")

            @tree.command(name="current-best", description=COMMANDS["current-best"], guild=guild)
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
                for name, description in COMMANDS.items():
                    async with session.post(
                        endpoint,
                        json={"name": name, "description": description, "type": 1},
                        allow_redirects=False,
                    ) as response:
                        if response.status not in (200, 201):
                            raise RuntimeError(
                                f"Discord refused to register /{name} (HTTP {response.status})."
                            )

        async def on_interaction(self, interaction):
            await handle_button(interaction, channel_id, blocked_path)

        async def on_ready(self):
            print(
                "Discord Gateway connected. /status, /deals and /current-best are ready.",
                flush=True,
            )

    return PriceWatchClient(
        intents=discord.Intents.none(),
        status=discord.Status.online,
        activity=discord.Activity(type=discord.ActivityType.watching, name="RAM & GPU prices"),
    )


async def _serve(token, poster, pages, interval_seconds):
    channel_id = poster.channel_id
    client = create_client(token, channel_id)
    scan = state_dir() / f"discord-{channel_id}.scan.json"
    panels_path = state_dir() / f"discord-{channel_id}.panels.json"
    stopping = asyncio.Event()
    asyncio.get_running_loop().add_signal_handler(signal.SIGTERM, stopping.set)
    # A daemon thread, so that stopping the bot doesn't wait for a scan to finish.
    scanning = threading.Thread(
        target=scanner.watch, args=(pages, interval_seconds, poster), daemon=True
    )
    scanning.start()
    print(f"Watching for deals every {interval_seconds // 60} minutes.", flush=True)
    gateway = asyncio.create_task(client.start(token))
    panels = asyncio.create_task(watch_panels(client, scan, panels_path))
    shutdown = asyncio.create_task(stopping.wait())
    try:
        done, _ = await asyncio.wait((gateway, shutdown), return_when=asyncio.FIRST_COMPLETED)
        if gateway in done:
            await gateway
    finally:
        panels.cancel()
        await client.close()
        gateway.cancel()
        shutdown.cancel()
        await asyncio.gather(gateway, shutdown, panels, return_exceptions=True)


def run(token, poster, pages, interval_seconds):
    channel_id = poster.channel_id
    # Refuses to start twice, which would post every alert twice.
    busy = "Mei Mei is already running for this channel."
    with (
        locked(state_dir() / f"discord-{channel_id}.panels.lock", busy),
        locked(state_dir() / f"discord-{channel_id}.watcher.lock", busy),
    ):
        # Fails now, not in the background, if alerts.json is wrong.
        Thresholds.load()
        asyncio.run(_serve(token, poster, pages, interval_seconds))
