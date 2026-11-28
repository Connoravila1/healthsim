"""Service configuration: defaults from ``config.toml`` (next to this file),
overridden by command-line flags. The same file holds the price table."""

from __future__ import annotations

import tomllib
from dataclasses import dataclass, field
from pathlib import Path

DEFAULT_CONFIG = Path(__file__).with_name("config.toml")


@dataclass(frozen=True)
class Price:
    """US dollars per million tokens, and cache multipliers on the input price."""

    input: float
    output: float
    cache_read_multiplier: float = 0.1
    cache_write_multiplier: float = 1.25


@dataclass
class Config:
    model: str = "claude-sonnet-5-5"
    effort: str = "medium"
    concurrency: int = 8
    max_tokens: int = 16000
    max_cost_usd: float | None = None
    fallback_prefixes: tuple[str, ...] = ("claude-opus-5", "claude-sonnet-5", "claude-fable-5")
    prices: dict[str, Price] = field(default_factory=dict)

    def price_for(self, model: str) -> Price:
        """Price of a model; unknown ids use the ``default`` row (set high, so the guard errs safe)."""
        if model in self.prices:
            return self.prices[model]
        return self.prices.get("default", Price(8.0, 40.0))

    def wants_fallbacks(self, model: str) -> bool:
        """Server-side refusal fallbacks are sent for these models only (Haiku 5.5 rejects them)."""
        return model.startswith(self.fallback_prefixes)


def _prices(data: dict) -> dict[str, Price]:
    return {name: Price(**row) for name, row in data.get("prices", {}).items()}


def load_config(path: Path | str | None = None, pricing: Path | str | None = None) -> Config:
    with open(path or DEFAULT_CONFIG, "rb") as f:
        data = tomllib.load(f)
    svc = data.get("service", {})
    cfg = Config(prices=_prices(data))
    for key in ("model", "effort", "concurrency", "max_tokens"):
        if key in svc:
            setattr(cfg, key, svc[key])
    if svc.get("max_cost_usd"):
        cfg.max_cost_usd = float(svc["max_cost_usd"])
    if "fallback_prefixes" in svc:
        cfg.fallback_prefixes = tuple(svc["fallback_prefixes"])
    if pricing:
        with open(pricing, "rb") as f:
            cfg.prices = _prices(tomllib.load(f))
    return cfg
