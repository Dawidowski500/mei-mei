"""Turning a scan report into the Discord dashboard and command replies."""

import discord

from ..scan.files import read_json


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
        report = read_json(path)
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
            f"\n**{deal['watch']} · {price} · {deal['retailer']}** ({basis})\n{title}\n<{url}>"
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


def dashboard_embed(report):
    embed = discord.Embed(title="Price Dashboard", color=0x16877A)
    if report is None:
        embed.description = "Waiting for the first price scan."
        return embed
    if "other_best" not in report:
        embed.description = "The dashboard will fill in after the next scan."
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
