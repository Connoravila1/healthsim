"""The shape of the API request, against a recording stand-in for the SDK client (no network)."""

from types import SimpleNamespace

from llm_agent import outputs as o
from llm_agent.backend import FALLBACK_BETA, AnthropicBackend
from llm_agent.config import load_config


class Recorder:
    def __init__(self, stop_reason="end_turn"):
        self.calls = []
        self.stop_reason = stop_reason
        parse = self._parse
        self.messages = SimpleNamespace(parse=parse)
        self.beta = SimpleNamespace(messages=SimpleNamespace(parse=self._beta_parse))

    async def _parse(self, **kw):
        self.calls.append(("plain", kw))
        return self._resp()

    async def _beta_parse(self, **kw):
        self.calls.append(("beta", kw))
        return self._resp()

    def _resp(self):
        usage = SimpleNamespace(input_tokens=10, output_tokens=5, cache_creation_input_tokens=None, cache_read_input_tokens=7)
        return SimpleNamespace(stop_reason=self.stop_reason, parsed_output=o.JobOut(accept=True, reason="x"), usage=usage, model="m")


async def call(model, stop="end_turn", effort=None):
    rec = Recorder(stop)
    b = AnthropicBackend(load_config(), effort=effort, client=rec)
    res = await b.decide(model, "SYSTEM", "USER", o.JobOut)
    return rec, res


async def test_sonnet_request_shape():
    rec, res = await call("claude-sonnet-5-5")
    kind, kw = rec.calls[0]
    assert kind == "beta" and kw["betas"] == [FALLBACK_BETA] and kw["fallbacks"] == "default"
    assert kw["model"] == "claude-sonnet-5-5"
    assert kw["output_format"] is o.JobOut and kw["output_config"] == {"effort": "medium"}
    assert kw["system"] == [{"type": "text", "text": "SYSTEM", "cache_control": {"type": "ephemeral"}}]
    for forbidden in ("thinking", "temperature", "top_p", "top_k", "tool_choice", "budget_tokens"):
        assert forbidden not in kw
    assert res.parsed.accept and res.usage.cache_read_input_tokens == 7 and res.usage.cache_creation_input_tokens == 0


async def test_opus_and_fable_use_fallbacks_haiku_does_not():
    for model in ("claude-opus-5-5", "claude-fable-5-2"):
        rec, _ = await call(model)
        assert rec.calls[0][0] == "beta"
    rec, _ = await call("claude-haiku-5-5", effort="low")
    kind, kw = rec.calls[0]
    assert kind == "plain" and "fallbacks" not in kw and "betas" not in kw and kw["output_config"] == {"effort": "low"}


async def test_refusal_is_detected_before_output_is_read():
    _, res = await call("claude-sonnet-5-5", stop="refusal")
    assert res.refused and res.parsed is None
