"""Schema consistency with Rust: the fixtures are written by the Rust tests
(`cargo test -p hs-llm --test fixtures`) from the real hs-core types."""

import pytest

from llm_agent import models as m
from llm_agent.outputs import STANDARD_MAJOR_MEDICAL
from llm_agent.prompts import ACTOR_FOR_REQUEST

from conftest import load_requests

REQS = load_requests()


def test_every_request_variant_has_a_fixture():
    assert {r["type"] for r in REQS.values()} == set(m.REQUEST_TYPES)
    assert set(ACTOR_FOR_REQUEST) == set(m.REQUEST_TYPES)


@pytest.mark.parametrize("name", sorted(REQS))
def test_fixture_loads_into_pydantic_models(name):
    req = m.REQUEST_ADAPTER.validate_python(REQS[name])
    assert req.type == REQS[name]["type"]
    # Round trip: nothing is dropped or renamed (unknown fields are forbidden on the way in).
    assert req.model_dump(mode="json") == REQS[name]


def test_unknown_field_is_rejected():
    bad = dict(REQS["choose_coverage"])
    bad["surprise"] = 1
    with pytest.raises(Exception):
        m.REQUEST_ADAPTER.validate_python(bad)


def test_standard_template_matches_rust():
    template = dict(REQS["design_product"]["template"])
    expected = dict(STANDARD_MAJOR_MEDICAL)
    template.pop("name"), expected.pop("name")
    assert template == expected
