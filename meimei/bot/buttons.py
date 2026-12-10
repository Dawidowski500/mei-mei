"""The Fake button on alert cards."""

import sys

import discord

from ..scan.files import read_json, save_json


def alert_url(content):
    """The listing URL on the last line of an alert message."""
    last = content.rsplit("\n", 1)[-1]
    if last.startswith("<http") and last.endswith(">"):
        return last[1:-1]
    return None


def set_blocked(path, url, blocked):
    urls = set(read_json(path, []))
    if blocked:
        urls.add(url)
    else:
        urls.discard(url)
    save_json(path, sorted(urls))


def fake_view(blocked, url):
    view = discord.ui.View(timeout=None)
    if len(url) <= 512:
        view.add_item(discord.ui.Button(label="Open listing", url=url))
    if blocked:
        button = discord.ui.Button(
            label="Marked fake · Undo", custom_id="unfake", style=discord.ButtonStyle.secondary
        )
    else:
        button = discord.ui.Button(label="Fake", custom_id="fake", style=discord.ButtonStyle.danger)
    view.add_item(button)
    return view


async def handle_button(interaction, channel_id, path):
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
        await interaction.response.send_message(
            "Couldn’t save that. Check the bot log.", ephemeral=True
        )
        return
    await interaction.response.edit_message(view=fake_view(blocked, url))
