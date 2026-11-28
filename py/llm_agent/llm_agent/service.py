"""The service loop: newline-delimited JSON on stdin and stdout.

Input line:  ``{"id", "point", "request", "fallback"?, "model"?}``
Output line: ``{"id", "response", "model", "usage", "run_cost_usd", "refused",
"budget_exhausted", "fallback", "fallback_reason", "error"}``

Lines may arrive in bulk; each is processed as its own task with at most
``concurrency`` model calls in flight. Responses are written as they finish, in
any order. End of input drains what is in flight and exits. Logs go to stderr;
stdout carries only protocol lines.
"""

from __future__ import annotations

import argparse
import asyncio
import json
import sys
from typing import Any, TextIO

import pydantic

from . import models as m
from . import outputs, prompts
from .backend import AnthropicBackend, Backend
from .config import Config, load_config
from .cost import CostTracker, Usage


class Service:
    def __init__(
        self,
        cfg: Config,
        backend: Backend | None,
        *,
        model: str | None = None,
        dry_run: bool = False,
        max_cost_usd: float | None = None,
        out: TextIO | None = None,
        sleep=asyncio.sleep,
    ):
        self.cfg = cfg
        self.backend = backend
        self.model = model or cfg.model
        self.dry_run = dry_run
        self.tracker = CostTracker(cfg, max_cost_usd if max_cost_usd is not None else cfg.max_cost_usd)
        self.out = out or sys.stdout
        self._sleep = sleep
        self._sem: asyncio.Semaphore | None = None
        self._write_lock: asyncio.Lock | None = None
        self.fatal: str | None = None  # set by an authentication failure: later calls are not attempted
        self.counts = {"model": 0, "fallback": 0}

    # -- output ---------------------------------------------------------------

    async def _write(self, obj: dict[str, Any]) -> None:
        assert self._write_lock is not None
        line = json.dumps(obj, separators=(",", ":"), ensure_ascii=False)
        async with self._write_lock:
            self.out.write(line + "\n")
            self.out.flush()

    def _reply(self, id_: int, model: str, *, response: dict | None = None, usage: Usage | None = None, refused=False,
               budget_exhausted=False, fallback=False, fallback_reason: str | None = None, error: str | None = None) -> dict:
        return {
            "id": id_, "response": response, "model": model, "usage": (usage or Usage()).to_json(),
            "run_cost_usd": round(self.tracker.total.cost_usd, 8), "refused": refused,
            "budget_exhausted": budget_exhausted, "fallback": fallback, "fallback_reason": fallback_reason, "error": error,
        }

    # -- one request -----------------------------------------------------------

    async def handle_line(self, line: str) -> None:
        raw: Any = None
        try:
            raw = json.loads(line)
            wr = m.WireRequest.model_validate(raw)
        except (json.JSONDecodeError, pydantic.ValidationError) as e:
            id_ = raw.get("id") if isinstance(raw, dict) else None
            if isinstance(id_, int):
                await self._write(self._reply(id_, self.model, error=f"bad request line: {e}"))
            else:
                print(f"llm_agent: ignoring unreadable line: {e}", file=sys.stderr)
            return
        await self._write(await self.decide(wr))

    async def decide(self, wr: m.WireRequest) -> dict[str, Any]:
        model = wr.model or self.model
        try:
            req = m.REQUEST_ADAPTER.validate_python(wr.request)
        except pydantic.ValidationError as e:
            return self._fallback_reply(wr, None, model, "error", error=f"request does not match the schema: {e.errors()[:3]}")

        if self.dry_run:
            return self._fallback_reply(wr, req, model, "dry_run")
        if self.fatal:
            return self._fallback_reply(wr, req, model, "error", error=self.fatal)

        assert self._sem is not None
        async with self._sem:
            if self.fatal:
                return self._fallback_reply(wr, req, model, "error", error=self.fatal)
            if not self.tracker.may_start():
                return self._fallback_reply(wr, req, model, "budget_exhausted", budget_exhausted=True)
            return await self._call(wr, req, model)

    def _fallback_reply(self, wr: m.WireRequest, req: Any, model: str, why: str, *, usage: Usage | None = None,
                        error: str | None = None, budget_exhausted=False, refused=False) -> dict[str, Any]:
        if wr.fallback is not None:
            resp: dict | None = wr.fallback.model_dump(exclude_none=True)
        elif req is not None:
            resp = {"action": outputs.default_action(req), "reason": "neutral default"}
        else:
            resp = None
        self.counts["fallback"] += 1
        return self._reply(wr.id, model, response=resp, usage=usage, refused=refused, budget_exhausted=budget_exhausted,
                           fallback=resp is not None, fallback_reason=why, error=error)

    async def _call(self, wr: m.WireRequest, req: Any, model: str) -> dict[str, Any]:
        assert self.backend is not None
        out_cls = outputs.OUTPUT_FOR[req.type]
        system = prompts.system_prompt(req.type)
        user = prompts.user_message(req.type, req.model_dump(mode="json"))
        self.tracker.start()
        usage: Usage | None = None
        finished = False

        def finish(u: Usage | None) -> Usage:
            nonlocal finished
            finished = True
            return self.tracker.finish(model, u)

        try:
            result = None
            for attempt in range(4):
                try:
                    result = await self.backend.decide(model, system, user, out_cls)
                    break
                except Exception as e:  # typed SDK errors are handled by name so the SDK stays optional
                    delay = self._retry_delay(e, attempt)
                    if delay is None:
                        raise
                    await self._sleep(delay)
            if result is None:
                raise RuntimeError("rate limited: retries exhausted")
            usage = result.usage
            if result.refused:
                usage = finish(usage)
                return self._fallback_reply(wr, req, model, "refused", usage=usage, refused=True)
            if result.parsed is None:
                usage = finish(usage)
                return self._fallback_reply(wr, req, model, "error", usage=usage,
                                            error=f"no structured output (stop_reason={result.stop_reason})")
            try:
                response = outputs.to_response(req, result.parsed)
            except outputs.ActionError as e:
                usage = finish(usage)
                return self._fallback_reply(wr, req, model, "error", usage=usage, error=f"illegal answer: {e}")
            usage = finish(usage)
            self.counts["model"] += 1
            return self._reply(wr.id, result.served_by or model, response=response, usage=usage)
        except Exception as e:
            if not finished:
                finish(None)
            return self._fallback_reply(wr, req, model, "error", error=self._describe(e))

    # -- errors ------------------------------------------------------------------

    def _retry_delay(self, e: Exception, attempt: int) -> float | None:
        """Seconds to wait before retrying a rate-limited call, or None if the error is not retryable here.

        The SDK already retried 408/409/429/5xx a couple of times with backoff. A 429 that still
        reaches us is retried a few more times, honouring ``retry-after``; a 429 without it (the
        monthly spend cap) is not retried. Everything else becomes an error response.
        """
        name = type(e).__name__
        if name == "RateLimitError" and attempt < 3:
            headers = getattr(getattr(e, "response", None), "headers", None) or {}
            ra = headers.get("retry-after")
            if ra is None:
                return None
            try:
                return min(float(ra), 60.0)
            except ValueError:
                return min(2.0 ** (attempt + 1), 60.0)
        return None

    def _describe(self, e: Exception) -> str:
        name = type(e).__name__
        if name == "AuthenticationError":
            self.fatal = "authentication failed: check ANTHROPIC_API_KEY or run `ant auth login`"
            return self.fatal
        if isinstance(e, pydantic.ValidationError):
            return f"model output did not match the schema: {e.errors()[:2]}"
        status = getattr(e, "status_code", None)
        msg = getattr(e, "message", None) or str(e)
        return f"{name}{f' ({status})' if status else ''}: {msg}"[:500]

    # -- loop ----------------------------------------------------------------------

    async def serve(self, lines) -> None:
        """Process lines from an async iterator until it ends, then drain."""
        self._sem = asyncio.Semaphore(max(1, self.cfg.concurrency))
        self._write_lock = asyncio.Lock()
        tasks: set[asyncio.Task] = set()
        async for line in lines:
            if not line.strip():
                continue
            t = asyncio.create_task(self.handle_line(line))
            tasks.add(t)
            t.add_done_callback(tasks.discard)
        if tasks:
            await asyncio.gather(*tasks)
        t = self.tracker.total
        print(f"llm_agent: done. model decisions {self.counts['model']}, fallbacks {self.counts['fallback']}, "
              f"tokens in/out {t.input_tokens}/{t.output_tokens} (cache read {t.cache_read_input_tokens}), "
              f"estimated cost ${t.cost_usd:.4f}", file=sys.stderr)


async def stdin_lines():
    loop = asyncio.get_running_loop()
    while True:
        line = await loop.run_in_executor(None, sys.stdin.readline)
        if not line:
            return
        yield line


def build_parser() -> argparse.ArgumentParser:
    p = argparse.ArgumentParser(prog="python -m llm_agent", description="LLM decision service for healthsim")
    p.add_argument("--model", help="model id (default: config.toml)")
    p.add_argument("--effort", help="low | medium | high | xhigh | max (default: config.toml)")
    p.add_argument("--max-cost-usd", type=float, help="stop calling the model once the estimated cost reaches this")
    p.add_argument("--concurrency", type=int, help="maximum calls in flight")
    p.add_argument("--max-tokens", type=int, help="output budget per call")
    p.add_argument("--config", help="config file replacing the packaged config.toml")
    p.add_argument("--pricing", help="TOML file with a [prices] table replacing the configured one")
    p.add_argument("--dry-run", action="store_true", help="never call the API; return each request's fallback")
    return p


def main(argv: list[str] | None = None) -> int:
    args = build_parser().parse_args(argv)
    cfg = load_config(args.config, args.pricing)
    if args.concurrency:
        cfg.concurrency = args.concurrency
    if args.max_tokens:
        cfg.max_tokens = args.max_tokens
    if args.effort:
        cfg.effort = args.effort
    backend = None if args.dry_run else AnthropicBackend(cfg)
    svc = Service(cfg, backend, model=args.model, dry_run=args.dry_run, max_cost_usd=args.max_cost_usd or None)
    asyncio.run(svc.serve(stdin_lines()))
    return 0
