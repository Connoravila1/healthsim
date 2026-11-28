import asyncio
import io
import json
import os
import subprocess
import sys
from pathlib import Path

import pytest

from llm_agent import outputs as o
from llm_agent.backend import CallResult
from llm_agent.config import load_config
from llm_agent.cost import Usage
from llm_agent.service import Service

from conftest import load_requests

REQS = load_requests()
PKG_DIR = Path(__file__).resolve().parent.parent
POINT = {"run_id": 1, "actor": {"kind": "consumer", "id": 5}, "period": 12}
FALLBACK = {"action": {"type": "coverage", "option": 0}, "reason": "native"}


def line(i, name="choose_coverage", fallback=FALLBACK, **extra):
    d = {"id": i, "point": POINT, "request": REQS[name], **extra}
    if fallback is not None:
        d["fallback"] = fallback
    return json.dumps(d)


class Fake:
    """Scripted backend; records calls and the peak number in flight."""

    def __init__(self, handler=None, delay=0.0):
        self.handler = handler or (lambda model, system, user, cls: CallResult(
            o.CoverageOut(option=1, reason="cheap"), Usage(input_tokens=1000, output_tokens=100)))
        self.calls = []
        self.delay = delay
        self.active = 0
        self.peak = 0

    async def decide(self, model, system, user, output):
        self.calls.append((model, system, user, output))
        self.active += 1
        self.peak = max(self.peak, self.active)
        try:
            await asyncio.sleep(self.delay)
            r = self.handler(model, system, user, output)
            if isinstance(r, Exception):
                raise r
            return r
        finally:
            self.active -= 1


async def run(svc, lines):
    async def gen():
        for l in lines:
            yield l + "\n"

    await svc.serve(gen())
    return [json.loads(l) for l in svc.out.getvalue().splitlines()]


def service(backend, **kw):
    cfg = load_config()
    cfg.concurrency = kw.pop("concurrency", 4)
    return Service(cfg, backend, out=io.StringIO(), **kw)


async def test_model_decision_with_usage_and_cost():
    fake = Fake()
    out = await run(service(fake), [line(1)])
    r = out[0]
    assert r["id"] == 1 and r["response"] == {"action": {"type": "coverage", "option": 1}, "reason": "cheap"}
    assert not r["fallback"] and r["error"] is None and not r["refused"]
    assert r["model"] == "claude-sonnet-5-5"
    assert r["usage"]["input_tokens"] == 1000 and r["usage"]["cost_usd"] == pytest.approx(0.002 + 0.001)
    assert r["run_cost_usd"] == pytest.approx(0.003)
    assert fake.calls[0][3] is o.CoverageOut and "choose one coverage option" in fake.calls[0][2]


async def test_model_override_per_request_and_service():
    fake = Fake()
    await run(service(fake, model="claude-opus-5-5"), [line(1), line(2, model="claude-haiku-5-5")])
    assert sorted(c[0] for c in fake.calls) == ["claude-haiku-5-5", "claude-opus-5-5"]


async def test_batch_is_concurrent_but_bounded_and_ids_match():
    fake = Fake(delay=0.02)
    out = await run(service(fake, concurrency=3), [line(i) for i in range(20)])
    assert sorted(r["id"] for r in out) == list(range(20))
    assert 1 < fake.peak <= 3


async def test_refusal_returns_flagged_fallback():
    fake = Fake(lambda *a: CallResult(None, Usage(input_tokens=500), refused=True, stop_reason="refusal"))
    r = (await run(service(fake), [line(1)]))[0]
    assert r["refused"] and r["fallback"] and r["fallback_reason"] == "refused"
    assert r["response"] == FALLBACK
    assert r["usage"]["input_tokens"] == 500  # a refusal still counts against the budget


async def test_budget_exhausted_stops_calls():
    fake = Fake(lambda *a: CallResult(o.CoverageOut(option=1, reason=""), Usage(input_tokens=500_000)))  # $1 per call
    out = await run(service(fake, concurrency=1, max_cost_usd=2.5), [line(i) for i in range(6)])
    done = [r for r in out if not r["fallback"]]
    cut = [r for r in out if r["budget_exhausted"]]
    assert len(done) == 3 and len(cut) == 3  # $1, $2, $3 >= 2.5 then stop
    assert len(fake.calls) == 3
    assert all(r["fallback"] and r["response"] == FALLBACK and r["fallback_reason"] == "budget_exhausted" for r in cut)


async def test_dry_run_never_calls_and_returns_fallback():
    fake = Fake()
    out = await run(service(fake, dry_run=True), [line(1), line(2, "found_enterprise", fallback=None)])
    assert not fake.calls
    assert out[0]["fallback"] and out[0]["fallback_reason"] == "dry_run" and out[0]["response"] == FALLBACK
    by = {r["id"]: r for r in out}
    assert by[2]["response"]["action"] == {"type": "found", "enterprise": None}  # neutral default without a fallback


async def test_api_errors_become_error_responses():
    class BadRequestError(Exception):
        status_code = 400
        message = "invalid"

    fake = Fake(lambda *a: BadRequestError())
    r = (await run(service(fake), [line(1)]))[0]
    assert r["fallback"] and r["fallback_reason"] == "error" and "BadRequestError (400)" in r["error"]
    assert len(fake.calls) == 1  # 400 is not retried


async def test_rate_limit_backs_off_then_succeeds():
    class RateLimitError(Exception):
        class response:
            headers = {"retry-after": "3"}

    n = {"i": 0}

    def handler(*a):
        n["i"] += 1
        if n["i"] < 3:
            return RateLimitError()
        return CallResult(o.CoverageOut(option=1, reason="ok"), Usage(input_tokens=10))

    slept = []

    async def fake_sleep(s):
        slept.append(s)

    r = (await run(service(Fake(handler), sleep=fake_sleep), [line(1)]))[0]
    assert not r["fallback"] and slept == [3.0, 3.0]


async def test_rate_limit_without_retry_after_is_not_retried():
    class RateLimitError(Exception):
        response = None

    fake = Fake(lambda *a: RateLimitError())
    r = (await run(service(fake), [line(1)]))[0]
    assert r["fallback"] and len(fake.calls) == 1


async def test_illegal_answer_falls_back():
    fake = Fake(lambda *a: CallResult(o.CoverageOut(option=42, reason=""), Usage(input_tokens=1)))
    r = (await run(service(fake), [line(1)]))[0]
    assert r["fallback"] and "illegal answer" in r["error"] and r["response"] == FALLBACK


async def test_bad_request_schema_and_garbage_lines():
    bad = json.loads(line(7))
    bad["request"] = {"type": "choose_coverage"}
    out = await run(service(Fake()), [json.dumps(bad), "not json", json.dumps({"id": 9, "oops": 1})])
    by = {r["id"]: r for r in out}
    assert by[7]["fallback"] and "schema" in by[7]["error"]
    assert by[9]["error"] and len(out) == 2  # unreadable line without an id is only logged


async def test_authentication_error_stops_further_calls():
    class AuthenticationError(Exception):
        status_code = 401

    fake = Fake(lambda *a: AuthenticationError())
    out = await run(service(fake, concurrency=1), [line(i) for i in range(4)])
    assert len(fake.calls) == 1 and all(r["fallback"] for r in out)


def test_dry_run_subprocess_end_to_end():
    env = {**os.environ, "PYTHONPATH": str(PKG_DIR)}
    stdin = "\n".join(line(i, name) for i, name in enumerate(["choose_coverage", "seek_care", "custom"])) + "\n"
    p = subprocess.run([sys.executable, "-m", "llm_agent", "--dry-run"], input=stdin, capture_output=True, text=True, env=env, timeout=60)
    assert p.returncode == 0, p.stderr
    out = [json.loads(l) for l in p.stdout.splitlines()]
    assert sorted(r["id"] for r in out) == [0, 1, 2]
    assert all(r["fallback"] and r["fallback_reason"] == "dry_run" for r in out)
