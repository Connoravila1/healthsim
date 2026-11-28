"""Token and cost accounting with the spending guard."""

from __future__ import annotations

from dataclasses import asdict, dataclass

from .config import Config


@dataclass
class Usage:
    input_tokens: int = 0
    output_tokens: int = 0
    cache_creation_input_tokens: int = 0
    cache_read_input_tokens: int = 0
    cost_usd: float = 0.0

    def add(self, o: "Usage") -> None:
        self.input_tokens += o.input_tokens
        self.output_tokens += o.output_tokens
        self.cache_creation_input_tokens += o.cache_creation_input_tokens
        self.cache_read_input_tokens += o.cache_read_input_tokens
        self.cost_usd += o.cost_usd

    def to_json(self) -> dict:
        d = asdict(self)
        d["cost_usd"] = round(d["cost_usd"], 8)
        return d


def cost_of(cfg: Config, model: str, u: Usage) -> float:
    """Estimated dollars for one call's tokens under the price table."""
    p = cfg.price_for(model)
    per_tok_in = p.input / 1e6
    return (
        u.input_tokens * per_tok_in
        + u.cache_creation_input_tokens * per_tok_in * p.cache_write_multiplier
        + u.cache_read_input_tokens * per_tok_in * p.cache_read_multiplier
        + u.output_tokens * p.output / 1e6
    )


class CostTracker:
    """Accumulates usage per run and decides whether another call may start.

    The guard is checked before each call: it refuses when the spent amount plus an
    estimate for the calls already in flight (their number times the mean cost of
    finished calls) reaches ``max_cost_usd``. Calls in flight can still overshoot a
    little, because their cost is known only when they finish.
    """

    def __init__(self, cfg: Config, max_cost_usd: float | None):
        self.cfg = cfg
        self.max_cost_usd = max_cost_usd
        self.total = Usage()
        self.calls = 0
        self.in_flight = 0

    def may_start(self) -> bool:
        if self.max_cost_usd is None:
            return True
        mean = self.total.cost_usd / self.calls if self.calls else 0.0
        return self.total.cost_usd + self.in_flight * mean < self.max_cost_usd

    def start(self) -> None:
        self.in_flight += 1

    def finish(self, model: str, u: Usage | None) -> Usage:
        """Close a call; ``u`` may be None if it failed before producing usage."""
        self.in_flight -= 1
        u = u or Usage()
        u.cost_usd = cost_of(self.cfg, model, u)
        self.total.add(u)
        if u.cost_usd > 0 or u.input_tokens or u.output_tokens:
            self.calls += 1
        return u
