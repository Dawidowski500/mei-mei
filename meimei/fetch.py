"""Downloading each store's catalog."""

import gzip
import time
import urllib.error
import urllib.request
from dataclasses import dataclass
from http.client import HTTPException

from .models import RAM_CAPACITIES, Category, Offer, Retailer
from .stores import amazon, cex, paradigit, retailers

USER_AGENT = "ram-gpu-watch/0.1"
AMAZON_SEARCH_DELAY = 2


@dataclass
class Catalog:
    offers: list[Offer]
    warning: str | None = None


def page_url(retailer: Retailer, category: Category, page):
    ram = category is Category.RAM
    if retailer is Retailer.CEX_IE:
        return cex.SEARCH_URL
    if retailer is Retailer.PARADIGIT:
        path = f"/components/{'ram' if ram else 'graphics-cards'}/page/{page}"
    elif retailer is Retailer.MEMORYC:
        path = (
            "/computer-memory/ddr5/c-251"
            if ram
            else "/computer-components/gpu-graphics-cards/c-158"
        )
        path += ("" if page == 1 else f"/p-{page}") + "?fc=IE"
    elif retailer is Retailer.CASEKING:
        kind = "memory/ddr5" if ram else "graphics-cards/amd/rx-9000/radeon-rx-9070-xt"
        path = f"/en/pc-components/{kind}?page={page}"
    elif retailer is Retailer.ELARA:
        path = (
            "/computer-parts/memory-and-ram/desktop-ram/ddr5"
            if ram
            else "/computer-parts/graphics-and-media-cards/graphics-cards/f/amd-radeon-rx-9070-xt"
        )
        path += "" if page == 1 else f"?page={page}"
    elif retailer is Retailer.OVERCLOCKERS:
        path = (
            "/pc-components/ram-computer-memory/ddr5-ram"
            if ram
            else "/pc-components/graphics-cards/amd-graphics-cards/amd-radeon-rx-9070-xt-graphics-cards"
        )
        path += "" if page == 1 else f"?page={page}"
    elif retailer is Retailer.SCAN:
        path = (
            "/shop/computer-hardware/memory-ram/ddr5-single-dual-channel-ram-memory-kits"
            if ram
            else "/shop/computer-hardware/gpu-amd-gaming/amd-radeon-rx-9070-xt-graphics-cards"
        )
    else:
        # RAM page 1 is the general search, followed by one search per capacity.
        if not ram:
            query = "Radeon+RX+9070+XT"
        elif page == 1:
            query = "DDR5+RAM"
        else:
            query = f"{RAM_CAPACITIES[page - 2]}GB+DDR5+RAM"
        path = f"/s?k={query}&i=computers"
    return retailer.base + path


def download(retailer, category, page):
    headers = {"User-Agent": USER_AGENT, "Accept": "*/*", "Accept-Encoding": "gzip"}
    data = None
    if retailer is Retailer.CEX_IE:
        headers["Content-Type"] = "application/json"
        data = cex.search_body(category, page).encode()
    elif retailer is Retailer.AMAZON_UK:
        # Amazon UK shows euro prices to Irish visitors unless GBP is requested.
        headers["Cookie"] = "i18n-prefs=GBP"
    request = urllib.request.Request(page_url(retailer, category, page), data, headers)
    with urllib.request.urlopen(request, timeout=12) as response:
        body = response.read()
        if response.headers.get("Content-Encoding") == "gzip":
            body = gzip.decompress(body)
    return body.decode("utf-8", errors="replace")


def parse(body, retailer, category, page):
    """Returns the offers on a page and whether there are no more pages to read."""
    if retailer is Retailer.CEX_IE:
        return cex.parse_page(body, category, page)
    if retailer is Retailer.PARADIGIT:
        return paradigit.parse_page(body, category), False
    if retailer.is_amazon:
        return amazon.parse_page(body, retailer, category), False
    offers = retailers.parse_page(body, retailer, category)
    return offers, retailer is Retailer.ELARA and not offers


def page_count(retailer, category, pages):
    if retailer.is_amazon:
        return 1 + len(RAM_CAPACITIES) if category is Category.RAM else 1
    return 1 if retailer is Retailer.SCAN else pages


def fetch(retailer, category, pages):
    """Reads a store's catalog. A failure after page 1 keeps what was already read."""
    offers = {}
    warning = None
    for page in range(1, page_count(retailer, category, pages) + 1):
        if retailer.is_amazon and page > 1:
            time.sleep(AMAZON_SEARCH_DELAY)
        try:
            try:
                body = download(retailer, category, page)
            except urllib.error.HTTPError as error:
                if error.code == 404 and page > 1 and retailer is not Retailer.CEX_IE:
                    break
                raise
            found, last_page = parse(body, retailer, category, page)
        except (OSError, HTTPException, ValueError, EOFError) as error:
            message = f"catalog page {page}: {error}"
            if page == 1:
                raise RuntimeError(message) from error
            warning = f"Partial refresh · {message}"
            break
        for offer in found:
            offers.setdefault(offer.id, offer)
        if last_page:
            break
    return Catalog([offers[key] for key in sorted(offers)], warning)
