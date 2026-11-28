import json
import re

from llm_agent import models as m
from llm_agent import prompts

from conftest import load_requests

BANNED = re.compile(r"free[- ]market|single[- ]payer|socialis|capitalis|universal|medicare for all|obamacare|conservative|liberal|progressive|libertarian|ideolog", re.I)


def test_system_prompts_are_neutral_and_stable():
    for actor, text in prompts.SYSTEM_PROMPTS.items():
        assert not BANNED.search(text), actor
        assert "right answer" in text  # tells the model there is none, rather than naming one
    assert prompts.system_prompt("seek_care") == prompts.system_prompt("choose_coverage")
    assert prompts.system_prompt("set_price") != prompts.system_prompt("offer_benefits")


def test_system_prompts_are_long_enough_to_cache():
    # Newest models cache prefixes from 512 tokens (about 2,000 characters).
    for actor, text in prompts.SYSTEM_PROMPTS.items():
        assert len(text) > 2000, actor


def test_user_message_is_deterministic_and_has_ids_and_no_scenario_labels():
    for name, raw in load_requests().items():
        req = m.REQUEST_ADAPTER.validate_python(raw)
        a = prompts.user_message(req.type, req.model_dump(mode="json"))
        b = prompts.user_message(req.type, req.model_dump(mode="json"))
        assert a == b
        assert not BANNED.search(a), name
        assert "run_id" not in a
    cov = m.REQUEST_ADAPTER.validate_python(load_requests()["choose_coverage"])
    text = prompts.user_message("choose_coverage", cov.model_dump(mode="json"))
    assert '"id":2' in text and "silver" in text


def test_custom_lists_indexed_options():
    req = m.REQUEST_ADAPTER.validate_python(load_requests()["custom"])
    text = prompts.user_message("custom", req.model_dump(mode="json"))
    assert "0: program a" in text and "1: program b" in text
