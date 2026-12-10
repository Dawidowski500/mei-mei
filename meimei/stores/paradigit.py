"""Paradigit category pages."""

import re

from ..models import Category, Offer, Retailer
from .text import plain_text, stock_status

_HEADING = re.compile(r"(?:<a\b[^>]*>\s*)?<h3\b[^>]*>(?P<title>.*?)</h3\s*>", re.I | re.S)
_PRODUCT = re.compile(
    r"""\bhref\s*=\s*["'](?:https://www\.paradigit\.ie)?"""
    r"""(?P<path>/[^/"'?#\s]+/(?P<id>\d+)/product)/?(?:[?#][^"']*)?["']""",
    re.I,
)
# The VAT-inclusive price is the one directly followed by the price excluding VAT.
_PRICE = re.compile(
    r"\b(?P<euros>\d{1,5}(?:,\d{3})*)\s*\.\s*(?P<cents>\d{2}|-)"
    r"\s*(?:incl\.?\s+VAT\s*)?€?\s*\d+(?:,\d{3})*\s*\.\s*\d{2}\s*excl\.?\s*VAT\b",
    re.I,
)


def parse_page(html, category: Category):
    headings = list(_HEADING.finditer(html))
    products = prices = 0
    offers = []
    for index, heading in enumerate(headings):
        link = _PRODUCT.search(heading[0])
        if not link:
            continue
        products += 1
        end = headings[index + 1].start() if index + 1 < len(headings) else len(html)
        description = plain_text(html[heading.end() : end])
        matches = list(_PRICE.finditer(description))
        if not matches:
            continue
        price = matches[-1]
        prices += 1
        euros = int(price["euros"].replace(",", ""))
        cents = 0 if price["cents"] == "-" else int(price["cents"])
        title = plain_text(heading["title"])
        specs = description[: price.start()]
        if category.matches(title, specs):
            offers.append(
                Offer(
                    id=link["id"],
                    title=title,
                    url=f"{Retailer.PARADIGIT.base}{link['path']}",
                    price=euros * 100 + cents,
                    stock=stock_status(specs.lower()),
                    retailer=Retailer.PARADIGIT,
                    ram_gb=category.ram_capacity(title, specs),
                )
            )
    if not products:
        raise ValueError("no product listings found in the store response")
    if not prices:
        raise ValueError("no VAT-inclusive prices found in the store response")
    return offers
