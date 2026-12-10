"""Posting alert cards to Discord."""

import json
import time
import urllib.error
import urllib.request

from ..models import RamTier

_USER_AGENT = "DiscordBot (https://github.com/discord/discord-api-docs, ram-gpu-watch/0.1)"
_RATE_LIMITED = "Discord rate limit reached. Remaining alerts will retry on the next check"
_ERRORS = {
    401: "Discord rejected the bot token (HTTP 401)",
    403: "Discord bot needs View Channel, Send Messages and Embed Links permissions (HTTP 403)",
    404: "Discord alert channel was not found or the bot cannot view it (HTTP 404)",
    429: _RATE_LIMITED,
}


class _NoRedirects(urllib.request.HTTPRedirectHandler):
    # Following a redirect would send the bot token somewhere else.
    def redirect_request(self, *args, **kwargs):
        return None


def money(cents):
    return f"€{cents // 100}.{cents % 100:02d}"


def payload(offer, cents, delivered, target):
    price = ("≈" if offer.retailer.currency == "£" else "") + money(cents)
    basis = "delivered" if delivered else "check delivery at checkout"
    tier = RamTier.from_title(offer.title) if offer.ram_gb is not None else None
    if tier is RamTier.GOOD:
        name, color = f"🟢 {offer.ram_gb} GB Good RAM", 0x2ECC71
    elif tier is RamTier.MID:
        name, color = f"🟡 {offer.ram_gb} GB Mid RAM", 0xF1C40F
    else:
        name, color = "🎮 RX 9070 XT", 0x3273D5
    title = " ".join(offer.title.split())[:120]
    description = f"{title}\n**{offer.retailer.label}** · {basis}"
    if target is not None and target > cents:
        description += f"\n{money(target - cents)} under your {money(target)} target"
    buttons = []
    # Discord rejects link buttons with longer URLs. The card title still links.
    if len(offer.url) <= 512:
        buttons.append({"type": 2, "style": 5, "label": "Open listing", "url": offer.url})
    buttons.append({"type": 2, "style": 4, "label": "Fake", "custom_id": "fake"})
    return {
        "embeds": [
            {
                "title": f"{name} · {price}",
                "url": offer.url,
                "description": description,
                "color": color,
            }
        ],
        "components": [{"type": 1, "components": buttons}],
        "allowed_mentions": {"parse": []},
    }


def retry_delay(body):
    """Seconds to wait after a rate limit, if it's short enough to be worth it."""
    try:
        seconds = float(json.loads(body)["retry_after"])
    except (ValueError, KeyError, TypeError):
        return None
    return seconds if 0 <= seconds <= 15 else None


class Poster:
    def __init__(self, token, channel_id):
        self.channel_id = channel_id
        self._token = token
        self._opener = urllib.request.build_opener(_NoRedirects)

    def _post(self, body):
        request = urllib.request.Request(
            f"https://discord.com/api/v10/channels/{self.channel_id}/messages",
            body,
            {
                "Authorization": f"Bot {self._token}",
                "Content-Type": "application/json",
                "User-Agent": _USER_AGENT,
            },
        )
        try:
            with self._opener.open(request, timeout=10) as response:
                return response.status, b""
        except urllib.error.HTTPError as error:
            return error.code, error.read()
        except OSError:
            raise RuntimeError("could not reach the Discord API") from None

    def notify(self, offer, cents, delivered, target):
        body = json.dumps(payload(offer, cents, delivered, target)).encode()
        status, reply = self._post(body)
        if status == 429:
            wait = retry_delay(reply)
            if wait is None:
                raise RuntimeError(_RATE_LIMITED)
            time.sleep(wait)
            status, reply = self._post(body)
        if not 200 <= status < 300:
            raise RuntimeError(
                _ERRORS.get(status, f"Discord create-message request failed (HTTP {status})")
            )

    def delete_message(self, message_id):
        request = urllib.request.Request(
            f"https://discord.com/api/v10/channels/{self.channel_id}/messages/{message_id}",
            headers={
                "Authorization": f"Bot {self._token}",
                "User-Agent": _USER_AGENT,
            },
            method="DELETE",
        )
        try:
            with self._opener.open(request, timeout=10) as response:
                status, reply = response.status, b""
        except urllib.error.HTTPError as error:
            status, reply = error.code, error.read()
        except OSError:
            raise RuntimeError("could not reach the Discord API") from None
        if status == 404:
            return  # The message is already gone.
        if status == 429:
            wait = retry_delay(reply)
            if wait is None:
                raise RuntimeError(_RATE_LIMITED)
            time.sleep(wait)
            try:
                with self._opener.open(request, timeout=10) as response:
                    status = response.status
            except urllib.error.HTTPError as error:
                status = error.code
            except OSError:
                raise RuntimeError("could not reach the Discord API") from None
            if status == 404:
                return
        if not 200 <= status < 300:
            raise RuntimeError(f"Discord delete-message request failed (HTTP {status})")
