from llm_agent.config import load_config
from llm_agent.cost import CostTracker, Usage, cost_of


def test_default_model_is_sonnet_with_medium_effort():
    cfg = load_config()
    assert cfg.model == "claude-sonnet-5-5" and cfg.effort == "medium"


def test_price_table():
    cfg = load_config()
    u = Usage(input_tokens=1_000_000, output_tokens=1_000_000)
    assert cost_of(cfg, "claude-sonnet-5-5", u) == 12.0
    assert cost_of(cfg, "claude-opus-5-5", u) == 24.0
    assert abs(cost_of(cfg, "claude-haiku-5-5", u) - 0.6) < 1e-9
    assert cost_of(cfg, "claude-fable-5-2", u) == 48.0
    assert cost_of(cfg, "some-new-model", u) == 48.0  # unknown ids price high on purpose


def test_cache_read_is_cheaper_than_input():
    cfg = load_config()
    full = cost_of(cfg, "claude-opus-5-5", Usage(input_tokens=1_000_000))
    read = cost_of(cfg, "claude-opus-5-5", Usage(cache_read_input_tokens=1_000_000))
    write = cost_of(cfg, "claude-opus-5-5", Usage(cache_creation_input_tokens=1_000_000))
    assert read < full < write


def test_guard_stops_at_limit_and_counts_in_flight():
    cfg = load_config()
    t = CostTracker(cfg, 1.0)
    assert t.may_start()
    t.start()
    u = t.finish("claude-sonnet-5-5", Usage(input_tokens=250_000))  # $0.50
    assert abs(u.cost_usd - 0.5) < 1e-9 and t.may_start()
    t.start()
    t.start()  # two in flight at a mean of $0.50 each reach the limit
    assert not t.may_start()
    t.finish("claude-sonnet-5-5", Usage(input_tokens=250_000))
    t.finish("claude-sonnet-5-5", Usage(input_tokens=250_000))
    assert not t.may_start()


def test_no_limit():
    t = CostTracker(load_config(), None)
    t.start()
    t.finish("claude-opus-5-5", Usage(output_tokens=10**9))
    assert t.may_start()
