//! Example requests of every [`DecisionRequest`] variant (and a few variants of
//! the richer ones). They back the schema-consistency test that writes the
//! JSON fixtures the Python service is checked against, and they are handy
//! for tests in other crates.

use hs_core::care::{ServiceLine, Urgency};
use hs_core::contract::ProductSpec;
use hs_core::decide::{
    ActiveCoverage, BenefitQuote, BillView, CareDescription, CareOption, CompetitorPrice, CoverageOption, CurrentBenefits,
    DecisionRequest, EmployerView, FirmView, HealthView, JobOfferView, JobView, OptionSource, PassThroughState, PersonView,
    PriceConstraints, ProductSummary, ProviderView,
};
use hs_core::employer::{
    Contribution, Eligibility, Employer, EmployerPlan, Funding, Industry, PlanTier, Sector, SizeBand, WorkforceStats,
};
use hs_core::enterprise::{CapabilityKind, CapabilityLegality, EntryOpportunity, Legality, SegmentSpec};
use hs_core::ids::{EmployerId, EnterpriseId, FirmId, ProductId, ProviderId, RegionId};
use hs_core::metrics::{AgeBand, RiskBand};
use hs_core::people::{Sex, Traits};
use hs_core::units::Money;

/// A household with a chronic condition and modest means.
pub fn person() -> PersonView {
    PersonView {
        age_years: 41,
        sex: Sex::Male,
        region: RegionId(2),
        household_size: 3,
        dependents: 2,
        household_income: Money::from_whole_dollars(72_000),
        assets: Money::from_whole_dollars(4_000),
        medical_debt: Money::ZERO,
        other_debt: Money::from_whole_dollars(9_000),
        employment: "employed".into(),
        health: HealthView {
            risk_class: 6,
            disability: 0.0,
            conditions: vec!["type 2 diabetes".into()],
            expected_annual_spend: Money::from_whole_dollars(6_000),
        },
        traits: Traits::default(),
    }
}

/// Coverage options: stay uninsured (id 0, current) or two marketplace plans.
pub fn coverage_options() -> Vec<CoverageOption> {
    let opt = |id: u32, name: &str, prem: i64, ded: i64, coins: f32, oop: i64, net: f32| CoverageOption {
        id,
        product: if id == 0 { None } else { Some(ProductId(id)) },
        source: if id == 0 { OptionSource::None } else { OptionSource::Marketplace },
        name: name.into(),
        terms: if id == 0 { "no coverage".into() } else { format!("{name}: deductible, coinsurance, out-of-pocket maximum") },
        annual_premium_net: Money::from_whole_dollars(prem),
        deductible: Money::from_whole_dollars(ded),
        coinsurance: coins,
        oop_max: Money::from_whole_dollars(oop),
        network_breadth: net,
        is_current: id == 0,
    };
    vec![
        opt(0, "uninsured", 0, 0, 1.0, 0, 0.0),
        opt(1, "silver", 3_600, 2_500, 0.2, 8_000, 0.8),
        opt(2, "bronze", 2_400, 6_000, 0.4, 9_000, 0.7),
    ]
}

fn job() -> JobView {
    JobView {
        wage_annual: Money::from_whole_dollars(50_000),
        hours_per_week: 40,
        tenure_months: 30,
        occupation_class: 3,
        union_member: false,
        marginal_tax_rate: 0.22,
        employer_size: SizeBand::Mid,
    }
}

fn employer_view(current: Option<CurrentBenefits>) -> EmployerView {
    let e = Employer::new(EmployerId(1), Industry(4), Sector::Private, RegionId(1), WorkforceStats { headcount: 80, ..Default::default() });
    EmployerView {
        id: e.id,
        size_band: e.size_band,
        industry: e.industry,
        sector: e.sector,
        unionized_share: 0.0,
        workforce: e.workforce.clone(),
        finances: e.finances,
        labor_market: e.labor_market,
        objectives: e.objectives,
        current,
        pass_through: PassThroughState::default(),
        mandate_penalty_if_no_offer: Some(Money::from_whole_dollars(100_000)),
    }
}

fn quote(id: u32, source: u32, funding: Funding, tier: PlanTier, single: i64, family: i64) -> BenefitQuote {
    let mut option = coverage_options().remove(1);
    option.id = id;
    option.product = Some(ProductId(100 + id));
    option.source = OptionSource::Employer;
    option.name = format!("group plan {id}");
    BenefitQuote {
        source: EnterpriseId(source),
        funding,
        option,
        tier,
        annual_cost_single: Money::from_whole_dollars(single),
        annual_cost_family: Money::from_whole_dollars(family),
        admin_fee_per_member_month: Money::ZERO,
        stop_loss_premium: Money::ZERO,
        note: "renewal rates depend on last year's claims".into(),
    }
}

/// Every request kind, named (the name is the fixture file name), with extra
/// examples of the variants that carry richer structure.
pub fn example_requests() -> Vec<(&'static str, DecisionRequest)> {
    let funding_ins = Funding::FullyInsured { carrier: EnterpriseId(7) };
    let current = CurrentBenefits {
        funding: funding_ins.clone(),
        plan_menu: vec![EmployerPlan { product: ProductId(101), tier: PlanTier::Ppo, hsa_contribution: Money::ZERO }],
        contribution: Contribution { single_share: 0.75, family_share: 0.5, flat_amounts: None },
        eligibility: Eligibility { min_hours: 30, covers_part_time: false, covers_spouses: true, covers_retirees: false },
        waiting_period_days: 60,
        enrolled: 52,
        annual_cost: Money::from_whole_dollars(310_000),
    };
    vec![
        ("choose_coverage", DecisionRequest::ChooseCoverage { person: person(), options: coverage_options() }),
        (
            "seek_care",
            DecisionRequest::SeekCare {
                person: person(),
                need: CareDescription {
                    service: ServiceLine::OutpatientSurgery,
                    urgency: Urgency::Scheduled,
                    condition: "gallbladder disease".into(),
                    shoppable: true,
                    deferrable_months: 6,
                    risk_if_forgone: "recurring pain; small chance of a serious infection".into(),
                },
                coverage: vec![ActiveCoverage {
                    name: "silver".into(),
                    deductible_remaining: Money::from_whole_dollars(1_200),
                    coinsurance: 0.2,
                    oop_remaining: Money::from_whole_dollars(6_000),
                }],
                options: vec![
                    CareOption {
                        id: 0,
                        provider: Some(ProviderId(3)),
                        name: "regional hospital".into(),
                        price: Some(Money::from_whole_dollars(14_000)),
                        patient_cost_estimate: Some(Money::from_whole_dollars(3_900)),
                        in_network: true,
                        wait_months: 1.5,
                        quality: 0.7,
                    },
                    CareOption {
                        id: 1,
                        provider: None,
                        name: "surgery center".into(),
                        price: None,
                        patient_cost_estimate: None,
                        in_network: false,
                        wait_months: 0.5,
                        quality: 0.6,
                    },
                ],
            },
        ),
        (
            "seek_care_nowhere",
            DecisionRequest::SeekCare {
                person: person(),
                need: CareDescription {
                    service: ServiceLine::PrimaryCare,
                    urgency: Urgency::Maintenance,
                    condition: "type 2 diabetes".into(),
                    shoppable: false,
                    deferrable_months: 3,
                    risk_if_forgone: "worsening blood sugar control".into(),
                },
                coverage: vec![],
                options: vec![],
            },
        ),
        (
            "pay_or_default",
            DecisionRequest::PayOrDefault {
                person: person(),
                bills: vec![
                    BillView { creditor: "St. Mary's Hospital".into(), amount: Money::from_whole_dollars(8_200), months_overdue: 4, in_collections: false },
                    BillView { creditor: "collection agency".into(), amount: Money::from_whole_dollars(1_100), months_overdue: 9, in_collections: true },
                ],
                can_file_bankruptcy: true,
                can_seek_charity: true,
                can_crowdfund: false,
            },
        ),
        (
            "set_price",
            DecisionRequest::SetPrice {
                provider: ProviderView {
                    id: ProviderId(3),
                    kind: "independent primary care".into(),
                    region: RegionId(1),
                    utilization: 1.15,
                    cash: Money::from_whole_dollars(240_000),
                    payer_mix: [0.55, 0.30, 0.10, 0.05],
                },
                service: ServiceLine::PrimaryCare,
                current_price: Money::from_whole_dollars(180),
                cost_per_unit: Money::from_whole_dollars(120),
                units_last_year: 5_200,
                competitors: vec![
                    CompetitorPrice { price: Money::from_whole_dollars(165), utilization: Some(0.8) },
                    CompetitorPrice { price: Money::from_whole_dollars(210), utilization: None },
                ],
                constraints: PriceConstraints { max_price: Some(Money::from_whole_dollars(400)), must_post: true, single_price: false },
            },
        ),
        (
            "design_product",
            DecisionRequest::DesignProduct {
                firm: FirmView {
                    id: FirmId(1),
                    capital: Money::from_whole_dollars(10_000_000),
                    products: vec![],
                    launch_cost: Money::from_whole_dollars(500_000),
                    competitors: 4,
                },
                legal_notes: vec!["every applicant must be accepted at the same price".into()],
                template: ProductSpec::standard_major_medical("Template"),
            },
        ),
        (
            "design_product_with_products",
            DecisionRequest::DesignProduct {
                firm: FirmView {
                    id: FirmId(2),
                    capital: Money::from_whole_dollars(25_000_000),
                    products: vec![ProductSummary {
                        id: ProductId(11),
                        terms: "major medical, broad network".into(),
                        enrollees: 18_000,
                        annual_premium: Money::from_whole_dollars(5_400),
                        loss_ratio: 0.93,
                        profit: Money::from_whole_dollars(-1_200_000),
                    }],
                    launch_cost: Money::from_whole_dollars(500_000),
                    competitors: 3,
                },
                legal_notes: vec![],
                template: ProductSpec::standard_major_medical("Template"),
            },
        ),
        ("offer_benefits", DecisionRequest::OfferBenefits { employer: employer_view(None), quotes: vec![], ichra_allowed: true, erisa_preemption: true }),
        (
            "offer_benefits_with_quotes",
            DecisionRequest::OfferBenefits {
                employer: employer_view(Some(current)),
                quotes: vec![
                    quote(1, 7, funding_ins, PlanTier::Ppo, 7_200, 19_000),
                    quote(
                        2,
                        8,
                        Funding::SelfFunded { tpa: Some(EnterpriseId(9)), pbm: None, stop_loss: Some(EnterpriseId(10)), attachment_point: Money::from_whole_dollars(75_000) },
                        PlanTier::Hdhp,
                        6_100,
                        16_400,
                    ),
                    quote(3, 11, Funding::Ichra { allowance: Money::from_whole_dollars(4_800) }, PlanTier::Ppo, 4_800, 4_800),
                ],
                ichra_allowed: true,
                erisa_preemption: true,
            },
        ),
        (
            "choose_employer_plan",
            DecisionRequest::ChooseEmployerPlan { person: person(), job: job(), options: coverage_options(), family: true },
        ),
        (
            "consider_job_change",
            DecisionRequest::ConsiderJobChange {
                person: person(),
                current_job: job(),
                current_benefits: coverage_options().into_iter().nth(1),
                offer: JobOfferView {
                    wage_annual: Money::from_whole_dollars(60_000),
                    hours_per_week: 40,
                    benefits: None,
                    waiting_period_days: 90,
                    employer_size: SizeBand::Micro,
                    note: "requires moving to another region".into(),
                },
                job_lock_months: 14,
            },
        ),
        (
            "found_enterprise",
            DecisionRequest::FoundEnterprise {
                signals: vec![EntryOpportunity {
                    segment: SegmentSpec { age_band: Some(AgeBand::YoungAdult), income_quintile: Some(2), risk_band: Some(RiskBand::Low), regions: vec![RegionId(1)] },
                    segment_size: 120_000,
                    unmet_demand: 0.35,
                    observed_margin: Some(0.04),
                    incumbents: 2,
                    note: "many in this group have no coverage and no regular source of care".into(),
                }],
                legal_capabilities: vec![
                    CapabilityLegality { kind: CapabilityKind::DeliverCare, legality: Legality::Legal },
                    CapabilityLegality { kind: CapabilityKind::BearRisk, legality: Legality::Licensed { requirement: "capital reserve".into() } },
                    CapabilityLegality { kind: CapabilityKind::Reinsure, legality: Legality::Illegal { reason: "not permitted".into() } },
                ],
                founder_capital: Money::from_whole_dollars(2_000_000),
                existing_models: vec!["\"Metro Health\" (ForProfit, revenue from Premiums) serving everyone: bears risk".into()],
            },
        ),
        (
            "found_enterprise_empty",
            DecisionRequest::FoundEnterprise { signals: vec![], legal_capabilities: vec![], founder_capital: Money::from_whole_dollars(50_000), existing_models: vec![] },
        ),
        (
            "custom",
            DecisionRequest::Custom {
                prompt: "Which of these programs should the clinic join?".into(),
                facts: serde_json::json!({"patients": 1200, "budget_dollars": 50000}),
                options: vec!["program a".into(), "program b".into()],
            },
        ),
    ]
}
