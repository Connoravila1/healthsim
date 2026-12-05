//! Mutable state: per-person coverage columns, enterprise role state, government budget, ledger.

use crate::params_gen::CovParams;
use hs_core::employer::Employer;
use hs_core::enterprise::{FeeBasis, PoolKind, PoolRules};
use hs_core::ids::{EmployerId, EnterpriseId, PersonId, ProductId};
use hs_core::units::{Money, Month};
use smallvec::SmallVec;

/// How a person's primary coverage was obtained.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Source {
    /// No coverage.
    #[default]
    None,
    /// Through the person's own employer.
    Employer(EmployerId),
    /// Bought individually (marketplace or direct).
    Individual,
    /// COBRA continuation from this former employer.
    Cobra(EmployerId),
    /// A public program (enrolled directly).
    Public,
    /// On another person's policy.
    Dependent(PersonId),
}

impl Source {
    /// The employer behind the coverage (own employer or COBRA former employer).
    pub fn employer_id(self) -> Option<EmployerId> {
        match self {
            Source::Employer(e) | Source::Cobra(e) => Some(e),
            _ => None,
        }
    }
}

/// Share of household wealth held in equities in the erosion index (the rest follows house prices).
pub const EQUITY_BETA: f64 = 0.5;

/// Monthly money of a primary holder's policy, in cents.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PremFlow {
    /// The policy the flow belongs to.
    pub product: Option<ProductId>,
    /// Gross premium to the risk bearer or program.
    pub gross: Money,
    /// Paid by the person.
    pub person: Money,
    /// Paid by an employer.
    pub employer: Money,
    /// Paid by the government (premium tax credit, mandate subsidy).
    pub subsidy: Money,
    /// Covered lives on the policy (family size).
    pub lives: u8,
}

/// Plan-year accumulators of one person on one product.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Accum {
    /// Product.
    pub product: ProductId,
    /// Plan year (simulation year) the amounts belong to.
    pub year: u32,
    /// Allowed amounts counted toward the deductible.
    pub ded: Money,
    /// Member out-of-pocket cost counted toward the maximum.
    pub oop: Money,
    /// Parallel accumulators for the unreduced silver contract.
    pub standard_ded: Money,
    pub standard_oop: Money,
}

/// Entity whose payments count toward a per-person annual attachment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClaimPayer {
    /// Commercial carrier buying reinsurance.
    Carrier(EnterpriseId),
    /// Employer buying stop-loss cover for a self-funded plan.
    Employer(EmployerId),
}

/// The first historical unwinding review of a continuously enrolled member.
#[derive(Clone, Copy, Debug)]
pub struct UnwindCase {
    pub state: &'static str,
    pub review: Month,
    pub notice: Option<RenewalNotice>,
}

#[derive(Clone, Copy, Debug)]
pub enum RenewalNotice {
    Ineligible(Month),
    Paperwork(Month),
}

/// One column per person-level fact this crate keeps (indexed by `PersonId`).
#[derive(Clone, Debug, Default)]
pub struct PersonCols {
    /// Employer seen last month (to detect separations).
    pub prev_employer: Vec<Option<EmployerId>>,
    /// Source of primary coverage.
    pub source: Vec<Source>,
    /// Premium flow of the policy this person holds as primary.
    pub prem: Vec<PremFlow>,
    /// Cost-sharing reduction actuarial-value target in percent (0 = none).
    pub csr: Vec<u8>,
    /// Accumulators.
    pub accum: Vec<SmallVec<[Accum; 2]>>,
    /// Restricted account (health-status payouts and backstop funds), cents.
    pub status_acct: Vec<Money>,
    /// Risk class last seen by a health-status contract.
    pub class_seen: Vec<u8>,
    /// Risk class when the person joined a ministry or limited plan.
    pub joined_class: Vec<u8>,
    /// Advisor used this year.
    pub advisor: Vec<Option<EnterpriseId>>,
    /// Month disability first reached the Medicare threshold.
    pub disability_since: Vec<Option<Month>>,
    /// Month dialysis was first seen.
    pub esrd_since: Vec<Option<Month>>,
    /// In the disability state since before the run began (the waiting periods are already served).
    pub disability_long: Vec<bool>,
    /// Receives SSI this month.
    pub ssi: Vec<bool>,
    /// Most recent month in which the person was pregnant and held Medicaid.
    pub medicaid_pregnant_month: Vec<Option<Month>>,
    pub unwind_case: Vec<Option<UnwindCase>>,
    /// Spring 2023 Oregon approval awaiting the July continuous-eligibility rollout.
    pub oregon_spring_approval: Vec<Option<Month>>,
    /// End-exclusive month and issuing state of a state continuous-eligibility period.
    pub waiver_protection: Vec<Option<(Month, &'static str)>>,
    /// Dental benefit paid so far in a plan year by a private dental benefit: `(year, dollars)`.
    pub dental_paid: Vec<(u16, f32)>,
    /// No new credit before this month.
    pub credit_barred_until: Vec<Month>,
    /// Months the oldest medical debt has been outstanding.
    pub debt_age: Vec<u8>,
    /// A special enrollment period is open until this month.
    pub sep_until: Vec<Month>,
    /// Consecutive months without coverage.
    pub uninsured_months: Vec<u16>,
    /// Year of the last crowdfunding appeal.
    pub cf_year: Vec<u32>,
    /// Cash owed to the person (indemnity payouts) waiting to be credited, cents.
    pub cash_pending: Vec<Money>,
    /// Consumer time cost waiting to be reported, cents.
    pub time_pending: Vec<Money>,
    /// Death benefit or disability policy held (for monthly triggers).
    pub trigger_policy: Vec<Option<ProductId>>,
    /// Whether a once-only trigger has already paid.
    pub trigger_paid: Vec<bool>,
    /// This year’s claims paid by each reinsured carrier or self-funded employer.
    pub claims_py: Vec<SmallVec<[(ClaimPayer, Money); 1]>>,
    /// Plan year of `claims_py`.
    pub claims_py_year: Vec<u32>,
    /// Is the person on the debtors list.
    pub in_debt_list: Vec<bool>,
    /// Months of continuous coverage on a short-term plan.
    pub short_term_months: Vec<u8>,
    /// Add-on products held by a primary, with annual premium (cents).
    pub addons: Vec<SmallVec<[(ProductId, Money); 2]>>,
    /// Backstop account balance (cents).
    pub backstop_acct: Vec<Money>,
    /// Episode (plus one) for which indemnity already paid.
    pub indem_episode: Vec<u64>,
    /// Month and amount of health bills paid out of current income so far in that month (cents), per responsible person.
    pub cons_used: Vec<(u32, Money)>,
    /// Month of the person's most recent long-term-care need.
    pub ltc_last: Vec<Option<Month>>,
    /// Medicaid patient liability (income toward the cost of care) assessed on claims and not yet collected, cents.
    pub ltc_liab: Vec<Money>,
    /// Month and amount of liability assessed so far in that month (cents).
    pub ltc_month: Vec<(u32, Money)>,
    /// Whether the person has made a Medicare supplement, Advantage and drug-plan decision.
    pub senior_decided: Vec<bool>,
}

impl PersonCols {
    /// Grow every column to `n` people.
    pub fn ensure(&mut self, n: usize) {
        macro_rules! grow {
            ($($c:ident),*) => { $( if self.$c.len() < n { self.$c.resize_with(n, Default::default); } )* };
        }
        grow!(
            prev_employer, source, prem, csr, accum, status_acct, class_seen, joined_class, advisor, disability_since,
            esrd_since, disability_long, ssi, medicaid_pregnant_month, unwind_case, oregon_spring_approval, waiver_protection, dental_paid, debt_age, uninsured_months, cf_year, cash_pending, time_pending, trigger_policy,
            trigger_paid, claims_py, claims_py_year, in_debt_list, short_term_months, backstop_acct, indem_episode, addons, cons_used,
            ltc_last, ltc_liab, ltc_month, senior_decided
        );
        if self.credit_barred_until.len() < n {
            self.credit_barred_until.resize(n, Month::ZERO);
        }
        if self.sep_until.len() < n {
            self.sep_until.resize(n, Month::ZERO);
        }
    }

    /// Increment the payer's own claims and return the newly covered portion above attachment.
    pub fn claim_excess(&mut self, person: PersonId, payer: ClaimPayer, year: u32, pay: Money, attachment: Money) -> Money {
        if pay <= Money::ZERO {
            return Money::ZERO;
        }
        let i = person.idx();
        let totals = &mut self.claims_py[i];
        if self.claims_py_year[i] != year {
            totals.clear();
            self.claims_py_year[i] = year;
        }
        let index = totals.iter().position(|(id, _)| *id == payer).unwrap_or_else(|| {
            totals.push((payer, Money::ZERO));
            totals.len() - 1
        });
        let total = &mut totals[index].1;
        let remaining = (attachment - *total).non_negative();
        *total += pay;
        (pay - remaining).non_negative()
    }

    /// The accumulator of `(person, product)` for `year`, reset if from an older year.
    pub fn accum_mut(&mut self, person: PersonId, product: ProductId, year: u32) -> &mut Accum {
        let v = &mut self.accum[person.idx()];
        let pos = v.iter().position(|a| a.product == product);
        let i = match pos {
            Some(i) => i,
            None => {
                v.push(Accum { product, year, ded: Money::ZERO, oop: Money::ZERO, standard_ded: Money::ZERO, standard_oop: Money::ZERO });
                v.len() - 1
            }
        };
        let a = &mut v[i];
        if a.year != year {
            *a = Accum { product, year, ded: Money::ZERO, oop: Money::ZERO, standard_ded: Money::ZERO, standard_oop: Money::ZERO };
        }
        a
    }

    /// Read an accumulator without creating one (zero if absent or stale).
    pub fn accum_of(&self, person: PersonId, product: ProductId, year: u32) -> (Money, Money) {
        self.accum[person.idx()]
            .iter()
            .find(|a| a.product == product && a.year == year)
            .map_or((Money::ZERO, Money::ZERO), |a| (a.ded, a.oop))
    }
}

/// A Medicare Advantage plan's yearly bid and what Medicare pays for it.
#[derive(Clone, Copy, Debug)]
pub struct MaPlan {
    /// The plan's product.
    pub product: ProductId,
    /// The bearer that runs it.
    pub bearer: EnterpriseId,
    /// Bid: the plan's yearly cost of covering an average enrollee, with administration and margin (dollars).
    pub bid: f64,
    /// Rebate returned to members as extra benefits (dollars per member-year).
    pub rebate: f64,
    /// Premium members pay when the bid exceeds the benchmark (dollars per year).
    pub premium: f64,
    /// Mean expected cost of the plan's enrollees at the last annual step (dollars), the base of the risk adjustment.
    pub mean_cost: f64,
}

/// Role state of a risk bearer (insurer, reinsurer, ASO/TPA carrier).
#[derive(Clone, Debug)]
pub struct Bearer {
    /// The enterprise.
    pub id: EnterpriseId,
    /// Products it currently runs.
    pub products: SmallVec<[ProductId; 8]>,
    /// Premium received this year (cents).
    pub premium_ytd: Money,
    /// Net risk adjustment received this year (signed cents).
    pub risk_transfer_ytd: Money,
    /// Treasury payments for reduced member cost sharing.
    pub csr_received_ytd: Money,
    /// Claims paid this year (cents).
    pub claims_ytd: Money,
    /// Administrative cost this year (cents).
    pub admin_ytd: Money,
    /// Investment income this year (cents).
    pub invest_ytd: Money,
    /// Premium paid to the reinsurer this year (cents).
    pub reins_paid_ytd: Money,
    /// Recoveries from the reinsurer this year (cents).
    pub reins_recovered_ytd: Money,
    /// Times caught denying valid claims this year.
    pub caught: u8,
    /// Claims paid this year (count).
    pub claims_n: u32,
    /// Profit last year (cents).
    pub last_profit: Money,
    /// Premium last year (cents).
    pub last_premium: Money,
    /// Reinsurer, if it buys reinsurance.
    pub reinsurer: Option<EnterpriseId>,
    /// Year of the last product search.
    pub last_search: Option<u32>,
    /// Rebates owed under the MLR rule, paid at the next annual step (cents).
    pub rebate_due: Money,
    /// Overhead the premiums of the month pay for (administration and commission loads), cents.
    pub overhead_target_m: Money,
    /// Claim-processing cost booked this month, cents.
    pub claim_admin_m: Money,
}

impl Bearer {
    /// A new bearer with no products.
    pub fn new(id: EnterpriseId) -> Bearer {
        Bearer {
            id,
            products: SmallVec::new(),
            premium_ytd: Money::ZERO,
            risk_transfer_ytd: Money::ZERO,
            csr_received_ytd: Money::ZERO,
            claims_ytd: Money::ZERO,
            admin_ytd: Money::ZERO,
            invest_ytd: Money::ZERO,
            reins_paid_ytd: Money::ZERO,
            reins_recovered_ytd: Money::ZERO,
            caught: 0,
            claims_n: 0,
            last_profit: Money::ZERO,
            last_premium: Money::ZERO,
            reinsurer: None,
            last_search: None,
            rebate_due: Money::ZERO,
            overhead_target_m: Money::ZERO,
            claim_admin_m: Money::ZERO,
        }
    }
}

/// Role state of a pool (charity, mutual aid, sharing ministry).
#[derive(Clone, Debug)]
pub struct Pool {
    /// The enterprise.
    pub id: EnterpriseId,
    /// Kind.
    pub kind: PoolKind,
    /// Rules.
    pub rules: PoolRules,
    /// Members (ministries).
    pub members: u32,
    /// Granted this year (cents).
    pub paid_ytd: Money,
    /// Requests this year.
    pub requests_ytd: u32,
    /// Requests denied this year.
    pub denied_ytd: u32,
    /// Donations and dues received this year.
    pub inflow_ytd: Money,
    /// Product id representing membership (ministries only).
    pub product: Option<ProductId>,
}

/// Role state of an advisor.
#[derive(Clone, Debug)]
pub struct Advisor {
    /// The enterprise.
    pub id: EnterpriseId,
    /// Pay basis.
    pub fee_basis: FeeBasis,
    /// Clients this year.
    pub clients_ytd: u32,
    /// Revenue this year (cents).
    pub revenue_ytd: Money,
}

/// Role state of a lender.
#[derive(Clone, Debug)]
pub struct Lender {
    /// The enterprise.
    pub id: EnterpriseId,
    /// Loans outstanding (face, cents).
    pub outstanding: Money,
    /// Lent this year (cents).
    pub lent_ytd: Money,
    /// Written off this year (cents).
    pub losses_ytd: Money,
}

/// Plan on an employer's menu with its priced rates this year (dollars per covered life per year).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlanRate {
    /// Product.
    pub product: ProductId,
    /// Gross annual premium of the average covered life (dollars).
    pub per_life: f64,
    /// Annual specific stop-loss premium for one covered life on this plan.
    pub stop_loss: f64,
}

/// Employer plus this crate's state about it.
#[derive(Clone, Debug)]
pub struct EmployerRec {
    /// The employer (the part visible to other crates and deciders).
    pub e: Employer,
    /// Region index of its main location.
    pub region: usize,
    /// Rates of the menu plans.
    pub rates: SmallVec<[PlanRate; 4]>,
    /// Claims paid by the employer this plan year (self-funded; cents).
    pub claims_ytd: Money,
    /// Claims last plan year (cents).
    pub claims_last: Money,
    /// Claims allowance in collected self-funded quotes after administration and stop-loss fees.
    pub retained_budget_ytd: Money,
    /// Covered person-months backing that allowance.
    pub funded_member_months: u64,
    /// Adjustment to the prospective retained claims component from the last plan year.
    pub retained_cost_factor: f64,
    /// Enrolled workers now.
    pub enrolled: u32,
    /// Total benefit cost per enrollee last year (dollars), for pass-through.
    pub cost_per_enrollee_last: f64,
    /// Wage adjustment applied last year (fraction).
    pub wage_adj_last: f32,
    /// Pass-through estimate this employer has learned.
    pub pass_estimate: f32,
    /// Group risk factor used in pricing (1.0 = average).
    pub risk_factor: f64,
    /// Mean age rating factor of the sampled workforce relative to working-age lives.
    pub workforce_age_factor: f64,
    /// Stop-loss attachment for self-funded plans (cents).
    pub attachment: Money,
    /// Months since the plan was started or last changed.
    pub plan_age_months: u32,
    /// Offered coverage in the previous year.
    pub offered_last: bool,
}

impl EmployerRec {
    /// Update the expected retained cost from a completed year's funded exposure.
    /// Small simulated groups borrow more of the model's expected cost.
    pub(crate) fn close_claims(&mut self, full_member_years: f64, max_rate_change: f64) {
        let exposure = self.funded_member_months as f64 / 12.0;
        self.retained_cost_factor = if exposure > 0.0 && self.retained_budget_ytd > Money::ZERO {
            let credibility = (exposure / full_member_years.max(1.0)).sqrt().min(1.0);
            let indicated = self.retained_cost_factor * self.claims_ytd.dollars() / self.retained_budget_ytd.dollars();
            let target = 1.0 + credibility * (indicated - 1.0);
            target.clamp(self.retained_cost_factor * (1.0 - max_rate_change),
                self.retained_cost_factor * (1.0 + max_rate_change)).clamp(0.5, 2.5)
        } else {
            1.0
        };
        self.claims_last = self.claims_ytd;
        self.claims_ytd = Money::ZERO;
        self.retained_budget_ytd = Money::ZERO;
        self.funded_member_months = 0;
    }
}

/// Government accounts for the current month and year.
#[derive(Clone, Copy, Debug, Default)]
pub struct Gov {
    /// Program claims paid this month (cents).
    pub claims_month: Money,
    /// Program administration this month (cents).
    pub admin_month: Money,
    /// Premium subsidies paid this month (cents).
    pub subsidy_month: Money,
    /// Public operating grants paid to providers this month, outside claim settlements.
    pub provider_support_month: Money,
    /// Program premiums received this month (cents).
    pub premium_rev_month: Money,
    /// Backstop deposits this month (cents).
    pub deposit_month: Money,
    /// Fines collected this month (cents).
    pub fines_month: Money,
    /// SSI cash paid this month (cents); a cash transfer, not health spending.
    pub ssi_month: Money,
    /// Cumulative borrowing (cents).
    pub debt: Money,
    /// Spending this year (cents).
    pub spend_ytd: Money,
    /// Taxes this year (cents).
    pub taxes_ytd: Money,
}

impl Gov {
    /// Gross health outlays before premium and fine receipts.
    pub fn health_outlays(&self) -> Money {
        self.claims_month + self.admin_month + self.subsidy_month + self.deposit_month + self.provider_support_month
    }
}

/// Medical Marketplace policies that completed premium collection in the current month.
#[derive(Clone, Copy, Debug, Default)]
pub struct PaidExchange {
    /// Covered people, including zero-credit policies and catastrophic medical plans.
    pub lives: u64,
    /// Covered people on a policy receiving a positive advance credit.
    pub assisted_lives: u64,
    /// Gross premiums received, inclusive of credits.
    pub gross: Money,
    /// Government premium credits received by the insurers.
    pub credits: Money,
}

/// Cumulative money flows, for conservation checks and diagnostics. All in cents.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Ledger {
    /// Premiums received by risk bearers, pools and programs.
    pub premiums_received: Money,
    /// Of which paid by households.
    pub premiums_from_households: Money,
    /// Of which paid by employers.
    pub premiums_from_employers: Money,
    /// Of which paid by governments (subsidies).
    pub premiums_from_government: Money,
    /// Treasury reimbursement of member cost-sharing reductions, separate from premiums.
    pub csr_reimbursements: Money,
    /// Claims paid by private bearers and pools.
    pub private_claims: Money,
    /// Claims paid by public programs.
    pub public_claims: Money,
    /// Cash paid to members (indemnity, lump sums, death benefits).
    pub member_cash: Money,
    /// Premium rebates paid.
    pub rebates: Money,
    /// Household payments to providers and others at collection (paid from liquid assets).
    pub patient_paid: Money,
    /// Charity grants.
    pub charity: Money,
    /// Crowdfunding applied to bills (net of platform fees).
    pub crowdfunded: Money,
    /// Hospital financial assistance (written off by providers).
    pub fap: Money,
    /// Financed on credit (paid to providers by lenders).
    pub financed: Money,
    /// Provider bad debt.
    pub uncollected: Money,
    /// Taxes collected from households.
    pub taxes: Money,
    /// Debt discharged in bankruptcy (face).
    pub discharged: Money,
    /// Fines and fraud restitution.
    pub fines: Money,
    /// Gifts and other money entering from outside the modelled population.
    pub external_in: Money,
    /// Crowdfunding platform fees.
    pub platform_fees: Money,
    /// Debt repaid from household cash.
    pub debt_repaid: Money,
    /// Fees paid by households to fee-only advisors.
    pub fees_to_advisors: Money,
    /// Money leaving the modelled economy (broker overhead, platform and donor flows out).
    pub external_out: Money,
}

/// What the delivery crate last told us.
#[derive(Clone, Debug, Default)]
pub struct Snap {
    /// Premium price index by region (1.0 = reference).
    pub price_rel: Vec<f64>,
    /// Typical private unit price by `region * ServiceLine::COUNT + service` (cents); zero when unknown.
    pub private_unit: Vec<Money>,
    /// Utilization by `region * ServiceLine::COUNT + service`.
    pub util: Vec<f32>,
}

/// Seed values copied out of the parameter struct for the hot paths.
#[derive(Clone, Debug)]
pub struct HotParams {
    /// Time value per hour (cents).
    pub time_value: Money,
}

impl HotParams {
    /// Resolve from parameters.
    pub fn new(p: &CovParams) -> HotParams {
        HotParams { time_value: Money::from_dollars(p.adj_time_value) }
    }
}
