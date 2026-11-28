"""The call to the Anthropic API (official SDK, async client).

* Credentials are resolved by the SDK (``ANTHROPIC_API_KEY``, or an ``ant auth login`` profile); nothing is read or stored here.
* Structured output through ``messages.parse(..., output_format=PydanticModel)``; the answer is ``parsed_output``.
* No ``thinking`` parameter is sent (the 5.x models think adaptively and reject ``disabled``/budgets), no ``temperature``, no forced ``tool_choice``. Depth is ``output_config={"effort": ...}``.
* Server-side refusal fallbacks (beta ``server-side-fallback-2026-07-01``, ``fallbacks="default"``) for the models that support them; ``stop_reason == "refusal"`` is checked before the output is read.
* The stable system prompt goes first with ``cache_control`` so repeated calls read it from the prompt cache.
"""

from __future__ import annotations

from dataclasses import dataclass
from typing import Any, Protocol

from pydantic import BaseModel

from .config import Config
from .cost import Usage

FALLBACK_BETA = "server-side-fallback-2026-07-01"


@dataclass
class CallResult:
    """Outcome of one model call."""

    parsed: BaseModel | None
    usage: Usage
    refused: bool = False
    stop_reason: str | None = None
    served_by: str | None = None


class Backend(Protocol):
    async def decide(self, model: str, system: str, user: str, output: type[BaseModel]) -> CallResult: ...


def _usage(u: Any) -> Usage:
    return Usage(
        input_tokens=getattr(u, "input_tokens", 0) or 0,
        output_tokens=getattr(u, "output_tokens", 0) or 0,
        cache_creation_input_tokens=getattr(u, "cache_creation_input_tokens", 0) or 0,
        cache_read_input_tokens=getattr(u, "cache_read_input_tokens", 0) or 0,
    )


class AnthropicBackend:
    def __init__(self, cfg: Config, effort: str | None = None, client: Any = None):
        self.cfg = cfg
        self.effort = effort or cfg.effort
        self._client = client

    @property
    def client(self) -> Any:
        if self._client is None:
            import anthropic  # imported lazily so dry runs and tests need no SDK

            self._client = anthropic.AsyncAnthropic()  # SDK default retries (2) with backoff on 408/409/429/5xx
        return self._client

    def request_kwargs(self, model: str, system: str, user: str, output: type[BaseModel]) -> dict[str, Any]:
        return dict(
            model=model,
            max_tokens=self.cfg.max_tokens,
            system=[{"type": "text", "text": system, "cache_control": {"type": "ephemeral"}}],
            messages=[{"role": "user", "content": user}],
            output_format=output,
            output_config={"effort": self.effort},
        )

    async def decide(self, model: str, system: str, user: str, output: type[BaseModel]) -> CallResult:
        kwargs = self.request_kwargs(model, system, user, output)
        if self.cfg.wants_fallbacks(model):
            resp = await self.client.beta.messages.parse(betas=[FALLBACK_BETA], fallbacks="default", **kwargs)
        else:
            resp = await self.client.messages.parse(**kwargs)
        usage = _usage(resp.usage)
        served = getattr(resp, "model", None)
        # Refusal first: a refusal has no (or a partial) answer and must never be read as a decision.
        if resp.stop_reason == "refusal":
            return CallResult(None, usage, refused=True, stop_reason=resp.stop_reason, served_by=served)
        return CallResult(resp.parsed_output, usage, stop_reason=resp.stop_reason, served_by=served)
