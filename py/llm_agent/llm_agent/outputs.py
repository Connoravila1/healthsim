"""What the model is asked to return for each request type, and how that is
turned into the JSON of a Rust ``Action``.

The output schemas are deliberately small and flat (structured outputs work
best that way). They mirror the Rust ``Action`` variants: the model picks
among the options the request lists, or fills a few numbers, plus a short
``reason``. Money is in cents. Rich actions (benefit offers, product
launches, new enterprises) are assembled here from the model's choices and
the facts in the request; the model never writes nested contract terms.

Invalid choices (an option id that does not exist, an illegal capability)
raise :class:`ActionError`; the service then returns the caller's fallback.
"""

from __future__ import annotations

import copy
from typing import Any, Literal

from pydantic import BaseModel, Field

from . import models as m


class ActionError(ValueError):
    """The model's answer cannot be turned into a legal action."""


# --- output schemas ----------------------------------------------------------


class CoverageOut(BaseModel):
    option: int = Field(description="The id of the chosen option.")
    reason: str = Field(description="One or two sentences on why.")


class CareOut(BaseModel):
    kind: Literal["go", "defer", "forgo"] = Field(description="Get the care now, put it off, or do without.")
    option: int | None = Field(description="Option id to go to (only when kind is go).")
    months: int | None = Field(description="Months to wait before deciding again (only when kind is defer).")
    reason: str


class PayOut(BaseModel):
    pay_cents: int = Field(description="Amount to pay now across all bills, in cents (0 or more).")
    file_bankruptcy: bool
    seek_charity: bool
    crowdfund: bool
    reason: str


class PriceOut(BaseModel):
    price_cents: int = Field(description="New price per unit, in cents.")
    reason: str


class ProductOut(BaseModel):
    kind: Literal["keep", "launch", "retire", "reprice"]
    product_id: int | None = Field(description="Product to retire or reprice.")
    annual_premium_cents: int | None = Field(description="Annual premium in cents (launch and reprice).")
    name: str | None = Field(description="Name of a launched product.")
    deductible_cents: int | None = Field(description="Launch only: change the template's deductible.")
    coinsurance: float | None = Field(description="Launch only: share of costs members pay after the deductible (0 to 1).")
    copay_primary_cents: int | None = Field(description="Launch only: change the primary-care copay.")
    oop_max_cents: int | None = Field(description="Launch only: change the annual out-of-pocket maximum.")
    reason: str


class BenefitsOut(BaseModel):
    offer: bool = Field(description="Offer health benefits at all.")
    quote_ids: list[int] = Field(
        description="Ids of the quotes to offer (the first sets how the benefit is funded). Empty to keep the current arrangement."
    )
    single_share: float = Field(description="Employer share of the self-only premium, 0 to 1.")
    family_share: float = Field(description="Employer share of the family premium, 0 to 1.")
    waiting_period_days: int
    min_hours: int = Field(description="Minimum weekly hours to be eligible.")
    covers_part_time: bool
    covers_spouses: bool
    covers_retirees: bool
    wage_adjustment: float = Field(
        description="Change in wages as a fraction, for example -0.01 for a 1% cut; between -0.5 and 0.5."
    )
    reason: str


class JobOut(BaseModel):
    accept: bool = Field(description="True to take the new job, false to stay.")
    reason: str


CapabilityName = Literal[
    "deliver_care", "bear_risk", "reinsure", "advise_fee_only", "advise_commission", "advise_subscription",
    "inform_price_comparison", "inform_quality_ratings", "finance_medical_credit", "finance_income_share",
    "pool_mutual_aid", "pool_sharing_ministry", "pool_charity", "broker_medical_tourism",
    "broker_direct_contracting", "hold_death_benefit", "employ",
]
ServiceName = Literal[
    "primary_care", "urgent_care", "emergency", "inpatient_medical", "inpatient_surgical", "outpatient_surgery",
    "imaging", "lab", "specialist_visit", "oncology_chemo", "oncology_radiation", "dialysis", "mental_health",
    "substance_use", "maternity", "neonatal", "rehab", "long_term_care", "pharmacy_generic", "pharmacy_brand",
    "pharmacy_specialty", "telehealth",
]


class FoundOut(BaseModel):
    found: bool = Field(description="Found a new enterprise (true) or not (false).")
    name: str | None
    capabilities: list[CapabilityName] = Field(description="What the enterprise does; at least one if found.")
    care_services: list[ServiceName] = Field(description="Service lines delivered (deliver_care).")
    care_capacity_units: float | None = Field(description="Monthly capacity of the care delivered (deliver_care).")
    risk_deductible_cents: int | None = Field(description="Deductible of the contract it sells (bear_risk).")
    risk_coinsurance: float | None = Field(description="Share members pay after the deductible, 0 to 1 (bear_risk).")
    risk_oop_max_cents: int | None = Field(description="Out-of-pocket maximum of the contract (bear_risk).")
    pool_promised_share_paid: float | None = Field(description="Share of eligible requests the pool promises to pay (pool_*).")
    pool_max_grant_cents: int | None = Field(description="Largest single grant (pool_*); null for no limit.")
    pool_excludes_preexisting: bool | None = Field(description="Whether pre-existing conditions are excluded (pool_*).")
    pool_monthly_contribution_cents: int | None = Field(description="Monthly contribution per member (pool_*).")
    target_age_band: Literal["child", "young_adult", "mid_adult", "pre_retirement", "young_old", "old"] | None
    target_income_quintile: int | None = Field(description="1 (lowest) to 5, or null for all.")
    target_risk_band: Literal["low", "medium", "high"] | None
    regions: list[int] = Field(description="Region ids to serve; empty for everywhere.")
    revenue_basis: Literal[
        "premiums", "fees_for_service", "subscription", "commission", "interest_or_income_share", "donations", "spread"
    ]
    legal_form: Literal["for_profit", "nonprofit", "mutual"]
    capital_cents: int = Field(description="Capital the founders put in, at most what they have.")
    margin_aggressiveness: float = Field(description="0 (modest margins) to 1 (maximum margins).")
    reason: str


class ChoiceOut(BaseModel):
    index: int = Field(description="Index (starting at 0) of the chosen option.")
    reason: str


OUTPUT_FOR: dict[str, type[BaseModel]] = {
    "choose_coverage": CoverageOut,
    "choose_employer_plan": CoverageOut,
    "seek_care": CareOut,
    "pay_or_default": PayOut,
    "set_price": PriceOut,
    "design_product": ProductOut,
    "offer_benefits": BenefitsOut,
    "consider_job_change": JobOut,
    "found_enterprise": FoundOut,
    "custom": ChoiceOut,
}


# --- helpers -----------------------------------------------------------------


def _clamp(x: float, lo: float, hi: float) -> float:
    return max(lo, min(hi, x))


def _need(cond: bool, msg: str) -> None:
    if not cond:
        raise ActionError(msg)


STANDARD_MAJOR_MEDICAL: dict[str, Any] = {
    "name": "Template",
    "scope": {"services": [], "conditions": [], "network": {"kind": "broad"}, "regions": []},
    "payment": {"kind": "fee_for_service"},
    "trigger": {"kind": "medical_bill"},
    "cost_sharing": {"deductible": 150000, "coinsurance": 0.2, "copay_primary": 3000, "oop_max": 800000, "income_scaled": False},
    "duration": {"kind": "annual"},
    "pricing": {"kind": "age_banded", "max_ratio": 3.0},
    "portability": "none",
    "warranty_days": 0,
    "bundled": [],
}
"""``ProductSpec::standard_major_medical`` as JSON; a test keeps it equal to the template Rust sends."""


def _with_cost_sharing(spec: dict[str, Any], deductible: int | None, coinsurance: float | None,
                       oop_max: int | None, copay: int | None = None) -> dict[str, Any]:
    spec = copy.deepcopy(spec)
    cs = spec["cost_sharing"]
    if deductible is not None:
        cs["deductible"] = max(0, deductible)
    if coinsurance is not None:
        cs["coinsurance"] = _clamp(coinsurance, 0.0, 1.0)
    if copay is not None:
        cs["copay_primary"] = max(0, copay)
    if oop_max is not None:
        cs["oop_max"] = max(0, oop_max)
    return spec


# --- conversion --------------------------------------------------------------


def to_response(req: Any, out: BaseModel) -> dict[str, Any]:
    """The JSON of a Rust ``DecisionResponse`` for the model's output."""
    resp: dict[str, Any] = {"action": _action(req, out)}
    reason = getattr(out, "reason", None)
    if reason:
        resp["reason"] = reason
    return resp


def _action(req: Any, o: Any) -> dict[str, Any]:
    t = req.type
    if t in ("choose_coverage", "choose_employer_plan"):
        _need(any(x.id == o.option for x in req.options), f"coverage option {o.option} does not exist")
        return {"type": "coverage", "option": o.option}
    if t == "seek_care":
        if o.kind == "go":
            _need(o.option is not None and any(x.id == o.option for x in req.options), f"care option {o.option} does not exist")
            return {"type": "care", "kind": "go", "option": o.option}
        if o.kind == "defer":
            return {"type": "care", "kind": "defer", "months": int(_clamp(o.months or 1, 1, 255))}
        return {"type": "care", "kind": "forgo"}
    if t == "pay_or_default":
        _need(not (o.file_bankruptcy and not req.can_file_bankruptcy), "bankruptcy is not available")
        _need(not (o.seek_charity and not req.can_seek_charity), "charity is not available")
        _need(not (o.crowdfund and not req.can_crowdfund), "crowdfunding is not available")
        return {"type": "pay", "pay": max(0, o.pay_cents), "file_bankruptcy": o.file_bankruptcy,
                "seek_charity": o.seek_charity, "crowdfund": o.crowdfund}
    if t == "set_price":
        _need(o.price_cents > 0, "price must be positive")
        cap = req.constraints.max_price
        _need(cap is None or o.price_cents <= cap, "price above the allowed maximum")
        return {"type": "price", "price": o.price_cents}
    if t == "design_product":
        return _product(req, o)
    if t == "offer_benefits":
        return _benefits(req, o)
    if t == "consider_job_change":
        return {"type": "job", "accept": o.accept}
    if t == "found_enterprise":
        return _found(req, o)
    if t == "custom":
        _need(0 <= o.index < len(req.options), f"choice {o.index} out of range")
        return {"type": "choice", "index": o.index}
    raise ActionError(f"unknown request type {t}")


def _product(req: m.DesignProduct, o: ProductOut) -> dict[str, Any]:
    ids = {p.id for p in req.firm.products}
    if o.kind == "keep":
        return {"type": "product", "kind": "keep"}
    if o.kind == "launch":
        _need(o.annual_premium_cents is not None and o.annual_premium_cents > 0, "launch needs a positive annual premium")
        spec = _with_cost_sharing(req.template, o.deductible_cents, o.coinsurance, o.oop_max_cents, o.copay_primary_cents)
        if o.name:
            spec["name"] = o.name
        return {"type": "product", "kind": "launch", "spec": spec, "annual_premium": o.annual_premium_cents}
    _need(o.product_id in ids, f"product {o.product_id} is not one of the firm's products")
    if o.kind == "retire":
        return {"type": "product", "kind": "retire", "product": o.product_id}
    _need(o.annual_premium_cents is not None and o.annual_premium_cents > 0, "reprice needs a positive annual premium")
    return {"type": "product", "kind": "reprice", "product": o.product_id, "annual_premium": o.annual_premium_cents}


def _benefits(req: m.OfferBenefits, o: BenefitsOut) -> dict[str, Any]:
    eligibility = {"min_hours": int(_clamp(o.min_hours, 0, 255)), "covers_part_time": o.covers_part_time,
                   "covers_spouses": o.covers_spouses, "covers_retirees": o.covers_retirees}
    contribution = {"single_share": _clamp(o.single_share, 0.0, 1.0), "family_share": _clamp(o.family_share, 0.0, 1.0),
                    "flat_amounts": None}
    base = {"type": "benefits", "contribution": contribution, "eligibility": eligibility,
            "waiting_period_days": int(_clamp(o.waiting_period_days, 0, 365)),
            "wage_adjustment": _clamp(o.wage_adjustment, -0.5, 0.5)}
    if not o.offer:
        return {**base, "offer": False, "funding": {"kind": "none"}, "plan_menu": []}
    quotes = {q.option.id: q for q in req.quotes}
    chosen: list[m.BenefitQuote] = []
    for qid in o.quote_ids:
        _need(qid in quotes, f"quote {qid} does not exist")
        if quotes[qid] not in chosen:
            chosen.append(quotes[qid])
    if not chosen:
        cur = req.employer.current
        _need(cur is not None and cur.funding.get("kind") != "none", "no quote chosen and no current benefit to keep")
        return {**base, "offer": True, "funding": cur.funding, "plan_menu": cur.plan_menu}
    funding = chosen[0].funding
    _need(funding.get("kind") != "ichra" or req.ichra_allowed, "ICHRA is not allowed")
    menu = [
        {"product": q.option.product, "tier": q.tier, "hsa_contribution": 0}
        for q in chosen
        if q.funding.get("kind") == funding.get("kind") and q.option.product is not None
    ]
    return {**base, "offer": True, "funding": funding, "plan_menu": menu}


_CAPABILITY_KIND: dict[str, Any] = {
    "deliver_care": "deliver_care", "bear_risk": "bear_risk", "reinsure": "reinsure",
    "advise_fee_only": {"advise": "fee_only"}, "advise_commission": {"advise": "commission"},
    "advise_subscription": {"advise": "subscription"},
    "inform_price_comparison": {"inform": "price_comparison"}, "inform_quality_ratings": {"inform": "quality_ratings"},
    "finance_medical_credit": {"finance": "medical_credit"}, "finance_income_share": {"finance": "income_share_or_loan"},
    "pool_mutual_aid": {"pool": "mutual_aid"}, "pool_sharing_ministry": {"pool": "sharing_ministry"},
    "pool_charity": {"pool": "charity"}, "broker_medical_tourism": {"broker": "medical_tourism"},
    "broker_direct_contracting": {"broker": "direct_contracting"},
    "hold_death_benefit": {"hold": "death_benefit_counterparty"}, "employ": "employ",
}


def json_key(kind: Any) -> str:
    """A hashable key for a CapabilityKind JSON value (a string or a one-entry object)."""
    if isinstance(kind, dict):
        ((k, v),) = kind.items()
        return f"{k}:{v}"
    return str(kind)


def _capability(name: str, o: FoundOut, firm_name: str) -> dict[str, Any]:
    if name == "deliver_care":
        _need(bool(o.care_services), "deliver_care needs care_services")
        return {"capability": "deliver_care", "services": list(o.care_services),
                "capacity_units": max(1.0, o.care_capacity_units or 100.0)}
    if name == "bear_risk":
        spec = _with_cost_sharing(STANDARD_MAJOR_MEDICAL, o.risk_deductible_cents, o.risk_coinsurance, o.risk_oop_max_cents)
        spec["name"] = firm_name
        return {"capability": "bear_risk", "contract": spec}
    if name == "reinsure":
        return {"capability": "reinsure"}
    if name.startswith("advise_"):
        return {"capability": "advise", "fee_basis": name.removeprefix("advise_")}
    if name.startswith("inform_"):
        return {"capability": "inform", "kind": name.removeprefix("inform_")}
    if name.startswith("finance_"):
        return {"capability": "finance", "kind": "medical_credit" if name.endswith("credit") else "income_share_or_loan"}
    if name.startswith("pool_"):
        share = 1.0 if o.pool_promised_share_paid is None else o.pool_promised_share_paid
        rules = {"promised_share_paid": _clamp(share, 0.0, 1.0), "max_grant": o.pool_max_grant_cents,
                 "excludes_preexisting": bool(o.pool_excludes_preexisting),
                 "monthly_contribution": max(0, o.pool_monthly_contribution_cents or 0)}
        return {"capability": "pool", "kind": name.removeprefix("pool_"), "rules": rules}
    if name.startswith("broker_"):
        return {"capability": "broker", "kind": name.removeprefix("broker_")}
    if name == "hold_death_benefit":
        return {"capability": "hold", "kind": "death_benefit_counterparty"}
    if name == "employ":
        return {"capability": "employ"}
    raise ActionError(f"unknown capability {name}")


def _found(req: m.FoundEnterprise, o: FoundOut) -> dict[str, Any]:
    # `Action::Found(Option<NewEnterprise>)` cannot be serialised by serde in hs-core, so the
    # service sends {"type": "found", "enterprise": null | {...}}; hs-llm rebuilds the action.
    if not o.found:
        return {"type": "found", "enterprise": None}
    caps = list(dict.fromkeys(o.capabilities))
    _need(bool(caps), "a business needs at least one capability")
    legality = {json_key(c.kind): c.legality.get("status") for c in req.legal_capabilities}
    for c in caps:
        _need(legality.get(json_key(_CAPABILITY_KIND[c])) != "illegal", f"capability {c} is not legal")
    _need(0 <= o.capital_cents <= req.founder_capital, "capital outside what the founders have")
    name = (o.name or "").strip() or "New enterprise"
    segment: dict[str, Any] = {}
    if o.target_age_band:
        segment["age_band"] = o.target_age_band
    if o.target_income_quintile is not None:
        _need(1 <= o.target_income_quintile <= 5, "income quintile must be 1 to 5")
        segment["income_quintile"] = o.target_income_quintile
    if o.target_risk_band:
        segment["risk_band"] = o.target_risk_band
    if o.regions:
        segment["regions"] = list(o.regions)
    return {
        "type": "found",
        "enterprise": {
            "model": {"name": name, "capabilities": [_capability(c, o, name) for c in caps], "target_segment": segment,
                      "revenue_basis": o.revenue_basis, "legal_form": o.legal_form},
            "capital": o.capital_cents,
            "regions": list(o.regions),
            "conduct": {"honesty": 1.0, "margin_aggressiveness": _clamp(o.margin_aggressiveness, 0.0, 1.0)},
            "latent_quality": 0.5,
        },
    }


# --- the neutral default ------------------------------------------------------


def default_action(req: Any) -> dict[str, Any]:
    """Neutral placeholder answer (mirrors ``hs_llm::default_response``), used only when a
    request arrives without a fallback."""
    t = req.type
    if t in ("choose_coverage", "choose_employer_plan"):
        pick = next((x for x in req.options if x.is_current), req.options[0] if req.options else None)
        return {"type": "coverage", "option": pick.id if pick else 0}
    if t == "seek_care":
        return {"type": "care", "kind": "go", "option": req.options[0].id} if req.options else {"type": "care", "kind": "forgo"}
    if t == "pay_or_default":
        return {"type": "pay", "pay": 0, "file_bankruptcy": False, "seek_charity": False, "crowdfund": False}
    if t == "set_price":
        return {"type": "price", "price": req.current_price}
    if t == "design_product":
        return {"type": "product", "kind": "keep"}
    if t == "offer_benefits":
        cur = req.employer.current
        if cur is None:
            return {"type": "benefits", "offer": False, "funding": {"kind": "none"}, "plan_menu": [],
                    "contribution": {"single_share": 0.0, "family_share": 0.0, "flat_amounts": None},
                    "eligibility": {"min_hours": 30, "covers_part_time": False, "covers_spouses": True, "covers_retirees": False},
                    "waiting_period_days": 0, "wage_adjustment": 0.0}
        return {"type": "benefits", "offer": cur.funding.get("kind") != "none", "funding": cur.funding,
                "plan_menu": cur.plan_menu, "contribution": cur.contribution, "eligibility": cur.eligibility,
                "waiting_period_days": cur.waiting_period_days, "wage_adjustment": 0.0}
    if t == "consider_job_change":
        return {"type": "job", "accept": False}
    if t == "found_enterprise":
        return {"type": "found", "enterprise": None}
    return {"type": "choice", "index": 0}
