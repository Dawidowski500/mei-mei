"""The price targets from alerts.json."""

from dataclasses import dataclass

from ..models import Category
from .files import config_dir, read_json


@dataclass
class Thresholds:
    """Alert targets in whole euros."""

    gpu_under_eur: int | None
    ram_under_eur: dict[int, int]

    @classmethod
    def default(cls):
        return cls(850, {16: 150, 32: 300, 64: 600})

    @classmethod
    def from_json(cls, data):
        def euros(value):
            if type(value) is not int or value < 0:
                raise ValueError(f"alert targets must be whole euro amounts, not {value!r}")
            return value

        # ps5_pro_under_eur is accepted and ignored so that old config files still load.
        known = {"gpu_under_eur", "ram_under_eur", "ps5_pro_under_eur"}
        if not isinstance(data, dict) or set(data) - known:
            raise ValueError(f"alerts.json may only contain {', '.join(sorted(known))}")
        default = cls.default()
        gpu = data.get("gpu_under_eur", default.gpu_under_eur)
        ram = data.get("ram_under_eur", default.ram_under_eur)
        if not isinstance(ram, dict):
            raise ValueError("ram_under_eur must map kit sizes to euro amounts")
        return cls(
            None if gpu is None else euros(gpu),
            {int(size): euros(value) for size, value in ram.items()},
        )

    @classmethod
    def load(cls):
        data = read_json(config_dir() / "alerts.json")
        return cls.default() if data is None else cls.from_json(data)

    def to_json(self):
        return {
            "gpu_under_eur": self.gpu_under_eur,
            "ram_under_eur": {
                str(size): self.ram_under_eur[size] for size in sorted(self.ram_under_eur)
            },
        }

    def target(self, category, offer):
        """The target for a listing in cents, if it has one."""
        if category is Category.GPU:
            euros = self.gpu_under_eur
        else:
            euros = self.ram_under_eur.get(offer.ram_gb)
        return euros * 100 if euros else None
