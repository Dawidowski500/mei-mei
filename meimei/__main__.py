"""Command line entry point."""

import argparse
import os
import re
import sys

from .bot import client
from .bot.cards import Poster
from .scan import scanner


def _in_range(low, high):
    def parse(text):
        value = int(text)
        if not low <= value <= high:
            raise argparse.ArgumentTypeError(f"must be between {low} and {high}")
        return value

    return parse


def credentials():
    token = os.environ.get("DISCORD_BOT_TOKEN", "")
    if not re.fullmatch(r"[A-Za-z0-9._-]+", token):
        raise RuntimeError("Set DISCORD_BOT_TOKEN to your Discord application's bot token.")
    channel = os.environ.get("DISCORD_CHANNEL_ID", "")
    if not re.fullmatch(r"[0-9]+", channel) or int(channel) == 0:
        raise RuntimeError("Set DISCORD_CHANNEL_ID to the alert channel's numeric ID.")
    return token, int(channel)


def main(argv=None):
    parser = argparse.ArgumentParser(
        prog="meimei", description="Post Irish DDR5 and RX 9070 XT price alerts to Discord"
    )
    parser.add_argument(
        "--interval",
        type=_in_range(1, 1440),
        default=15,
        help="minutes between scans (default 15)",
    )
    parser.add_argument(
        "--pages",
        type=_in_range(1, 12),
        default=3,
        help="most catalog pages per category per store (default 3)",
    )
    parser.add_argument("--check", action="store_true", help="scan once, post alerts and exit")
    args = parser.parse_args(argv)
    try:
        token, channel_id = credentials()
        poster = Poster(token, channel_id)
        if args.check:
            scanner.check(args.pages, poster)
        else:
            client.run(token, poster, args.pages, args.interval * 60)
    except KeyboardInterrupt:
        pass
    except Exception as error:
        sys.exit(f"Mei Mei stopped: {error}")


if __name__ == "__main__":
    main()
