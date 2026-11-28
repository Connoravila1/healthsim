"""Model output -> Rust Action JSON. Golden actions are written to fixtures/actions
(UPDATE_FIXTURES=1) and read back by the Rust fixture test, which checks they are
legal answers to the same example requests."""

import json
import os

import pytest

from llm_agent import models as m
from llm_agent import outputs as o

from conftest import FIXTURES, load_requests

REQS = load_requests()
SAMPLES = {
    "choose_coverage": o.CoverageOut(option=1, reason="affordable with my condition"),
    "choose_employer_plan": o.CoverageOut(option=2, reason="lower premium"),
    "seek_care": o.CareOut(kind="go", option=0, months=None, reason="in network"),
    "seek_care_nowhere": o.CareOut(kind="forgo", option=None, months=None, reason="nowhere to go"),
    "pay_or_default": o.PayOut(pay_cents=40000, file_bankruptcy=False, seek_charity=True, crowdfund=False, reason="apply for aid first"),
    "set_price": o.PriceOut(price_cents=19000, reason="queues suggest demand"),
    "design_product": o.ProductOut(kind="launch", product_id=None, annual_premium_cents=480000, name="Plain Plan",
                                   deductible_cents=300000, coinsurance=0.3, copay_primary_cents=None, oop_max_cents=700000, reason="fill a gap"),
    "design_product_with_products": o.ProductOut(kind="reprice", product_id=11, annual_premium_cents=590000, name=None,
                                                 deductible_cents=None, coinsurance=None, copay_primary_cents=None, oop_max_cents=None, reason="loss ratio 93%"),
    "offer_benefits": o.BenefitsOut(offer=False, quote_ids=[], single_share=0.0, family_share=0.0, waiting_period_days=0, min_hours=30,
                                    covers_part_time=False, covers_spouses=True, covers_retirees=False, wage_adjustment=0.0, reason="cannot afford"),
    "offer_benefits_with_quotes": o.BenefitsOut(offer=True, quote_ids=[2, 1], single_share=0.7, family_share=0.4, waiting_period_days=30, min_hours=30,
                                                covers_part_time=False, covers_spouses=True, covers_retirees=False, wage_adjustment=-0.01, reason="self-fund with stop-loss"),
    "consider_job_change": o.JobOut(accept=True, reason="higher wage"),
    "found_enterprise": o.FoundOut(
        found=True, name="Open Door Clinics", capabilities=["deliver_care", "advise_fee_only"], care_services=["primary_care", "telehealth"],
        care_capacity_units=500.0, risk_deductible_cents=None, risk_coinsurance=None, risk_oop_max_cents=None, pool_promised_share_paid=None,
        pool_max_grant_cents=None, pool_excludes_preexisting=None, pool_monthly_contribution_cents=None, target_age_band="young_adult",
        target_income_quintile=2, target_risk_band="low", regions=[1], revenue_basis="subscription", legal_form="for_profit",
        capital_cents=100000000, margin_aggressiveness=0.3, reason="unmet demand"),
    "found_enterprise_empty": o.FoundOut(
        found=False, name=None, capabilities=[], care_services=[], care_capacity_units=None, risk_deductible_cents=None, risk_coinsurance=None,
        risk_oop_max_cents=None, pool_promised_share_paid=None, pool_max_grant_cents=None, pool_excludes_preexisting=None,
        pool_monthly_contribution_cents=None, target_age_band=None, target_income_quintile=None, target_risk_band=None, regions=[],
        revenue_basis="premiums", legal_form="for_profit", capital_cents=0, margin_aggressiveness=0.5, reason="no signal"),
    "custom": o.ChoiceOut(index=1, reason="fits the budget"),
}


def req(name):
    return m.REQUEST_ADAPTER.validate_python(REQS[name])


def test_every_example_has_a_sample_and_every_type_a_schema():
    assert set(SAMPLES) == set(REQS)
    assert set(o.OUTPUT_FOR) == set(m.REQUEST_TYPES)


@pytest.mark.parametrize("name", sorted(SAMPLES))
def test_golden_actions(name):
    resp = o.to_response(req(name), SAMPLES[name])
    path = FIXTURES / "actions" / f"{name}.json"
    text = json.dumps(resp, indent=2, sort_keys=True) + "\n"
    if os.environ.get("UPDATE_FIXTURES") or not path.exists():
        path.parent.mkdir(exist_ok=True)
        path.write_text(text)
    assert path.read_text() == text


def test_benefits_funding_comes_from_first_quote_and_menu_filters():
    a = o.to_response(req("offer_benefits_with_quotes"), SAMPLES["offer_benefits_with_quotes"])["action"]
    assert a["funding"]["kind"] == "self_funded"
    assert [p["product"] for p in a["plan_menu"]] == [102]  # the fully insured quote has another funding mode
    assert a["wage_adjustment"] == -0.01 and a["offer"] is True


def test_benefits_clamps_out_of_range_numbers():
    s = SAMPLES["offer_benefits_with_quotes"].model_copy(update={"single_share": 1.7, "wage_adjustment": 3.0, "quote_ids": [3]})
    a = o.to_response(req("offer_benefits_with_quotes"), s)["action"]
    assert a["contribution"]["single_share"] == 1.0 and a["wage_adjustment"] == 0.5
    assert a["funding"] == {"kind": "ichra", "allowance": 480000}


def test_benefits_empty_quote_ids_keep_current():
    s = SAMPLES["offer_benefits_with_quotes"].model_copy(update={"quote_ids": []})
    a = o.to_response(req("offer_benefits_with_quotes"), s)["action"]
    assert a["funding"] == {"kind": "fully_insured", "carrier": 7}
    with pytest.raises(o.ActionError):
        o.to_response(req("offer_benefits"), s)  # no current benefit and no quotes


def test_unknown_ids_are_rejected():
    with pytest.raises(o.ActionError):
        o.to_response(req("choose_coverage"), o.CoverageOut(option=9, reason=""))
    with pytest.raises(o.ActionError):
        o.to_response(req("seek_care"), o.CareOut(kind="go", option=7, months=None, reason=""))
    with pytest.raises(o.ActionError):
        o.to_response(req("custom"), o.ChoiceOut(index=2, reason=""))
    bad = SAMPLES["design_product_with_products"].model_copy(update={"product_id": 99})
    with pytest.raises(o.ActionError):
        o.to_response(req("design_product_with_products"), bad)


def test_unavailable_avenues_are_rejected():
    with pytest.raises(o.ActionError):
        o.to_response(req("pay_or_default"), SAMPLES["pay_or_default"].model_copy(update={"crowdfund": True}))


def test_price_cap_enforced():
    with pytest.raises(o.ActionError):
        o.to_response(req("set_price"), o.PriceOut(price_cents=10**7, reason=""))


def test_illegal_capability_and_excess_capital_rejected():
    s = SAMPLES["found_enterprise"]
    with pytest.raises(o.ActionError):
        o.to_response(req("found_enterprise"), s.model_copy(update={"capabilities": ["reinsure"]}))
    with pytest.raises(o.ActionError):
        o.to_response(req("found_enterprise"), s.model_copy(update={"capital_cents": 10**12}))
    a = o.to_response(req("found_enterprise"), s)["action"]
    assert a["enterprise"]["model"]["capabilities"][0]["capability"] == "deliver_care"
    assert o.to_response(req("found_enterprise_empty"), SAMPLES["found_enterprise_empty"])["action"] == {"type": "found", "enterprise": None}


def test_launch_changes_only_named_terms():
    a = o.to_response(req("design_product"), SAMPLES["design_product"])["action"]
    cs = a["spec"]["cost_sharing"]
    assert (cs["deductible"], cs["coinsurance"], cs["oop_max"], cs["copay_primary"]) == (300000, 0.3, 700000, 3000)
    assert a["spec"]["name"] == "Plain Plan" and a["annual_premium"] == 480000


@pytest.mark.parametrize("name", sorted(REQS))
def test_default_action_is_a_complete_action(name):
    a = o.default_action(req(name))
    assert "type" in a
