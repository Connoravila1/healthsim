"""Pydantic mirror of the Rust ``hs_core::decide`` request types.

The JSON shape is exactly what serde produces. Money is an integer number of
cents. Models forbid unknown fields, so a field added on the Rust side without
updating this file fails the schema-consistency test (tests/fixtures/requests
are written by the Rust tests) instead of passing silently.

Deeply nested hs-core structures the service never needs to read (product
specs, workforce statistics, finances, plan menus) are kept as plain JSON
(``dict``); they are shown to the model and echoed back, not interpreted.
"""

from __future__ import annotations

from typing import Annotated, Any, Literal, Union

from pydantic import BaseModel, ConfigDict, Field, TypeAdapter

Money = int  # cents


class Strict(BaseModel):
    model_config = ConfigDict(extra="forbid")


# --- shared views -----------------------------------------------------------


class Traits(Strict):
    risk_aversion: float
    present_bias: float
    health_literacy: float
    inertia: float
    network_size: float
    care_seeking: float


class HealthView(Strict):
    risk_class: int
    disability: float
    conditions: list[str]
    expected_annual_spend: Money


class PersonView(Strict):
    age_years: int
    sex: Literal["female", "male"]
    region: int
    household_size: int
    dependents: int
    household_income: Money
    assets: Money
    medical_debt: Money
    other_debt: Money
    employment: str
    health: HealthView
    traits: Traits


class CoverageOption(Strict):
    id: int
    product: int | None
    source: Literal["employer", "marketplace", "direct", "public", "spouse_plan", "cobra", "none"]
    name: str
    terms: str
    annual_premium_net: Money
    deductible: Money
    coinsurance: float
    oop_max: Money
    network_breadth: float
    is_current: bool


class ActiveCoverage(Strict):
    name: str
    deductible_remaining: Money
    coinsurance: float
    oop_remaining: Money


class CareDescription(Strict):
    service: str
    urgency: Literal["emergent", "urgent", "scheduled", "preventive", "maintenance"]
    condition: str
    shoppable: bool
    deferrable_months: int
    risk_if_forgone: str


class CareOption(Strict):
    id: int
    provider: int | None
    name: str
    price: Money | None
    patient_cost_estimate: Money | None
    in_network: bool
    wait_months: float
    quality: float


class BillView(Strict):
    creditor: str
    amount: Money
    months_overdue: int
    in_collections: bool


class ProviderView(Strict):
    id: int
    kind: str
    region: int
    utilization: float
    cash: Money
    payer_mix: list[float]


class CompetitorPrice(Strict):
    price: Money
    utilization: float | None


class PriceConstraints(Strict):
    max_price: Money | None
    must_post: bool
    single_price: bool


class ProductSummary(Strict):
    id: int
    terms: str
    enrollees: int
    annual_premium: Money
    loss_ratio: float
    profit: Money


class FirmView(Strict):
    id: int
    capital: Money
    products: list[ProductSummary]
    launch_cost: Money
    competitors: int


class CurrentBenefits(Strict):
    funding: dict[str, Any]
    plan_menu: list[dict[str, Any]]
    contribution: dict[str, Any]
    eligibility: dict[str, Any]
    waiting_period_days: int
    enrolled: int
    annual_cost: Money


class PassThroughState(Strict):
    last_premium_change: float
    last_wage_adjustment: float
    pass_through_estimate: float


class EmployerView(Strict):
    id: int
    size_band: str
    industry: int
    sector: str
    unionized_share: float
    workforce: dict[str, Any]
    finances: dict[str, Any]
    labor_market: dict[str, Any]
    objectives: dict[str, Any]
    current: CurrentBenefits | None
    pass_through: PassThroughState
    mandate_penalty_if_no_offer: Money | None


class BenefitQuote(Strict):
    source: int
    funding: dict[str, Any]
    option: CoverageOption
    tier: str
    annual_cost_single: Money
    annual_cost_family: Money
    admin_fee_per_member_month: Money
    stop_loss_premium: Money
    note: str


class JobView(Strict):
    wage_annual: Money
    hours_per_week: int
    tenure_months: int
    occupation_class: int
    union_member: bool
    marginal_tax_rate: float
    employer_size: str


class JobOfferView(Strict):
    wage_annual: Money
    hours_per_week: int
    benefits: CoverageOption | None
    waiting_period_days: int
    employer_size: str
    note: str


class EntryOpportunity(Strict):
    segment: dict[str, Any]
    segment_size: int
    unmet_demand: float
    observed_margin: float | None
    incumbents: int
    note: str


class CapabilityLegality(Strict):
    kind: str | dict[str, str]
    legality: dict[str, Any]


# --- requests ---------------------------------------------------------------


class ChooseCoverage(Strict):
    type: Literal["choose_coverage"]
    person: PersonView
    options: list[CoverageOption]


class SeekCare(Strict):
    type: Literal["seek_care"]
    person: PersonView
    need: CareDescription
    coverage: list[ActiveCoverage]
    options: list[CareOption]


class PayOrDefault(Strict):
    type: Literal["pay_or_default"]
    person: PersonView
    bills: list[BillView]
    can_file_bankruptcy: bool
    can_seek_charity: bool
    can_crowdfund: bool


class SetPrice(Strict):
    type: Literal["set_price"]
    provider: ProviderView
    service: str
    current_price: Money
    cost_per_unit: Money
    units_last_year: int
    competitors: list[CompetitorPrice]
    constraints: PriceConstraints


class DesignProduct(Strict):
    type: Literal["design_product"]
    firm: FirmView
    legal_notes: list[str]
    template: dict[str, Any]


class OfferBenefits(Strict):
    type: Literal["offer_benefits"]
    employer: EmployerView
    quotes: list[BenefitQuote]
    ichra_allowed: bool
    erisa_preemption: bool


class ChooseEmployerPlan(Strict):
    type: Literal["choose_employer_plan"]
    person: PersonView
    job: JobView
    options: list[CoverageOption]
    family: bool


class ConsiderJobChange(Strict):
    type: Literal["consider_job_change"]
    person: PersonView
    current_job: JobView
    current_benefits: CoverageOption | None
    offer: JobOfferView
    job_lock_months: int


class FoundEnterprise(Strict):
    type: Literal["found_enterprise"]
    signals: list[EntryOpportunity]
    legal_capabilities: list[CapabilityLegality]
    founder_capital: Money
    existing_models: list[str]


class Custom(Strict):
    type: Literal["custom"]
    prompt: str
    facts: Any
    options: list[str]


DecisionRequest = Annotated[
    Union[
        ChooseCoverage,
        SeekCare,
        PayOrDefault,
        SetPrice,
        DesignProduct,
        OfferBenefits,
        ChooseEmployerPlan,
        ConsiderJobChange,
        FoundEnterprise,
        Custom,
    ],
    Field(discriminator="type"),
]

REQUEST_ADAPTER: TypeAdapter = TypeAdapter(DecisionRequest)
REQUEST_TYPES = [
    "choose_coverage", "seek_care", "pay_or_default", "set_price", "design_product",
    "offer_benefits", "choose_employer_plan", "consider_job_change", "found_enterprise", "custom",
]


# --- point, response envelope -----------------------------------------------


class ActorRef(Strict):
    kind: Literal["consumer", "insurer", "provider", "employer", "firm"]
    id: int


class DecisionPoint(Strict):
    run_id: int
    actor: ActorRef
    period: int


class DecisionResponse(BaseModel):
    """``hs_core::decide::DecisionResponse``: the action (kept as the JSON the
    Rust ``Action`` enum deserialises) and an optional reason."""

    model_config = ConfigDict(extra="forbid")
    action: dict[str, Any]
    reason: str | None = None


class WireRequest(BaseModel):
    """One input line."""

    model_config = ConfigDict(extra="ignore")
    id: int
    point: DecisionPoint
    request: dict[str, Any]  # validated separately so a bad request yields an error response
    fallback: DecisionResponse | None = None
    model: str | None = None  # per-request override of the service model
