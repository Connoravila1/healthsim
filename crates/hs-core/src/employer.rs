//! Employers and employer-sponsored insurance (ESI), in detail.
//!
//! This module is **data and views**; behaviour (who offers what, take-up,
//! pass-through to wages, job lock) lives in the market crate. An [`Employer`]
//! is an *actor* that employs people and decides on benefits; it may or may not
//! also be an [`Enterprise`](crate::enterprise::Enterprise) (an employer that also
//! has the `Employ` capability is the same business seen from the benefits side).
//! Carriers, TPAs, PBMs, stop-loss insurers and brokers are enterprises referenced
//! by [`EnterpriseId`].
//!
//! Workers' side of ESI is in [`People`](crate::people::People)
//! (`wage_annual`, `offered_esi`, `esi_takeup`, `cobra_until`, `job_lock_months`, ...).
//!
//! Data sources to fill the parameters (see `params/README.md`): Census SUSB
//! (firm size by industry), KFF Employer Health Benefits Survey, MEPS-Insurance
//! Component, BLS National Compensation Survey.

use crate::ids::{EmployerId, EnterpriseId, ProductId, RegionId};
use crate::metrics::AgeBand;
use crate::units::Money;
use serde::{Deserialize, Serialize};
use smallvec::SmallVec;

/// Employer size by headcount.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SizeBand {
    /// Fewer than 10 employees.
    Micro,
    /// 10 to 49.
    Small,
    /// 50 to 199.
    Mid,
    /// 200 to 999.
    Large,
    /// 1,000 or more.
    Jumbo,
}

impl SizeBand {
    /// All bands in size order (the order of per-size-band arrays).
    pub const ALL: [SizeBand; 5] = [SizeBand::Micro, SizeBand::Small, SizeBand::Mid, SizeBand::Large, SizeBand::Jumbo];
    /// Number of bands.
    pub const COUNT: usize = 5;
    /// The band for a headcount.
    pub const fn of(headcount: u32) -> SizeBand {
        match headcount {
            0..=9 => SizeBand::Micro,
            10..=49 => SizeBand::Small,
            50..=199 => SizeBand::Mid,
            200..=999 => SizeBand::Large,
            _ => SizeBand::Jumbo,
        }
    }
    /// Position in [`SizeBand::ALL`].
    #[inline]
    pub const fn index(self) -> usize {
        self as usize
    }
    /// Label such as `"50-199"`.
    pub const fn label(self) -> &'static str {
        match self {
            SizeBand::Micro => "<10",
            SizeBand::Small => "10-49",
            SizeBand::Mid => "50-199",
            SizeBand::Large => "200-999",
            SizeBand::Jumbo => "1000+",
        }
    }
}

/// NAICS-style sector index, `0..Industry::COUNT` (see [`Industry::label`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Industry(pub u8);

/// The 20 NAICS two-digit sector groups, in index order.
pub const NAICS_SECTORS: [&str; 20] = [
    "agriculture, forestry, fishing",
    "mining and extraction",
    "utilities",
    "construction",
    "manufacturing",
    "wholesale trade",
    "retail trade",
    "transportation and warehousing",
    "information",
    "finance and insurance",
    "real estate",
    "professional and technical services",
    "management of companies",
    "administrative and waste services",
    "educational services",
    "health care and social assistance",
    "arts, entertainment, recreation",
    "accommodation and food services",
    "other services",
    "public administration",
];

impl Industry {
    /// Number of sectors.
    pub const COUNT: u8 = 20;
    /// Sector name (`"unknown"` if out of range).
    pub fn label(self) -> &'static str {
        NAICS_SECTORS.get(self.0 as usize).copied().unwrap_or("unknown")
    }
}

/// Ownership sector.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Sector {
    /// For-profit private firm.
    Private,
    /// Government employer.
    Public,
    /// Nonprofit.
    Nonprofit,
}

/// Cached statistics of the workforce (refreshed by the market crate each period).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WorkforceStats {
    /// Employees.
    pub headcount: u32,
    /// Full-time employees (at or above the mandate's hours threshold).
    pub full_time: u32,
    /// Part-time employees.
    pub part_time: u32,
    /// Median annual wage (cents).
    pub median_wage: Money,
    /// Dispersion of wages: standard deviation of log wages.
    pub wage_dispersion: f32,
    /// Share of employees in each [`AgeBand`] (in `AgeBand::ALL` order; sums to 1).
    pub age_mix: [f32; 6],
    /// Mean health risk score of the workforce (1.0 = population average).
    pub mean_risk_score: f32,
}

impl Default for WorkforceStats {
    fn default() -> Self {
        WorkforceStats {
            headcount: 0,
            full_time: 0,
            part_time: 0,
            median_wage: Money::ZERO,
            wage_dispersion: 0.0,
            age_mix: [0.0; AgeBand::ALL.len()],
            mean_risk_score: 1.0,
        }
    }
}

/// How the employer funds health benefits.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Funding {
    /// Buys a group policy: the carrier bears the risk.
    FullyInsured {
        /// The carrier.
        carrier: EnterpriseId,
    },
    /// Pays claims itself, with optional service providers.
    SelfFunded {
        /// Third-party administrator.
        tpa: Option<EnterpriseId>,
        /// Pharmacy benefit manager.
        pbm: Option<EnterpriseId>,
        /// Stop-loss insurer covering claims above the attachment point.
        stop_loss: Option<EnterpriseId>,
        /// Per-person annual claims level above which stop-loss pays (cents).
        attachment_point: Money,
    },
    /// Individual coverage health reimbursement arrangement: a tax-free allowance toward individual plans.
    Ichra {
        /// Annual allowance per covered employee (cents).
        allowance: Money,
    },
    /// Contracts directly with providers, bypassing insurers.
    DirectContract {
        /// Contracted providers.
        providers: Vec<EnterpriseId>,
    },
    /// Offers no coverage.
    None,
}

impl Funding {
    /// `true` for `SelfFunded`.
    pub fn is_self_funded(&self) -> bool {
        matches!(self, Funding::SelfFunded { .. })
    }
    /// `true` unless `None`.
    pub fn offers_coverage(&self) -> bool {
        !matches!(self, Funding::None)
    }
}

/// Plan design family.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlanTier {
    /// High-deductible health plan (HSA-eligible).
    Hdhp,
    /// Preferred provider organisation.
    Ppo,
    /// Health maintenance organisation.
    Hmo,
    /// Exclusive provider organisation.
    Epo,
    /// Narrow network.
    NarrowNetwork,
    /// Reference-priced.
    ReferencePriced,
    /// Capitated.
    Capitated,
}

/// One plan on an employer's menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EmployerPlan {
    /// The product.
    pub product: ProductId,
    /// Design family.
    pub tier: PlanTier,
    /// Employer deposit into the worker's HSA per year (cents; 0 if none).
    pub hsa_contribution: Money,
}

/// A flat employer contribution that replaces the percentage shares.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FlatContribution {
    /// Annual employer amount for self-only coverage (cents).
    pub single: Money,
    /// Annual employer amount for family coverage (cents).
    pub family: Money,
}

/// How much of the premium the employer pays.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Contribution {
    /// Employer share of the self-only premium, `0..=1`.
    pub single_share: f32,
    /// Employer share of the family premium (the whole family premium, not only the dependents'), `0..=1`.
    pub family_share: f32,
    /// If set, these dollar amounts replace the shares.
    pub flat_amounts: Option<FlatContribution>,
}

impl Contribution {
    /// Employer's annual dollar contribution to a premium. `family` selects the family tier.
    pub fn employer_pays(&self, premium: Money, family: bool) -> Money {
        match (&self.flat_amounts, family) {
            (Some(f), false) => f.single.min(premium),
            (Some(f), true) => f.family.min(premium),
            (None, false) => premium.mul_f64(self.single_share.clamp(0.0, 1.0) as f64),
            (None, true) => premium.mul_f64(self.family_share.clamp(0.0, 1.0) as f64),
        }
    }
}

/// Who is eligible for the plan.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Eligibility {
    /// Minimum usual weekly hours to qualify.
    pub min_hours: u8,
    /// Part-time workers (below `min_hours` of full time) may still qualify.
    pub covers_part_time: bool,
    /// Spouses may be covered.
    pub covers_spouses: bool,
    /// Retirees may keep coverage.
    pub covers_retirees: bool,
}

/// How a broker is paid.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum BrokerComp {
    /// A percentage of premium (an incentive to prefer expensive plans).
    PercentOfPremium {
        /// Fraction of premium.
        pct: f32,
    },
    /// A fixed amount per covered employee per month (cents).
    PerEmployeePerMonth {
        /// Amount.
        amount: Money,
    },
    /// A flat annual fee (cents).
    FlatFee {
        /// Amount.
        amount: Money,
    },
}

/// The employer's broker and how it is paid.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct BrokerLink {
    /// The broker enterprise.
    pub broker: EnterpriseId,
    /// Compensation basis.
    pub comp: BrokerComp,
}

/// Employer finances (cents).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Financials {
    /// Annual revenue.
    pub revenue: Money,
    /// Annual payroll.
    pub payroll: Money,
    /// Health benefit cost so far this year.
    pub health_cost_ytd: Money,
    /// Profit as a fraction of revenue (may be negative).
    pub profit_margin: f32,
    /// Cash on hand.
    pub cash: Money,
}

/// Where the employer stands in its labour market.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct LaborMarketPosition {
    /// Open positions as a fraction of headcount.
    pub vacancy_rate: f32,
    /// Annual share of workers who quit.
    pub quit_rate: f32,
    /// Wage relative to the market for the same jobs (0.05 = 5% above).
    pub wage_premium_vs_market: f32,
    /// How much applicants weigh benefits relative to wages (0 = ignore, 1 = as much as pay).
    pub benefits_as_recruiting_weight: f32,
}

/// What the employer is trying to do: weights in its benefit decisions.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct EmployerObjectives {
    /// Weight on minimising cost.
    pub cost_weight: f32,
    /// Weight on retaining workers.
    pub retention_weight: f32,
    /// Weight on productivity (health, absence).
    pub productivity_weight: f32,
    /// Weight on workers' welfare for its own sake.
    pub worker_welfare_weight: f32,
    /// Aversion to legal and compliance risk (mandate penalties, nondiscrimination).
    pub compliance_risk_aversion: f32,
}

impl Default for EmployerObjectives {
    /// Equal weights (0.2 each): a neutral starting point; real values come from the population build.
    fn default() -> Self {
        EmployerObjectives {
            cost_weight: 0.2,
            retention_weight: 0.2,
            productivity_weight: 0.2,
            worker_welfare_weight: 0.2,
            compliance_risk_aversion: 0.2,
        }
    }
}

/// An employer.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Employer {
    /// Identifier (index into the market crate's employer table).
    pub id: EmployerId,
    /// Size band; keep in sync with `workforce.headcount` via [`Employer::refresh_size_band`].
    pub size_band: SizeBand,
    /// Sector.
    pub industry: Industry,
    /// Regions where it has workers.
    pub regions: Vec<RegionId>,
    /// Workforce statistics cache.
    pub workforce: WorkforceStats,
    /// Private, public or nonprofit.
    pub sector: Sector,
    /// Share of workers under a union contract, `0..=1`.
    pub unionized_share: f32,
    /// How benefits are funded.
    pub funding: Funding,
    /// Plans on offer (empty for `Ichra` and `None`).
    pub plan_menu: SmallVec<[EmployerPlan; 4]>,
    /// Premium contribution.
    pub contribution: Contribution,
    /// Days before a new hire is eligible.
    pub waiting_period_days: u16,
    /// Eligibility rules.
    pub eligibility: Eligibility,
    /// Broker, if any.
    pub broker: Option<BrokerLink>,
    /// Has an on-site clinic.
    pub onsite_clinic: bool,
    /// Has a wellness program.
    pub wellness_program: bool,
    /// Finances.
    pub finances: Financials,
    /// Labour-market position.
    pub labor_market: LaborMarketPosition,
    /// Decision objectives.
    pub objectives: EmployerObjectives,
}

impl Employer {
    /// A new employer that offers nothing, with neutral defaults.
    pub fn new(id: EmployerId, industry: Industry, sector: Sector, region: RegionId, workforce: WorkforceStats) -> Employer {
        Employer {
            id,
            size_band: SizeBand::of(workforce.headcount),
            industry,
            regions: vec![region],
            workforce,
            sector,
            unionized_share: 0.0,
            funding: Funding::None,
            plan_menu: SmallVec::new(),
            contribution: Contribution { single_share: 0.0, family_share: 0.0, flat_amounts: None },
            waiting_period_days: 0,
            eligibility: Eligibility { min_hours: 30, covers_part_time: false, covers_spouses: true, covers_retirees: false },
            broker: None,
            onsite_clinic: false,
            wellness_program: false,
            finances: Financials::default(),
            labor_market: LaborMarketPosition::default(),
            objectives: EmployerObjectives::default(),
        }
    }

    /// Recompute `size_band` from the headcount.
    pub fn refresh_size_band(&mut self) {
        self.size_band = SizeBand::of(self.workforce.headcount);
    }

    /// `true` if the employer currently offers any coverage (a funded plan menu or an ICHRA allowance).
    pub fn offers_coverage(&self) -> bool {
        match &self.funding {
            Funding::None => false,
            Funding::Ichra { .. } => true,
            _ => !self.plan_menu.is_empty(),
        }
    }

    /// `true` if a worker with `hours_per_week` qualifies under the eligibility rules (waiting period not considered).
    pub fn is_eligible(&self, hours_per_week: u8, is_retiree: bool) -> bool {
        if is_retiree {
            return self.eligibility.covers_retirees;
        }
        hours_per_week >= self.eligibility.min_hours || (self.eligibility.covers_part_time && hours_per_week > 0)
    }

    /// Human-readable one-line summary for logs and the UI.
    pub fn describe(&self) -> String {
        let funding = match &self.funding {
            Funding::FullyInsured { carrier } => format!("fully insured with {carrier}"),
            Funding::SelfFunded { attachment_point, .. } => format!("self-funded (stop-loss at {attachment_point})"),
            Funding::Ichra { allowance } => format!("ICHRA allowance {allowance}"),
            Funding::DirectContract { providers } => format!("direct contracts with {} providers", providers.len()),
            Funding::None => "no coverage".to_string(),
        };
        format!(
            "{} ({} employees, {}): {}, {} plan(s), employer pays {:.0}% of single and {:.0}% of family premium",
            self.id,
            self.workforce.headcount,
            self.industry.label(),
            funding,
            self.plan_menu.len(),
            self.contribution.single_share * 100.0,
            self.contribution.family_share * 100.0
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn workforce(n: u32) -> WorkforceStats {
        WorkforceStats { headcount: n, full_time: n, ..WorkforceStats::default() }
    }

    #[test]
    fn size_bands() {
        assert_eq!(SizeBand::of(9), SizeBand::Micro);
        assert_eq!(SizeBand::of(10), SizeBand::Small);
        assert_eq!(SizeBand::of(49), SizeBand::Small);
        assert_eq!(SizeBand::of(50), SizeBand::Mid);
        assert_eq!(SizeBand::of(200), SizeBand::Large);
        assert_eq!(SizeBand::of(1000), SizeBand::Jumbo);
        for (i, b) in SizeBand::ALL.iter().enumerate() {
            assert_eq!(b.index(), i);
        }
        assert_eq!(Industry(15).label(), "health care and social assistance");
        assert_eq!(Industry(200).label(), "unknown");
        assert_eq!(NAICS_SECTORS.len(), Industry::COUNT as usize);
    }

    #[test]
    fn contributions() {
        let share = Contribution { single_share: 0.8, family_share: 0.7, flat_amounts: None };
        let premium = Money::from_whole_dollars(10_000);
        assert_eq!(share.employer_pays(premium, false), Money::from_whole_dollars(8_000));
        assert_eq!(share.employer_pays(premium, true), Money::from_whole_dollars(7_000));
        let flat = Contribution {
            flat_amounts: Some(FlatContribution { single: Money::from_whole_dollars(6_000), family: Money::from_whole_dollars(20_000) }),
            ..share
        };
        assert_eq!(flat.employer_pays(premium, false), Money::from_whole_dollars(6_000));
        assert_eq!(flat.employer_pays(premium, true), premium, "never pays more than the premium");
    }

    #[test]
    fn employer_offers_and_eligibility() {
        let mut e = Employer::new(EmployerId(1), Industry(4), Sector::Private, RegionId(2), workforce(120));
        assert_eq!(e.size_band, SizeBand::Mid);
        assert!(!e.offers_coverage());
        e.funding = Funding::FullyInsured { carrier: EnterpriseId(9) };
        assert!(!e.offers_coverage(), "no plans on the menu");
        e.plan_menu.push(EmployerPlan { product: ProductId(3), tier: PlanTier::Ppo, hsa_contribution: Money::ZERO });
        assert!(e.offers_coverage());
        assert!(e.is_eligible(40, false));
        assert!(!e.is_eligible(20, false));
        e.eligibility.covers_part_time = true;
        assert!(e.is_eligible(20, false));
        assert!(!e.is_eligible(40, true));
        e.workforce.headcount = 1500;
        e.refresh_size_band();
        assert_eq!(e.size_band, SizeBand::Jumbo);
        e.funding = Funding::Ichra { allowance: Money::from_whole_dollars(6_000) };
        e.plan_menu.clear();
        assert!(e.offers_coverage());
        assert!(e.describe().contains("ICHRA"));
        let j = serde_json::to_string(&e).unwrap();
        assert_eq!(serde_json::from_str::<Employer>(&j).unwrap(), e);
    }
}
