//! Role state of one provider (keyed by its enterprise id): capacity by
//! service line, prices and contracts, quality and reputation, books.

use crate::types::{Ownership, ProviderType, SystemId, PROGRAM_COUNT};
use hs_core::care::ServiceLine;
use hs_core::ids::{EnterpriseId, RegionId};
use hs_core::units::{Money, Month};
use hs_market_api::PayerKey;
use smallvec::SmallVec;
use std::collections::BTreeMap;

const N: usize = ServiceLine::COUNT;

/// Capacity, queue and prices for one service line at one provider.
#[derive(Clone, Debug)]
pub struct ServiceState {
    /// The provider delivers this line.
    pub offered: bool,
    /// Physical capacity (beds, OR hours, rooms) in resource units per month.
    pub phys_cap: f32,
    /// Remaining capacity from an incumbent plant with opening expense records.
    pub(crate) opening_capacity: f32,
    /// Effective capacity this month after staffing, surge and suspension.
    pub cap: f32,
    /// Units booked this month.
    pub used: f32,
    /// Units still waiting from earlier months.
    pub backlog: f32,
    /// Trailing load over capacity (can exceed 1).
    pub util: f32,
    /// List price (chargemaster) per unit.
    pub chargemaster: Money,
    /// Self-pay price per unit.
    pub cash_price: Money,
    /// Average cost per unit at target utilisation (USD).
    pub ac: f64,
    /// Marginal (non-labour) cost per unit (USD).
    pub mc: f64,
    /// Units delivered this year.
    pub year_units: f32,
    /// Patients holding a standing slot (chair, bed, cycle): person to (last month served, monthly units).
    pub standing: std::collections::BTreeMap<u32, (u32, f32)>,
    /// Monthly units of the standing patients.
    pub standing_units: f32,
    /// Units served to standing patients so far this month.
    pub standing_used: f32,
}

impl ServiceState {
    /// Retire the same fraction of old and newly installed capacity.
    pub(crate) fn retire_capacity(&mut self, remaining: f32) {
        debug_assert!(remaining >= 0.0 && remaining <= self.phys_cap);
        self.opening_capacity = if self.phys_cap > 0.0 {
            (self.opening_capacity * (remaining / self.phys_cap)).min(remaining)
        } else { 0.0 };
        self.phys_cap = remaining;
    }
}

impl Default for ServiceState {
    fn default() -> Self {
        ServiceState {
            offered: false,
            phys_cap: 0.0,
            opening_capacity: 0.0,
            cap: 0.0,
            used: 0.0,
            backlog: 0.0,
            util: 0.0,
            chargemaster: Money::ZERO,
            cash_price: Money::ZERO,
            ac: 0.0,
            mc: 0.0,
            year_units: 0.0,
            standing: Default::default(),
            standing_units: 0.0,
            standing_used: 0.0,
        }
    }
}

/// A payer contract.
#[derive(Clone, Debug)]
pub struct Contract {
    /// Agreed (the provider is in network); `false` after a failed negotiation.
    pub in_network: bool,
    /// Negotiated unit prices before price rules.
    pub raw: [Money; N],
    /// Unit prices in force after price rules (single price, rate setting, site neutral, reference pricing).
    pub eff: [Money; N],
}

/// Money flows of the current year (reset each annual round).
#[derive(Clone, Debug, Default)]
pub struct Books {
    /// Cash received from patients, payers and charity.
    pub revenue: Money,
    /// Of which from public programs.
    pub revenue_public: Money,
    /// Clinician and support labour.
    pub labor: Money,
    /// Supplies and drugs.
    pub nonlabor: Money,
    /// Depreciation, maintenance, occupancy.
    pub capital: Money,
    /// Interest on debt.
    pub interest: Money,
    /// Billing and collections overhead.
    pub admin: Money,
    /// Payer contracting overhead.
    pub contracting: Money,
    /// Billed but never collected.
    pub bad_debt: Money,
    /// Charity care given (discounts at the door and write-offs).
    pub charity: Money,
    /// Charges at full established rates before contractual adjustments and charity.
    pub gross_charges: Money,
    /// Delivered inpatient medical, surgical, maternity and neonatal episodes.
    pub admissions: u64,
    /// Units delivered.
    pub units: f64,
    /// Units delivered to publicly insured patients.
    pub public_units: f64,
    /// Government support received.
    pub subsidy: Money,
    /// Profit paid out to owners.
    pub dividends: Money,
}

impl Books {
    /// All operating costs.
    pub fn costs(&self) -> Money {
        self.labor + self.nonlabor + self.capital + self.interest + self.admin + self.contracting
    }
    /// Revenue plus subsidy minus costs.
    pub fn profit(&self) -> Money {
        self.revenue + self.subsidy - self.costs()
    }
}

/// Role state of a delivering enterprise.
#[derive(Clone, Debug)]
pub struct Provider {
    /// The enterprise.
    pub id: EnterpriseId,
    /// State facility number for an operator present in a historical opening roster.
    pub opening_facility: Option<u32>,
    /// Still operating.
    pub active: bool,
    /// Kind of provider.
    pub ptype: ProviderType,
    /// Ownership.
    pub ownership: Ownership,
    /// Home region.
    pub home: RegionId,
    /// Owning system, if any.
    pub system: Option<SystemId>,
    /// Relative size within its type (lognormal draw).
    pub size: f32,
    /// Per service line.
    pub services: Vec<ServiceState>,
    /// Contracts with private payers.
    pub contracts: BTreeMap<PayerKey, Contract>,
    /// Provisional unit price for a payer with no contract yet, per service.
    pub default_rate: [Money; N],
    /// Public program prices per program and service, after rules (`Money::ZERO` = none).
    pub public_rate: [[Money; N]; PROGRAM_COUNT],
    /// Participation in each public program.
    pub participates: [bool; PROGRAM_COUNT],
    /// Latent quality `0..=1` (mirrors the enterprise; this copy is authoritative during a month).
    pub latent_quality: f32,
    /// Reputation (posterior mean of ratings).
    pub reputation: f32,
    /// Number of ratings behind it.
    pub ratings_count: f32,
    /// Sum of ratings (including the prior).
    pub rating_sum: f32,
    /// Complication warranty offered, days.
    pub warranty_days: u16,
    /// Posts prices by choice.
    pub posts_prices: bool,
    /// Stable idiosyncratic taste for taking public patients (Medicare-type, Medicaid), uniform `0..1`.
    pub taste: [f32; 2],
    /// Treats uninsured emergencies without a legal duty.
    pub treats_emergent_voluntarily: bool,
    /// The starting principal was observed in a hospital financial return.
    pub(crate) filed_debt: bool,
    /// Debt outstanding.
    pub debt: Money,
    /// Cash flows not yet applied to the enterprise's capital.
    pub pending: Money,
    /// Grant received for operating this month, separate from patient receipts.
    pub operating_support_month: Money,
    /// Lifetime cash received (for audits).
    pub ledger_in: Money,
    /// Lifetime cash paid out (for audits).
    pub ledger_out: Money,
    /// Desired clinician FTE by category (sim scale).
    pub fte_demand: [f64; 5],
    /// Clinical and support labour cost per month at full staffing (USD).
    pub labor_month: f64,
    /// Capital cost per month (USD).
    pub capital_month: f64,
    /// Operating expense of recorded opening capacity relative to replacement capacity.
    pub(crate) opening_plant_factor: f64,
    /// Capital stock value (USD).
    pub assets: f64,
    /// Unit cost multiplier (mergers lower it).
    pub cost_factor: f32,
    /// Cost level implied by the administered public prices (set each year from the market's benchmark prices).
    pub cost_anchor: f32,
    /// Extra price demanded by PE owners.
    pub price_bump: f32,
    /// Units of the current month by payer key.
    pub month_mix: SmallVec<[(PayerKey, f32); 4]>,
    /// Trailing payer mix (unit shares).
    pub mix: BTreeMap<PayerKey, f32>,
    /// Charity budget for the current month (cost basis, USD cents).
    pub charity_budget: Money,
    /// Charity used this month.
    pub charity_used: Money,
    /// Consecutive insolvent months.
    pub insolvent_months: u8,
    /// Already taken over once after insolvency (an acquirer does not rescue it twice).
    pub rescued: bool,
    /// Consecutive years with a loss.
    pub loss_years: u8,
    /// Month the provider started.
    pub started: Month,
    /// Mean distance to a patient in the home region (km).
    pub km: f32,
    /// Quality spending this year as a share of revenue.
    pub quality_spend: f32,
    /// Real facilities (or practices) this agent stands for, so that counts, closures and shares scale to the real market at any sample size.
    pub represents: f32,
    /// Books this year.
    pub books: Books,
    /// Books last year (for decisions).
    pub last_books: Books,
    /// Ratings added this month (sum, count).
    pub month_ratings: (f32, f32),
}

impl Provider {
    /// A named hospital represents one facility. Synthetic providers can represent several.
    pub(crate) fn facility_scale(&self, region: &crate::RegionState) -> f64 {
        if self.opening_facility.is_some() { region.ratio } else { region.abs_scale }
    }

    /// Fresh provider with empty books.
    pub fn new(id: EnterpriseId, ptype: ProviderType, ownership: Ownership, home: RegionId, started: Month) -> Provider {
        Provider {
            opening_facility: None,
            id,
            active: true,
            ptype,
            ownership,
            home,
            system: None,
            size: 1.0,
            services: vec![ServiceState::default(); N],
            contracts: BTreeMap::new(),
            default_rate: [Money::ZERO; N],
            public_rate: [[Money::ZERO; N]; PROGRAM_COUNT],
            participates: [false; PROGRAM_COUNT],
            latent_quality: 0.5,
            reputation: 0.5,
            ratings_count: 0.0,
            rating_sum: 0.0,
            warranty_days: 0,
            posts_prices: false,
            taste: [0.5; 2],
            treats_emergent_voluntarily: false,
            filed_debt: false,
            debt: Money::ZERO,
            pending: Money::ZERO,
            ledger_in: Money::ZERO,
            operating_support_month: Money::ZERO,
            ledger_out: Money::ZERO,
            fte_demand: [0.0; 5],
            labor_month: 0.0,
            capital_month: 0.0,
            opening_plant_factor: 1.0,
            assets: 0.0,
            cost_factor: 1.0,
            cost_anchor: 1.0,
            price_bump: 0.0,
            month_mix: SmallVec::new(),
            mix: BTreeMap::new(),
            charity_budget: Money::ZERO,
            charity_used: Money::ZERO,
            insolvent_months: 0,
            rescued: false,
            loss_years: 0,
            started,
            km: 10.0,
            quality_spend: 0.0,
            represents: 1.0,
            books: Books::default(),
            last_books: Books::default(),
            month_ratings: (0.0, 0.0),
        }
    }

    /// Does the provider deliver this line?
    #[inline]
    pub fn offers(&self, s: ServiceLine) -> bool {
        self.services[s.index()].offered
    }

    /// Total physical capacity over all lines (units per month).
    pub fn total_phys_cap(&self) -> f32 {
        self.services.iter().filter(|s| s.offered).map(|s| s.phys_cap).sum()
    }

    /// Record an inflow of cash.
    #[inline]
    pub fn receive(&mut self, m: Money) {
        self.pending += m;
        self.ledger_in += m;
    }

    /// Record a payment out (costs, payouts).
    #[inline]
    pub fn pay(&mut self, m: Money) {
        self.pending -= m;
        self.ledger_out += m;
    }

    /// Pay down principal from an asset sale. Any surplus stays available to the operator.
    pub(crate) fn settle_asset_sale(&mut self, proceeds: Money) {
        let repayment = proceeds.min(self.debt);
        self.receive(proceeds);
        self.pay(repayment);
        self.debt -= repayment;
    }

    /// Add `units` to this month's payer-mix tally.
    pub fn note_mix(&mut self, payer: PayerKey, units: f32) {
        if let Some(e) = self.month_mix.iter_mut().find(|(k, _)| *k == payer) {
            e.1 += units;
        } else {
            self.month_mix.push((payer, units));
        }
    }

    /// Effective number of payers: inverse Herfindahl index of the trailing unit mix (at least 1).
    pub fn effective_payers(&self) -> f64 {
        let total: f64 = self.mix.values().map(|v| *v as f64).sum();
        if total <= 1e-9 {
            return 1.0;
        }
        let hhi: f64 = self.mix.values().map(|v| (*v as f64 / total).powi(2)).sum();
        (1.0 / hhi.max(1e-6)).max(1.0)
    }

    /// Share of trailing units that are publicly insured; `None` with no history.
    pub fn public_share(&self) -> Option<f64> {
        let total: f64 = self.mix.values().map(|v| *v as f64).sum();
        if total <= 1e-9 {
            return None;
        }
        let public: f64 = self.mix.iter().filter(|(k, _)| matches!(k, PayerKey::Public(_))).map(|(_, v)| *v as f64).sum();
        Some(public / total)
    }

    /// Share of trailing units paid for by the patient alone.
    pub fn selfpay_share(&self) -> f64 {
        let total: f64 = self.mix.values().map(|v| *v as f64).sum();
        if total <= 1e-9 {
            return 0.0;
        }
        self.mix.get(&PayerKey::Cash).map_or(0.0, |v| *v as f64 / total)
    }
}
