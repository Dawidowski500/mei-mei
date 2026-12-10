"""Stores, product categories and the listings found in them."""

import re
from dataclasses import dataclass
from enum import Enum, IntEnum

RAM_CAPACITIES = (8, 16, 32, 64)
PARADIGIT_DELIVERY = 995


class Retailer(Enum):
    """Values are the names used in saved price files, in the order stores are listed."""

    PARADIGIT = "Paradigit", "Paradigit", "https://www.paradigit.ie"
    MEMORYC = "MemoryC", "MemoryC", "https://www.memoryc.ie"
    CASEKING = "Caseking", "Caseking", "https://www.caseking.de"
    AMAZON_IE = "AmazonIe", "Amazon IE", "https://www.amazon.ie"
    AMAZON_DE = "AmazonDe", "Amazon DE", "https://www.amazon.de"
    AMAZON_UK = "AmazonUk", "Amazon UK", "https://www.amazon.co.uk"
    ELARA = "Elara", "Elara", "https://www.elara.ie"
    OVERCLOCKERS = "Overclockers", "Overclockers", "https://www.overclockers.co.uk"
    SCAN = "Scan", "Scan UK", "https://www.scan.co.uk"
    CEX_IE = "CexIe", "CeX IE (used)", "https://ie.webuy.com"

    def __init__(self, key, label, base):
        self.key = key
        self.label = label
        self.base = base

    @classmethod
    def from_key(cls, key):
        for retailer in cls:
            if retailer.key == key:
                return retailer
        raise ValueError(f"unknown retailer {key!r}")

    @property
    def is_amazon(self):
        return self in (Retailer.AMAZON_IE, Retailer.AMAZON_DE, Retailer.AMAZON_UK)

    @property
    def currency(self):
        pounds = (Retailer.AMAZON_UK, Retailer.OVERCLOCKERS, Retailer.SCAN)
        return "£" if self in pounds else "€"


_DDR5 = re.compile(r"\bddr\s*5\b", re.I)
_GPU = re.compile(r"\b(?:rx[\s-]*)?9070[\s-]*xt\b", re.I)
_DASHES = r"\-֊־᐀᠆‐-―⸗⸚⸺⸻⹀〜〰゠︱︲﹘﹣－"
_LAPTOP = re.compile(
    rf"\b(?:so[\s{_DASHES}]*dimm|laptop|notebook(?:speicher)?|262[\s{_DASHES}]*pins?)\b", re.I
)
_KIT = re.compile(r"\b(\d{1,2})\s*[x×*]\s*(\d{1,4})\s*gb\b", re.I)
_CAPACITY = re.compile(r"\b(\d{1,4})\s*gb\b", re.I)


def is_laptop_ram(text):
    return bool(_LAPTOP.search(text))


class Category(IntEnum):
    """The value is the category's position in the saved price file."""

    RAM = 0
    GPU = 1

    @property
    def label(self):
        return "DDR5 RAM" if self is Category.RAM else "RX 9070 XT"

    def matches(self, title, description=""):
        if self is Category.GPU:
            return bool(_GPU.search(title))
        return bool(_DDR5.search(title) or _DDR5.search(description)) and not (
            is_laptop_ram(title) or is_laptop_ram(description)
        )

    def ram_capacity(self, title, specs=""):
        """Total size of a RAM kit in GB, or None if it's unclear."""
        if self is not Category.RAM:
            return None
        for text in (title, specs):
            kit = _KIT.search(text)
            if kit:
                total = int(kit[1]) * int(kit[2])
                return total if 0 < total <= 65535 else None
        for text in (title, specs):
            sizes = {int(size) for size in _CAPACITY.findall(text) if int(size) > 0}
            if sizes:
                return sizes.pop() if len(sizes) == 1 else None
        return None


_SPEED = re.compile(
    r"\b([4-9]\d{3})\s*(?:mhz|mt/s|mts|cl\s*\d{2})|\bddr5[\s-]+([4-9]\d{3})\b|\bpc5[\s-]*(\d{5})\b",
    re.I,
)
_LATENCY = re.compile(r"\b(?:cas(?:\s*latency)?|cl|c)[\s-]?(\d{2})\b", re.I)


class RamTier(IntEnum):
    """How good a DDR5 kit is for a Ryzen build."""

    GOOD = 0
    MID = 1

    @property
    def label(self):
        return "Good" if self is RamTier.GOOD else "Mid"

    @classmethod
    def from_title(cls, title):
        """Kits slower than mid, or with no speed or CAS latency in the title, have no tier."""
        speed = _SPEED.search(title)
        latency = _LATENCY.search(title)
        if not speed or not latency:
            return None
        # PC5 ratings are in MB/s, eight times the transfer rate.
        mts = int(speed[1] or speed[2]) if speed[1] or speed[2] else int(speed[3]) // 8
        cl = int(latency[1])
        if mts >= 6000 and cl <= 36:
            return cls.GOOD
        if mts >= 5600 and cl <= 40:
            return cls.MID
        return None


class Availability(Enum):
    IN_STOCK = "InStock"
    INCOMING = "Incoming"
    UNAVAILABLE = "Unavailable"
    UNKNOWN = "Unknown"


@dataclass
class Offer:
    """One listing. Prices are in cents, or pence for stores that charge in pounds."""

    id: str
    title: str
    url: str
    price: int | None
    stock: Availability
    retailer: Retailer = Retailer.PARADIGIT
    shipping: int | None = None
    ram_gb: int | None = None

    @property
    def availability(self):
        # A priced Amazon listing counts as in stock unless it says otherwise.
        if (
            self.retailer.is_amazon
            and self.price is not None
            and self.stock is Availability.UNKNOWN
        ):
            return Availability.IN_STOCK
        return self.stock

    @property
    def shipping_cost(self):
        return PARADIGIT_DELIVERY if self.retailer is Retailer.PARADIGIT else self.shipping

    @property
    def delivered(self):
        if self.price is None or self.shipping_cost is None:
            return None
        return self.price + self.shipping_cost

    @property
    def history_key(self):
        if self.retailer is Retailer.PARADIGIT:
            return self.id
        return f"{self.retailer.label}:{self.id}"

    @property
    def tracked_price(self):
        # Paradigit history has always included delivery. Other stores track item prices.
        if self.retailer is Retailer.PARADIGIT and self.delivered is not None:
            return self.delivered
        return self.price

    def to_json(self):
        data = {
            "id": self.id,
            "title": self.title,
            "url": self.url,
            "price": self.price,
            "stock": self.stock.value,
            "retailer": self.retailer.key,
            "shipping": self.shipping,
        }
        if self.ram_gb is not None:
            data["ram_gb"] = self.ram_gb
        return data

    @classmethod
    def from_json(cls, data):
        return cls(
            id=data["id"],
            title=data["title"],
            url=data["url"],
            price=data.get("price"),
            stock=Availability(data["stock"]),
            retailer=Retailer.from_key(data.get("retailer", "Paradigit")),
            shipping=data.get("shipping"),
            ram_gb=data.get("ram_gb"),
        )
