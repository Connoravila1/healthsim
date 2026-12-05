//! `hs-coverage`: the demand-financing half of the market.
//!
//! Who is covered by what, at what price, who pays the bill, and what happens to households after the bill.
//! [`Coverage`] implements [`hs_market_api::CoverageMarket`] (and so [`hs_market_api::CoverageView`]).
//!
//! # What is modelled
//!
//! * **Risk bearers and products** ([`bearer`], [`pricing`], [`search`]): insurers are enterprises with
//!   `BearRisk`; products are [`hs_core::contract::ProductSpec`]s priced from expected cost, experience
//!   credibility, the policy's rating rule, loss-ratio floors and investment income. Firms retire, reprice and launch
//!   products each year by evolutionary search over the building blocks with a profit fitness, or ask an external
//!   decider. Pools (sharing ministries, charity), advisors (fee-only or commission), lenders and reinsurers are
//!   enterprises with the matching capability. Failure of an insurer is a shock.
//! * **Public programs** ([`programs`]): Medicare, Medicaid/CHIP (expansion is a regional attribute), ACA credits and
//!   cost-sharing reductions, dual eligibles, single payer, universal basic, universal catastrophic, mandate with
//!   subsidies and risk equalization, backstop accounts. Administered fee schedules, a government budget, and state
//!   budget squeezes in downturns.
//! * **Employers** ([`employer`]): offer, funding (fully insured, self-funded with TPA/PBM/stop-loss, ICHRA, direct
//!   contracting), contribution, eligibility, waiting periods, wage pass-through, workers' plan choice with frictions,
//!   COBRA, job lock.
//! * **Individual choice** ([`choice`]): expected utility with risk aversion, present bias, inertia, limited
//!   attention, advisors, and bankruptcy as implicit insurance.
//! * **Adjudication** ([`adjudicate`]): accumulators, networks, reference prices, surprise-billing protection,
//!   coordination of benefits, denials and appeals, prior authorization, administrative cost.
//! * **Household finance** ([`finance`]): liquid assets, credit, medical debt (carried or sold), charity, crowdfunding,
//!   default and bankruptcy.
//!
//! # Conventions
//!
//! * Everything is deterministic: random numbers come from [`hs_core::rng`] streams of the `Decision`, `Market` and
//!   `Social` kinds keyed by `(entity, period, salt)` (see [`util::salt`]); this crate never touches `Health` streams.
//! * Parameters live in `params/coverage/*.toml` and are resolved once into [`params_gen::CovParams`].
//! * Households pay every premium, bill and health tax out of `People::assets` (and borrow when short); the
//!   population crate should treat `income` as before those. Employers pay their contributions from their own
//!   books (`Employer::finances`).
//!
//! # Simplifications (documented so they can be revisited)
//!
//! * Employment dynamics (job loss, hiring, wage growth) belong to the population crate; this crate detects
//!   separations by watching `People::employment` and reacts (COBRA, special enrollment, Medicaid).
//! * Capitated products pay the insurer's cost as the fixed monthly capitation; the claim-level payment is still
//!   reported to the provider side. Risk transfer to the capitated provider group is not tracked on the provider's books.
//! * Seniors choose among traditional Medicare, Medigap, employer retiree coverage and Medicare Advantage, with Part D
//!   and a Medicaid long-term-care route (see the `seniors` module for what is simplified).
//! * Pre-existing condition exclusions use the risk class at joining as a proxy for conditions.
//! * Medical bills are modelled at the claim level against annual accumulators; there are no multi-year benefit periods.
//! * Hospital financial assistance is applied when the household settles the bill (delivery must not discount the
//!   same bill at the door or the discount is counted twice).
//! * The administered price of the universal basic tier is a fixed fraction of Medicare; waits arise in delivery
//!   because basic prices are lower, not from a queue model here.
//! * Donors in crowdfunding and charity are outside the modelled population; their gifts are external inflows.
//! * Region-level attributes (Medicaid expansion, price index, geographic adjustment) are drawn once per run from
//!   `Market` streams.

#![allow(clippy::too_many_arguments, clippy::collapsible_if, clippy::needless_range_loop)]
#![warn(missing_docs)]

pub mod actuarial;
pub mod adjudicate;
pub mod annual;
pub mod bearer;
pub mod choice;
pub mod employer;
pub mod expected;
mod family;
pub mod finance;
mod medicaid_history;
pub mod monthly;
pub mod params_gen;
pub mod pricing;
pub mod product;
pub mod programs;
pub mod search;
pub mod seed;
pub mod seniors;
pub mod state;
pub mod util;

#[cfg(test)]
mod tests;

use crate::actuarial::SpendGrid;
use crate::expected::{ExpectedCostModel, RiskScoreCost};
use crate::params_gen::CovParams;
use crate::product::Product;
use crate::state::*;
use hs_core::care::{CareNeed, ServiceLine};
use hs_core::ctx::Ctx;
use hs_core::employer::Employer;
use hs_core::ids::{EnterpriseId, PersonId, ProductId, RegionId};
use hs_core::people::People;
use hs_core::policy::Policy;
use hs_core::units::Money;
use hs_market_api::{
    Adjudication, Booking, CareOffer, Collection, CoverageMarket, CoverageView, DeliveryView, Enterprises, PayerContext, PayerKey,
    PublicProgram,
};
use smallvec::SmallVec;
use std::collections::BTreeMap;
use std::sync::Arc;

pub use crate::employer::{JobDecision, JobOffer};
pub use crate::expected::ExpectedCostFn;

/// The seven public programs in table order.
pub const PROGRAMS: [PublicProgram; 7] = [
    PublicProgram::Medicare,
    PublicProgram::Medicaid,
    PublicProgram::SinglePayer,
    PublicProgram::UniversalBasic,
    PublicProgram::UniversalCatastrophic,
    PublicProgram::Backstop,
    PublicProgram::OtherDirect,
];

/// Position of a program in [`PROGRAMS`].
pub fn program_index(p: PublicProgram) -> usize {
    PROGRAMS.iter().position(|x| *x == p).expect("all programs listed")
}

/// Coverage and household finance. Implements [`CoverageMarket`].
#[derive(Clone)]
pub struct Coverage {
    pub(crate) p: CovParams,
    pub(crate) expected: Option<Arc<dyn ExpectedCostModel>>,
    pub(crate) grid: SpendGrid,
    pub(crate) pol: Policy,
    pub(crate) n_regions: usize,
    pub(crate) started: bool,
    // markets
    pub(crate) products: Vec<Product>,
    pub(crate) prog_product: [ProductId; 7],
    pub(crate) bearers: BTreeMap<EnterpriseId, Bearer>,
    pub(crate) pools: BTreeMap<EnterpriseId, Pool>,
    pub(crate) advisors: BTreeMap<EnterpriseId, Advisor>,
    pub(crate) lenders: BTreeMap<EnterpriseId, Lender>,
    // employers
    pub(crate) employers: Vec<EmployerRec>,
    pub(crate) seed_employers: Vec<Employer>,
    pub(crate) employers_supplied: bool,
    pub(crate) workers: Vec<Vec<hs_core::ids::PersonId>>,
    // people
    pub(crate) pc: PersonCols,
    pub(crate) debtors: Vec<hs_core::ids::PersonId>,
    pub(crate) checked_births: usize,
    /// Income already used for private premiums by household during this billing month.
    pub(crate) income_used_for_premiums: Vec<Money>,
    paid_exchange: PaidExchange,
    pub(crate) backstop_funded: Vec<bool>,
    // regions
    pub(crate) expansion: Vec<bool>,
    /// Seeds used to give each household a stable state of residence for the Medicaid expansion draw.
    history: Option<medicaid_history::History>,
    pub(crate) seeds: Option<hs_core::rng::RunSeeds>,
    /// Firms that appeared since the last month's sync, awaiting their first benefit arrangement.
    pub(crate) new_firms: Vec<usize>,
    /// Administration of private insurers booked this month (claims processing, overhead, fixed costs).
    pub(crate) private_admin_month: Money,
    /// Share of firms in each size band with a median wage below the low-wage line, at the first year.
    pub(crate) low_wage_share: [f64; hs_core::employer::SizeBand::COUNT],
    pub(crate) geo: Vec<f64>,
    pub(crate) snap: Snap,
    // government and money
    pub(crate) gov: Gov,
    pub(crate) ledger: Ledger,
    pub(crate) price_level: f64,
    pub(crate) cpi_level: f64,
    /// Guarantee-fund top-ups of insurers' capital, charged to next month's public spending.
    pub(crate) guarantee_pending: Money,
    pub(crate) wealth: f64,
    pub(crate) wealth_peak: f64,
    pub(crate) squeeze: f64,
    pub(crate) enroll: Vec<Vec<u32>>,
    pub(crate) enroll_next: Vec<Vec<u32>>,
    pub(crate) payers_region: Vec<u32>,
    pub(crate) benchmark: Vec<f64>,
    /// Regions where no private basic (silver) plan is on sale this month; under the mandate the public plan takes in the uninsured there.
    pub(crate) no_basic_plan: Vec<bool>,
    pub(crate) counterparties: Vec<EnterpriseId>,
    pub(crate) stat_year: Stats,
    pub(crate) pending_capital: BTreeMap<EnterpriseId, Money>,
    pub(crate) pending_employer_cost: Money,
    pub(crate) last_spread: f64,
    pub(crate) medicare_age: f64,
    pub(crate) drag_level: f64,
    pub(crate) reinsurers: Vec<EnterpriseId>,
    pub(crate) trend: f64,
    pub(crate) age_norm: f64,
    pub(crate) cost_per_life_last: f64,
    pub(crate) policy_dirty: bool,
    /// First month in which renewals resume after a continuous enrollment mandate.
    pub(crate) medicaid_unwind_start: Option<hs_core::units::Month>,
    /// Parameters were re-read this month (a dated parameter change): reopen enrollment like a policy change.
    pub(crate) params_reloaded: bool,
    pub(crate) started_employers: bool,
    pub(crate) structural_price: Vec<f64>,
    pub(crate) last_open: Option<hs_core::units::Month>,
    /// True during the start-of-run enrollment, when everyone shops (nobody has a status quo yet).
    pub(crate) initial_pass: bool,
    /// Mean expected annual cost of living people by five-year age band and sex (index `2 * band + female`),
    /// refreshed at each open enrollment: the anchor of people's perception of their own cost.
    pub(crate) age_mean_cost: Vec<f64>,
    /// Bills owed and paid by patients this year by (insured, uninsured) and household FPL band, dollars.
    pub(crate) paid_acc: [[(f64, f64); 6]; 2],
    /// Share of their patient bills that people end up paying (the rest goes to charity, bad debt or bankruptcy), by
    /// (insured, uninsured) and FPL band, learned from the year's collections at each open enrollment.
    pub(crate) paid_share: [[f64; 6]; 2],
    /// Diagnosis-triggered indemnity already paid, by person and product.
    pub(crate) dx_paid: std::collections::BTreeSet<(hs_core::ids::PersonId, hs_core::ids::ProductId)>,
    pub(crate) uninsured_by_region: Vec<u32>,
    pub(crate) hsa_self_limit: f64,
    pub(crate) hsa_family_limit: f64,
    /// The stand-alone Medicare Part D product (drugs).
    pub(crate) part_d: Option<ProductId>,
    /// The employer retiree supplement product, if any bearer exists to carry it.
    pub(crate) retiree_plan: Option<ProductId>,
    /// Medicare Advantage plans and their bids.
    pub(crate) ma_plans: Vec<MaPlan>,
    /// Fee-for-service Medicare spending per beneficiary in the reference region (dollars per year), from the last annual step.
    pub(crate) ffs_spend: f64,
}

/// Running diagnostics (see [`Coverage::stats`]).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Stats {
    /// Claims adjudicated this year.
    pub claims: u64,
    /// Claims denied this year.
    pub denied: u64,
    /// Medical bankruptcies this year.
    pub bankruptcies: u64,
    /// Products launched this year.
    pub launched: u32,
    /// Products retired this year.
    pub retired: u32,
}

impl Coverage {
    /// Collect a bill with direct knowledge of the type of treating facility.
    pub fn collect_at_facility(&mut self, ctx: &mut Ctx, people: &mut People, ents: &mut Enterprises, person: PersonId, amount: Money, hospital: bool) -> Collection {
        self.collect_after_discount(ctx, people, ents, person, amount, hospital, Money::ZERO)
    }

    /// Collect the outstanding balance, crediting assistance the facility already granted at booking.
    pub fn collect_after_discount(&mut self, ctx: &mut Ctx, people: &mut People, ents: &mut Enterprises, person: PersonId, amount: Money, hospital: bool, prior_discount: Money) -> Collection {
        let col = self.collect_impl(ctx, people, ents, person, amount, hospital, prior_discount);
        if amount > Money::ZERO {
            let unins = people.active_holdings(person, ctx.month).next().is_none() as usize;
            let b = fpl_band6(self.fpl_ratio(people, person));
            let cell = &mut self.paid_acc[unins][b];
            cell.0 += amount.dollars();
            cell.1 += (col.paid + col.financed).dollars();
        }
        col
    }

    /// Change the final policy year on an existing historical state eligibility path.
    pub fn set_state_medicaid_cutoff(&mut self, last: i32) {
        if let Some(history) = &mut self.history {
            history.set_last_year(last);
        }
    }

    /// Does the person receive SSI this month?
    pub fn receives_ssi(&self, person: PersonId) -> bool {
        self.pc.ssi.get(person.idx()).copied().unwrap_or(false)
    }
}

impl Coverage {
    /// A coverage market with parameters resolved from `params` (re-resolved from `ctx.params` at start).
    pub fn new(params: &hs_core::params::ParamSet) -> Coverage {
        let p = CovParams::from_params(params);
        let grid = SpendGrid::new(p.choice_spend_grid.max(8.0) as usize);
        Coverage {
            p,
            expected: None,
            grid,
            pol: Policy::default(),
            n_regions: 1,
            started: false,
            products: Vec::new(),
            prog_product: [ProductId(0); 7],
            bearers: BTreeMap::new(),
            pools: BTreeMap::new(),
            advisors: BTreeMap::new(),
            lenders: BTreeMap::new(),
            employers: Vec::new(),
            seed_employers: Vec::new(),
            employers_supplied: false,
            workers: Vec::new(),
            pc: PersonCols::default(),
            debtors: Vec::new(),
            checked_births: 0,
            income_used_for_premiums: Vec::new(),
            paid_exchange: PaidExchange::default(),
            backstop_funded: Vec::new(),
            expansion: Vec::new(),
            history: None,
            seeds: None,
            new_firms: Vec::new(),
            private_admin_month: Money::ZERO,
            low_wage_share: [0.0; hs_core::employer::SizeBand::COUNT],
            geo: Vec::new(),
            paid_acc: [[(0.0, 0.0); 6]; 2],
            paid_share: [[-1.0; 6]; 2],
            age_mean_cost: Vec::new(),
            snap: Snap::default(),
            gov: Gov::default(),
            ledger: Ledger::default(),
            price_level: 1.0,
            cpi_level: 1.0,
            guarantee_pending: Money::ZERO,
            wealth: 1.0,
            wealth_peak: 1.0,
            squeeze: 0.0,
            enroll: Vec::new(),
            enroll_next: Vec::new(),
            payers_region: Vec::new(),
            benchmark: Vec::new(),
            no_basic_plan: Vec::new(),
            counterparties: Vec::new(),
            stat_year: Stats::default(),
            pending_capital: BTreeMap::new(),
            pending_employer_cost: Money::ZERO,
            last_spread: 0.02,
            medicare_age: 65.0,
            drag_level: 1.0,
            reinsurers: Vec::new(),
            trend: 1.0,
            age_norm: 1.5,
            cost_per_life_last: 0.0,
            policy_dirty: false,
            medicaid_unwind_start: None,
            params_reloaded: false,
            started_employers: false,
            structural_price: Vec::new(),
            last_open: None,
            initial_pass: false,
            dx_paid: Default::default(),
            uninsured_by_region: Vec::new(),
            hsa_self_limit: 4300.0,
            hsa_family_limit: 8550.0,
            part_d: None,
            retiree_plan: None,
            ma_plans: Vec::new(),
            ffs_spend: 0.0,
        }
    }
}

impl Coverage {
    /// Medical Marketplace enrollment and premiums collected in this billing month.
    pub fn paid_exchange(&self) -> PaidExchange { self.paid_exchange }

    /// Use a different expected-cost model for underwriting and choice (for example one that reads the health model).
    pub fn with_expected_cost(mut self, model: Arc<dyn ExpectedCostModel>) -> Coverage {
        self.expected = Some(model);
        self
    }

    /// Use a plain function as the expected-cost model; reclassification hazards follow the default rule.
    pub fn with_expected_cost_fn(mut self, cost: fn(&People, PersonId, hs_core::units::Month) -> f64) -> Coverage {
        self.expected = Some(Arc::new(ExpectedCostFn { cost, fallback: RiskScoreCost::from_params(&self.p) }));
        self
    }

    /// Start with these employers (their ids index the employer table); otherwise employers are inferred
    /// from `People::employment`.
    ///
    /// When the list is supplied, the caller owns the employer table (population changes headcounts and firm
    /// births there) and lends it each month through [`Coverage::sync_employers_in`] and
    /// [`Coverage::sync_employers_out`]; employers are then never inferred from `People::employment`.
    pub fn with_employers(mut self, employers: Vec<Employer>) -> Coverage {
        self.employers_supplied = !employers.is_empty();
        self.seed_employers = employers;
        self
    }

    /// The employers this crate manages, indexed by `EmployerId`.
    pub fn employers(&self) -> impl Iterator<Item = &Employer> + '_ {
        self.employers.iter().map(|r| &r.e)
    }

    /// Diagnostics for the year so far.
    pub fn stats(&self) -> Stats {
        self.stat_year
    }

    /// Every product ever created (public programs first).
    pub fn products(&self) -> &[Product] {
        &self.products
    }

    /// Cumulative money flows.
    pub fn ledger(&self) -> &Ledger {
        &self.ledger
    }

    /// Book operating grants paid by the delivery market before the month's tax and borrowing decision.
    pub fn record_provider_support(&mut self, paid: Money) {
        self.gov.provider_support_month += paid;
    }

    /// Government accounts.
    pub fn government(&self) -> &Gov {
        &self.gov
    }

    /// How the person's primary coverage was obtained.
    pub fn source_of(&self, person: PersonId) -> Source {
        self.pc.source.get(person.idx()).copied().unwrap_or_default()
    }

    /// The premium split of the policy the person holds as primary.
    pub fn premium_flow(&self, person: PersonId) -> PremFlow {
        self.pc.prem.get(person.idx()).copied().unwrap_or_default()
    }

    /// Restricted-account balance of the person (health-status payouts).
    pub fn restricted_account(&self, person: PersonId) -> Money {
        self.pc.status_acct.get(person.idx()).copied().unwrap_or(Money::ZERO)
    }

    /// The stand-alone Medicare Part D product, if the run has one.
    pub fn part_d_product(&self) -> Option<ProductId> {
        self.part_d
    }

    /// Share of employers (with workers) offering coverage, by size band.
    pub fn offer_rate_by_size(&self) -> [f64; 5] {
        let mut n = [0.0; 5];
        let mut o = [0.0; 5];
        for r in self.employers.iter().filter(|r| r.e.workforce.headcount > 0) {
            let b = r.e.size_band.index();
            n[b] += 1.0;
            if r.e.offers_coverage() {
                o[b] += 1.0;
            }
        }
        std::array::from_fn(|i| if n[i] > 0.0 { o[i] / n[i] } else { 0.0 })
    }

    /// Benchmark (second-lowest silver) premium per month in dollars for a person of `age`, before subsidies:
    /// the mean over regions with a silver plan on sale of the regional benchmark, scaled by the rating age curve
    /// exactly as an enrollee is charged (the manual rate is at the average working-age relativity, `age_norm`).
    pub fn benchmark_premium_monthly(&self, age: u32) -> f64 {
        let on_sale: Vec<f64> = self.benchmark.iter().copied().filter(|b| *b > 0.0).collect();
        if on_sale.is_empty() {
            return 0.0;
        }
        let mean = on_sale.iter().sum::<f64>() / on_sale.len() as f64;
        mean * self.reference_age_factor(age) / self.age_norm / 12.0
    }

    /// Diagnostics: whether a person is Medicaid-eligible now, and the household's income as a ratio of the poverty line.
    pub fn medicaid_eligibility(&self, people: &hs_core::people::People, person: PersonId, now: hs_core::units::Month) -> (bool, f64) {
        (self.medicaid_eligible(people, person, now), self.fpl_ratio(people, person))
    }

    /// Is Medicaid expanded in the region? (The share of the region's households whose state expanded is a
    /// person-level draw; this reports whether more than half did.)
    pub fn medicaid_expanded(&self, region: usize) -> bool {
        self.expansion.get(region).copied().unwrap_or(false)
    }

    /// Does the household live in a state that expanded Medicaid? A stable draw per household against the
    /// expansion share, so the share is right at any number of regions (a region is not one state).
    pub(crate) fn household_in_expansion_state(&self, household: hs_core::ids::HouseholdId) -> bool {
        if let Some(h) = self.history { return h.limits(household, h.current).1; }
        match self.seeds {
            Some(s) => crate::util::u01(&s, hs_core::rng::StreamKind::Market, household.raw(), 1, crate::util::salt::EXPANSION) < self.p.medicaid_expansion_share,
            None => false,
        }
    }

    /// ACS comparison cohort for this residence. True means January 2014 expansion,
    /// false means no expansion by December 2019; other adoption dates are excluded.
    pub fn aca_expansion_cohort(&self, household: hs_core::ids::HouseholdId) -> Option<bool> {
        self.history?.early_vs_non(household)
    }

    /// Actual number of jurisdictions with expansion in force when dated state rules are running.
    pub fn expansion_jurisdictions(&self, now: hs_core::units::Month) -> Option<usize> {
        Some(self.history?.count(now))
    }

    /// The share of living people in expansion states.
    pub fn medicaid_expansion_population_share(&self, people: &hs_core::people::People) -> f64 {
        let (mut n, mut e) = (0u64, 0u64);
        for id in people.alive_ids() {
            n += 1;
            e += self.household_in_expansion_state(people.households.residence(people.household[id.idx()])) as u64;
        }
        if n == 0 { 0.0 } else { e as f64 / n as f64 }
    }

    /// The resolved parameters.
    pub fn params(&self) -> &CovParams {
        &self.p
    }

    /// Insurers and other role state keyed by enterprise (read-only views).
    pub fn bearers(&self) -> &BTreeMap<EnterpriseId, Bearer> {
        &self.bearers
    }

    /// Pools keyed by enterprise.
    pub fn pools(&self) -> &BTreeMap<EnterpriseId, Pool> {
        &self.pools
    }
}

impl CoverageView for Coverage {
    fn payers_in(&self, region: RegionId) -> SmallVec<[PayerKey; 16]> {
        let r = region.idx().min(self.n_regions.max(1) - 1);
        let mut v: SmallVec<[PayerKey; 16]> = SmallVec::new();
        for prog in PROGRAMS {
            if self.program_active(prog) {
                v.push(PayerKey::Public(prog));
            }
        }
        for p in self.products.iter().filter(|p| p.segment != crate::product::Segment::Public && crate::product::pays_bills(p.kind)) {
            let members = self.enroll.get(p.id.idx()).and_then(|e| e.get(r)).copied().unwrap_or(0);
            if p.active && (p.sold_in_region(r) || members > 0) {
                v.push(PayerKey::Product(p.id));
            }
        }
        v
    }

    fn enrollment(&self, payer: PayerKey, region: RegionId) -> u32 {
        let r = region.idx();
        match payer {
            PayerKey::Cash => self.uninsured_by_region.get(r).copied().unwrap_or(0),
            PayerKey::Product(p) => self.enroll.get(p.idx()).and_then(|e| e.get(r)).copied().unwrap_or(0),
            PayerKey::Public(prog) => self.enroll.get(self.program_product(prog).idx()).and_then(|e| e.get(r)).copied().unwrap_or(0),
        }
    }

    fn administered_unit_price(&self, program: PublicProgram, service: ServiceLine, region: RegionId) -> Option<Money> {
        let r = region.idx().min(self.n_regions.max(1) - 1);
        self.admin_price(program, service, r).map(crate::util::money)
    }

    fn reference_price(&self, payer: PayerKey, service: ServiceLine, region: RegionId) -> Option<Money> {
        let r = region.idx().min(self.n_regions.max(1) - 1);
        match payer {
            PayerKey::Cash => None,
            PayerKey::Public(prog) => self.administered_unit_price(prog, service, region),
            PayerKey::Product(p) => {
                let prod = self.products.get(p.idx())?;
                match prod.spec.payment {
                    hs_core::contract::PaymentMode::ReferencePrice { fraction } => Some(crate::util::money(self.medicare_unit(service, r) * fraction as f64)),
                    _ if self.pol.prices.reference_pricing => Some(crate::util::money(self.medicare_unit(service, r) * self.p.adj_policy_reference_multiple)),
                    _ => None,
                }
            }
        }
    }
}

impl CoverageMarket for Coverage {
    fn on_start(&mut self, ctx: &mut Ctx, people: &mut People, ents: &mut Enterprises) {
        self.start_impl(ctx, people, ents);
    }

    fn on_params_changed(&mut self, ctx: &mut Ctx, people: &People) {
        self.reload_params(ctx, people.alive_count() as f64, true);
    }

    fn annual(&mut self, ctx: &mut Ctx, people: &mut People, ents: &mut Enterprises, delivery: &dyn DeliveryView) {
        self.annual_impl(ctx, people, ents, delivery);
    }

    fn begin_month(&mut self, ctx: &mut Ctx, people: &mut People, ents: &mut Enterprises) {
        self.begin_month_impl(ctx, people, ents);
    }

    fn payer_context(&self, ctx: &Ctx, people: &People, person: PersonId) -> PayerContext {
        self.payer_context_impl(people, person, ctx.month)
    }

    fn adjudicate(&mut self, ctx: &mut Ctx, people: &People, ents: &Enterprises, need: &CareNeed, offer: &CareOffer, booking: &Booking) -> Adjudication {
        self.note_condition(need, ctx.month);
        // Patients can meet an office or urgent-care need with a different service.
        // The contract prices and covers the service on the provider's claim.
        let claim = CareNeed { service: offer.service, ..need.clone() };
        self.adjudicate_impl(ctx, people, ents, &claim, offer, booking)
    }

    fn collect_patient_share(&mut self, ctx: &mut Ctx, people: &mut People, ents: &mut Enterprises, person: PersonId, amount: Money) -> Collection {
        self.collect_at_facility(ctx, people, ents, person, amount, true)
    }

    fn end_month(&mut self, ctx: &mut Ctx, people: &mut People, ents: &mut Enterprises) {
        self.end_month_impl(ctx, people, ents);
        // Which products are not health insurance, for the survey-definition coverage measures.
        people.non_insurance.clear();
        people.non_insurance.extend(self.products.iter().map(|p| p.segment != crate::product::Segment::Public && (p.kind == crate::product::ProductKind::Sharing || !crate::product::pays_bills(p.kind))));
    }
}

/// Household FPL band of the learned bill-payment shares: <100%, 100-138, 138-200, 200-300, 300-400, 400%+.
pub(crate) fn fpl_band6(ratio: f64) -> usize {
    [1.0, 1.38, 2.0, 3.0, 4.0].iter().position(|t| ratio < *t).unwrap_or(5)
}
