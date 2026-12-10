"""MemoryC, Caseking, Elara, Overclockers UK and Scan UK catalog pages."""

import re

from ..models import Availability, Category, Offer, Retailer, is_laptop_ram
from .text import money_parts, plain_text, stock_status

_ANCHOR = re.compile(r"""<a\b[^>]*?\bhref\s*=\s*["']([^"']+)["'][^>]*>(.*?)</a\s*>""", re.I | re.S)
# For each store: how its product paths look (group 1 is the product ID) and how prices look.
_PATTERNS = {
    Retailer.MEMORYC: (
        re.compile(r"^/(\d+)-[^/]+\.html\Z"),
        re.compile(r"€\s*(\d{1,3}(?:,\d{3})+|\d+)(?:\s*\.\s*|\s+)(\d{2})\s*\(?incl\.?\s+vat", re.I),
    ),
    Retailer.CASEKING: (
        re.compile(r"^/en/[^/]+/([A-Z][A-Z0-9]+-[A-Z0-9]+)\.html\Z"),
        re.compile(r"\b(\d{1,3}(?:\.\d{3})+|\d+),\s*(\d{2})\s*€\s*incl\.?\s+vat", re.I),
    ),
    Retailer.ELARA: (
        re.compile(
            r"^/?productdetail\.aspx\?(?:[^#]*&)?(?:productcode|mancode)=([a-z0-9_%+.\-]+)", re.I
        ),
        re.compile(r"€\s*([0-9,]+)\s*\.\s*(\d{2})\b"),
    ),
    Retailer.OVERCLOCKERS: (
        re.compile(r"^/[^/]+/([a-z][a-z0-9]+-[a-z0-9]+-[a-z0-9]+)\.html\Z", re.I),
        re.compile(r"£\s*([0-9,]+)\s*\.\s*(\d{2})\s*incl\.?\s+vat\b", re.I),
    ),
    Retailer.SCAN: (
        re.compile(r"^/products/([a-z0-9._%+-]+)\Z", re.I),
        re.compile(r"£\s*([0-9,]+)\s*\.\s*(\d{2})\b"),
    ),
}
_MEMORYC_POST = re.compile(r"shipping within ireland\s+only\s+€\s*(\d+)\.(\d{2})", re.I)
_NOT_NEW = re.compile(r"\b(?:refurbished|open[ -]box|b[ -]stock|ex[ -]demo|bundle)\b", re.I)
_RAM_FILLER = re.compile(r"\b(?:filler kit|dummy modules?)\b", re.I)
_AVAILABLE_COUNT = re.compile(r"\b([\d,]+)\+?\s+available to ship\b", re.I)
_FINANCE = re.compile(r"\b(?:from\s+£|paypal credit|scan finance)", re.I)
_ELARA_EMPTY = re.compile(r"\b0\s+results\s+found\b", re.I)


def _product_links(html, retailer, category):
    """Links whose text is a product title, as (match, path, id, title)."""
    path_pattern = _PATTERNS[retailer][0]
    seen = set()
    for anchor in _ANCHOR.finditer(html):
        title = plain_text(anchor[2])
        if len(title.encode()) < 12 or not any(char.isalpha() for char in title):
            continue
        path = anchor[1].removeprefix(retailer.base)
        if retailer is Retailer.ELARA:
            path = path.split("#")[0].replace("&amp;", "&")
        else:
            path = re.split(r"[?#]", path)[0]
        match = path_pattern.search(path)
        if not match:
            continue
        if retailer is Retailer.ELARA:
            if not category.matches(title) or match[1] in seen:
                continue
            seen.add(match[1])
        yield anchor, path, match[1], title


def parse_page(html, retailer: Retailer, category: Category):
    price_pattern = _PATTERNS[retailer][1]
    links = list(_product_links(html, retailer, category))
    offers = []
    recognised = 0
    for index, (link, path, product, title) in enumerate(links):
        end = links[index + 1][0].start() if index + 1 < len(links) else len(html)
        text = plain_text(html[link.end() : end])
        price_area = text
        if retailer is Retailer.SCAN and (finance := _FINANCE.search(text)):
            price_area = text[: finance.start()]
        amount = next(
            (
                found
                for found in price_pattern.finditer(price_area)
                if retailer is not Retailer.ELARA
                or not text[: found.start()].rstrip().lower().endswith("rrp")
            ),
            None,
        )
        price = money_parts(amount[1], amount[2]) if amount else None
        if retailer in (Retailer.ELARA, Retailer.SCAN):
            details = text.lower()
        else:
            details = text[amount.end() :].lower() if amount else ""
        stock = stock_status(details)
        if retailer is Retailer.ELARA and (count := _AVAILABLE_COUNT.search(details)):
            has_stock = any(digit in "123456789" for digit in count[1])
            stock = Availability.IN_STOCK if has_stock else Availability.UNAVAILABLE
        elif stock is Availability.UNKNOWN:
            if retailer is Retailer.SCAN and "notify me when available" in details:
                stock = Availability.UNAVAILABLE
            elif retailer is Retailer.MEMORYC and "ready to ship" in details:
                stock = Availability.IN_STOCK
        if price is None and not (retailer is Retailer.SCAN and stock is Availability.UNAVAILABLE):
            continue
        recognised += 1
        specs = text[: amount.start()] if amount else text
        if not category.matches(title):
            continue
        if category is Category.RAM:
            if is_laptop_ram(specs):
                continue
            if retailer is Retailer.OVERCLOCKERS and _RAM_FILLER.search(title):
                continue
        if retailer is Retailer.SCAN and (_NOT_NEW.search(title) or _NOT_NEW.search(path)):
            continue
        shipping = None
        if retailer is Retailer.MEMORYC:
            if "free shipping within ireland" in details:
                shipping = 0
            elif post := _MEMORYC_POST.search(details):
                shipping = money_parts(post[1], post[2])
        elif retailer is Retailer.ELARA and price is not None and price != 25_000:
            shipping = 595 if price < 25_000 else 0
        offers.append(
            Offer(
                id=product,
                title=title,
                url=f"{retailer.base}/{path.lstrip('/')}",
                price=price,
                stock=stock,
                retailer=retailer,
                shipping=shipping,
                ram_gb=category.ram_capacity(title, specs),
            )
        )
    if not recognised:
        if retailer is Retailer.ELARA and _ELARA_EMPTY.search(plain_text(html)):
            return offers
        raise ValueError("no product listings found in the store response")
    return offers
