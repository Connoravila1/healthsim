//! The demo runner: plausible synthetic results so the app is fully usable
//! before the real simulation exists. **Every number it makes is invented**;
//! the UI labels these results DEMO DATA.
//!
//! It still behaves like the real thing where the app depends on it:
//! runs with the same seed share illnesses, recessions and shocks across
//! scenarios (common random numbers), so paired differences are tighter than
//! unpaired ones, and policy changes move outcomes gradually.

use crate::runner::{Progress, Runner};
use hs_core::care::{AdminCosts, PayerSplit, ServiceLine};
use hs_core::employer::SizeBand;
use hs_core::enterprise::{BrokerKind, CapabilityKind, FeeBasis, FinanceKind, HoldKind, InformKind, PoolKind};
use hs_core::ids::{EnterpriseId, FirmId, PersonId, ProviderId};
use hs_core::macroecon::{MacroState, Regime, ShockKind, StochasticParams};
use hs_core::metrics::{
    CapabilityAppearance, GroupFlag, GroupMetrics, GroupSpec, LifeEvent, LifeEventKind, LifeHistory, MarketEvent,
    MarketEventKind, MarketHistory, PricePoint, RunResult, YearMetrics,
};
use hs_core::people::Sex;
use hs_core::policy::{Policy, PublicCoverage, RateSetting, RatingRule, SafetyNet};
use hs_core::scenario::{DeciderKind, Scenario};
use hs_core::units::{Money, Month};
use hs_core::Result;
use std::sync::mpsc::Sender;
use std::time::Duration;

/// Synthetic-result runner.
pub struct DemoRunner {
    /// Pause per run so progress is visible.
    pub delay_per_run: Duration,
}

impl DemoRunner {
    /// A runner with a short visible pause per run.
    pub fn new() -> DemoRunner {
        DemoRunner { delay_per_run: Duration::from_millis(90) }
    }
    /// A runner without pauses (tests).
    pub fn instant() -> DemoRunner {
        DemoRunner { delay_per_run: Duration::ZERO }
    }
}

impl Default for DemoRunner {
    fn default() -> Self {
        DemoRunner::new()
    }
}

impl Runner for DemoRunner {
    fn run(&self, scenario: &Scenario, progress: Sender<Progress>) -> Result<Vec<RunResult>> {
        let mut out = Vec::with_capacity(scenario.runs as usize);
        for i in 0..scenario.runs {
            const STEPS: u32 = 4;
            for s in 0..STEPS {
                Progress { run: i, of: scenario.runs, fraction: s as f32 / STEPS as f32, message: format!("demo run {} of {}", i + 1, scenario.runs) }
                    .report(&progress)?;
                if !self.delay_per_run.is_zero() {
                    std::thread::sleep(self.delay_per_run / STEPS);
                }
            }
            out.push(demo_run(scenario, i));
        }
        Progress { run: scenario.runs.saturating_sub(1), of: scenario.runs, fraction: 1.0, message: "saving".into() }.report(&progress)?;
        Ok(out)
    }
    fn name(&self) -> &str {
        "demo runner (synthetic)"
    }
    fn is_demo(&self) -> bool {
        true
    }
}

// ---------------------------------------------------------------------------
// Small deterministic random source
// ---------------------------------------------------------------------------

#[derive(Clone)]
struct Rng(u64);

fn mix(mut z: u64) -> u64 {
    z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

fn hash_str(s: &str) -> u64 {
    s.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3))
}

impl Rng {
    fn stream(seed: u64, a: u64, b: u64) -> Rng {
        Rng(mix(seed ^ mix(a.wrapping_mul(0x1234_5678_9ABC_DEF1) ^ mix(b))))
    }
    fn next(&mut self) -> u64 {
        self.0 = mix(self.0);
        self.0
    }
    fn uniform(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }
    fn normal(&mut self) -> f64 {
        let (u1, u2) = (self.uniform().max(1e-12), self.uniform());
        (-2.0 * u1.ln()).sqrt() * (std::f64::consts::TAU * u2).cos()
    }
    fn lognormal(&mut self, sd: f64) -> f64 {
        (self.normal() * sd).exp()
    }
    fn poisson(&mut self, lambda: f64) -> u32 {
        let l = (-lambda.min(30.0)).exp();
        let (mut k, mut p) = (0u32, 1.0);
        loop {
            p *= self.uniform();
            if p <= l {
                return k;
            }
            k += 1;
        }
    }
}

/// A uniform draw fixed by (seed, person, salt): the same in every scenario.
fn shared_u(seed: u64, person: u32, salt: u64) -> f64 {
    Rng::stream(seed, person as u64, salt).uniform()
}

// ---------------------------------------------------------------------------
// Policy -> outcome levers (all illustrative)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug)]
struct Levers {
    uninsured: f64,
    spend_pc: f64,
    /// out of pocket, private, public, charity, uncompensated
    shares: [f64; 5],
    forgone_mult: f64,
    admin_provider: f64,
    admin_insurer: f64,
    price_drift: f64,
    provider_trend: f64,
    dynamism: f64,
    wait_mult: f64,
    esi_factor: f64,
    safety: f64,
    emtala: bool,
}

fn shift(s: &mut [f64; 5], from: usize, to: usize, amt: f64) {
    let a = amt.min(s[from]);
    s[from] -= a;
    s[to] += a;
}

fn target_levers(p: &Policy) -> Levers {
    let mut l = Levers {
        uninsured: 0.085,
        spend_pc: 15_000.0,
        shares: [0.11, 0.38, 0.46, 0.02, 0.03],
        forgone_mult: 1.0,
        admin_provider: 0.065,
        admin_insurer: 0.045,
        price_drift: 0.035,
        provider_trend: 0.004,
        dynamism: 1.0,
        wait_mult: 1.0,
        esi_factor: 1.0,
        safety: 1.0,
        emtala: p.emergency.emtala,
    };
    match &p.coverage {
        PublicCoverage::None => {
            l.uninsured = 0.22;
            l.spend_pc = 11_500.0;
            l.shares = [0.27, 0.62, 0.0, 0.03, 0.08];
            l.dynamism += 0.5;
            l.admin_insurer = 0.07;
        }
        PublicCoverage::CurrentUs { medicare, medicaid, aca_subsidies } => {
            for (on, du, dp) in [(*medicare, 0.05, 0.16), (*medicaid, 0.06, 0.15), (*aca_subsidies, 0.03, 0.04)] {
                if !on {
                    l.uninsured += du;
                    shift(&mut l.shares, 2, 0, dp * 0.4);
                    shift(&mut l.shares, 2, 1, dp * 0.6);
                    l.spend_pc *= 1.0 - dp * 0.15;
                }
            }
        }
        PublicCoverage::SinglePayer => {
            l.uninsured = 0.01;
            l.spend_pc = 12_500.0;
            l.shares = [0.05, 0.02, 0.91, 0.005, 0.015];
            l.admin_provider = 0.035;
            l.admin_insurer = 0.02;
            l.wait_mult = 1.7;
            l.dynamism *= 0.6;
            l.forgone_mult = 0.7;
        }
        PublicCoverage::UniversalBasic => {
            l.uninsured = 0.02;
            l.spend_pc = 13_200.0;
            l.shares = [0.09, 0.27, 0.60, 0.01, 0.03];
            l.admin_insurer = 0.035;
            l.wait_mult = 1.25;
        }
        PublicCoverage::UniversalCatastrophic { .. } => {
            l.uninsured = 0.03;
            l.spend_pc = 12_200.0;
            l.shares = [0.22, 0.38, 0.35, 0.01, 0.04];
            l.dynamism += 0.3;
        }
        PublicCoverage::MandateSubsidy => {
            l.uninsured = 0.03;
            l.spend_pc = 14_100.0;
            l.shares = [0.12, 0.50, 0.33, 0.01, 0.04];
        }
    }
    if !p.tax.employer_exclusion {
        l.esi_factor = 0.45;
        l.spend_pc *= 0.97;
        l.uninsured += if matches!(p.coverage, PublicCoverage::SinglePayer | PublicCoverage::UniversalBasic) { 0.0 } else { 0.02 };
    }
    if !p.insurance.guaranteed_issue {
        l.uninsured += 0.03;
        l.forgone_mult *= 1.1;
    }
    if p.insurance.community_rating == RatingRule::RiskRated {
        l.uninsured += 0.01;
    }
    if p.insurance.health_status_insurance_legal {
        l.dynamism += 0.4;
    }
    if !p.emergency.emtala {
        l.forgone_mult *= 1.25;
        let amt = l.shares[4] * 0.6;
        shift(&mut l.shares, 4, 0, amt);
    }
    l.safety = match p.safety_net {
        SafetyNet::None => 1.3,
        SafetyNet::CharityOnly => 1.0,
        SafetyNet::BornSickBackstop => 0.95,
        SafetyNet::MedicaidLike => 0.85,
    };
    if p.prices.reference_pricing {
        l.price_drift -= 0.004;
    }
    if p.prices.site_neutral {
        l.price_drift -= 0.002;
    }
    if p.prices.posted_prices {
        l.price_drift -= 0.002;
    }
    if let RateSetting::MedicareMultiple { multiple } = p.prices.all_payer_rate_setting {
        l.price_drift -= 0.012;
        l.spend_pc *= 0.8 + 0.1 * multiple as f64;
    }
    l.provider_trend = 0.012 - 0.012 * p.supply.certificate_of_need as f64;
    l.dynamism += 0.5 * (1.0 - p.supply.certificate_of_need as f64);
    l.uninsured = l.uninsured.clamp(0.002, 0.45);
    l
}

fn blend(a: &Levers, b: &Levers, w: f64) -> Levers {
    let m = |x: f64, y: f64| x + (y - x) * w;
    let mut shares = [0.0; 5];
    for (i, s) in shares.iter_mut().enumerate() {
        *s = m(a.shares[i], b.shares[i]);
    }
    Levers {
        uninsured: m(a.uninsured, b.uninsured),
        spend_pc: m(a.spend_pc, b.spend_pc),
        shares,
        forgone_mult: m(a.forgone_mult, b.forgone_mult),
        admin_provider: m(a.admin_provider, b.admin_provider),
        admin_insurer: m(a.admin_insurer, b.admin_insurer),
        price_drift: m(a.price_drift, b.price_drift),
        provider_trend: m(a.provider_trend, b.provider_trend),
        dynamism: m(a.dynamism, b.dynamism),
        wait_mult: m(a.wait_mult, b.wait_mult),
        esi_factor: m(a.esi_factor, b.esi_factor),
        safety: m(a.safety, b.safety),
        emtala: b.emtala,
    }
}

// ---------------------------------------------------------------------------
// Scenario-invariant world: recessions and shocks per (seed)
// ---------------------------------------------------------------------------

/// Regime of every simulated month (same for every scenario with this seed).
fn macro_path(s: &Scenario, seed: u64) -> Vec<Regime> {
    use hs_core::macroecon::MacroMode;
    let total = s.total_months() as usize;
    let mut path = vec![Regime::Expansion; total];
    if !matches!(s.macro_spec.mode, MacroMode::Steady { .. }) {
        let sp = StochasticParams::default();
        let mut rng = Rng::stream(seed, 0x4d41_4352, 0);
        let mut cur = Regime::Expansion;
        for slot in path.iter_mut() {
            cur = sp.next_regime(cur, rng.uniform());
            *slot = cur;
        }
    }
    for sh in &s.macro_spec.shocks {
        if let ShockKind::FinancialCrisis { severity } = sh.kind {
            let len = (12.0 + 24.0 * severity) as usize;
            let from = (sh.month.0 as usize).min(total);
            for slot in &mut path[from..(from + len).min(total)] {
                *slot = Regime::Crisis;
            }
        }
    }
    path
}

/// Illness multiplier for a measured year (same in every scenario) and pandemic intensity.
fn illness(s: &Scenario, seed: u64, year: u32) -> (f64, f64) {
    let base = Rng::stream(seed, 0x4845_414c, year as u64).lognormal(0.04);
    let (y0, y1) = (((s.warmup_years + year) * 12) as f64, ((s.warmup_years + year + 1) * 12) as f64);
    let mut pandemic = 0.0;
    for sh in &s.macro_spec.shocks {
        if let ShockKind::Pandemic { attack_rate, duration_months, .. } = sh.kind {
            let (a, b) = (sh.month.0 as f64, (sh.month.0 + duration_months) as f64);
            let overlap = (b.min(y1) - a.max(y0)).max(0.0) / 12.0;
            pandemic += attack_rate * overlap * 1.4;
        }
    }
    (base * (1.0 + pandemic), pandemic)
}

// ---------------------------------------------------------------------------
// One run
// ---------------------------------------------------------------------------

const SERVICE_DRIFT_EXTRA: [f64; 22] = [
    0.0, 0.0, 0.004, 0.003, 0.004, 0.003, -0.004, -0.006, 0.0, 0.01, 0.004, 0.002, 0.0, 0.0, 0.002, 0.006, 0.0, 0.008, -0.004, 0.012, 0.025, -0.01,
];

pub(crate) fn demo_run(s: &Scenario, run: u32) -> RunResult {
    let seed = s.run_seed(run);
    let name_h = hash_str(&s.name);
    let regimes = macro_path(s, seed);
    let sp = StochasticParams::default();
    // A run-level factor fixed by the seed: some runs are simply sicker or less covered, in every scenario.
    let run_f = Rng::stream(seed, 0x5255_4e46, 0).lognormal(0.07);
    let mut lever = target_levers(s.policy.initial());
    let mut years = Vec::new();
    let mut price = vec![1.0; ServiceLine::COUNT];
    let mut providers = 4200.0;
    let mut firms = 62.0;
    let mut price_by_year: Vec<Vec<f64>> = Vec::new();
    let mut pop = s.population_size as f64;
    for y in 0..s.years {
        let mid = Month((s.warmup_years + y) * 12 + 6);
        let target = target_levers(s.policy.policy_at(mid));
        lever = blend(&lever, &target, if y == 0 { 1.0 } else { 0.45 });
        let (ill, pandemic) = illness(s, seed, y);
        let mut noise = Rng::stream(seed, name_h, y as u64 + 77);
        let mut ym = YearMetrics::new(y);
        let first = ((s.warmup_years + y) * 12) as usize;
        let mut downturn = 0.0;
        for m in first..first + 12 {
            let r = regimes[m.min(regimes.len() - 1)];
            let mut st: MacroState = sp.regime_means[r.index()];
            st.unemployment_rate *= 1.0 + 0.05 * noise.normal();
            if r != Regime::Expansion && r != Regime::Recovery {
                downturn += 1.0 / 12.0;
            }
            ym.observe_macro(&st);
        }
        let n = |x: &mut Rng, sd: f64| x.lognormal(sd);
        for (i, p) in price.iter_mut().enumerate() {
            *p *= 1.0 + lever.price_drift + SERVICE_DRIFT_EXTRA[i % SERVICE_DRIFT_EXTRA.len()] + 0.004 * noise.normal();
        }
        price_by_year.push(price.clone());
        let price_mean = price.iter().sum::<f64>() / price.len() as f64;
        let unins = ((lever.uninsured + downturn * 0.012 * (1.0 - lever.shares[2])) * run_f).clamp(0.002, 0.5);
        ym.population = pop as u64;
        let pop_f = pop;
        ym.care_episodes = (pop_f * 3.2 * ill) as u64;
        let spend = pop_f * lever.spend_pc * 100.0 * (price_mean / (1.0 + lever.price_drift).max(1.0)).max(0.5) * ill.powf(0.7) * n(&mut noise, 0.01);
        ym.spending_total = Money::from_cents(spend as i64);
        let sh = lever.shares;
        let part = |x: f64| Money::from_cents((spend * x) as i64);
        ym.spending_by_payer = PayerSplit { out_of_pocket: part(sh[0]), private_insurance: part(sh[1]), public: part(sh[2]), charity: part(sh[3]), uncompensated: part(sh[4]) };
        ym.premiums_collected = Money::from_cents((spend * (sh[1] * 1.15 + sh[2] * 0.55)) as i64);
        ym.uninsured_count = (pop_f * unins) as u64;
        ym.underinsured_count = (pop_f * (unins * 0.6 + 0.04 + sh[0] * 0.35)) as u64;
        let forgone_rate = 0.045 * (unins / 0.085).powf(0.75) * lever.forgone_mult * ill;
        let forgone = ym.care_episodes as f64 * forgone_rate;
        for (i, w) in [0.02, 0.1, 0.25, 0.28, 0.35].iter().enumerate() {
            let emergent_cut = if i == 0 && lever.emtala { 0.15 } else { 1.0 };
            ym.forgone_by_urgency[i] = (forgone * w * emergent_cut * n(&mut noise, 0.03)) as u64;
        }
        ym.delayed_care_episodes = (forgone * 1.5 * lever.wait_mult) as u64;
        let attributable = ym.forgone_by_urgency.iter().sum::<u64>() as f64 * 0.0004 * (1.0 + 3.0 * ym.forgone_by_urgency[1] as f64 / forgone.max(1.0));
        ym.deaths_total = (pop_f * 0.0085 * ill * (1.0 + 0.6 * pandemic) + attributable) as u64;
        ym.deaths_attributable_to_forgone_care = attributable;
        ym.dalys_lost = pop_f * 0.082 * ill * (1.0 + 0.2 * forgone_rate / 0.045);
        ym.medical_bankruptcies = (pop_f * 0.0007 * (1.0 + 5.0 * (sh[0] - 0.08).max(0.0)) * lever.safety * (1.0 + 2.0 * downturn) * n(&mut noise, 0.05)) as u64;
        ym.medical_debt_outstanding = Money::from_dollars(pop_f * 260.0 * (1.0 + 6.0 * (sh[0] + sh[4] - 0.14).max(0.0)) * lever.safety * (1.0 + y as f64 * 0.02));
        ym.charity_spending = part(sh[3] * (1.0 - 0.3 * downturn));
        ym.crowdfunding_raised = Money::from_dollars(pop_f * 1.2 * (1.0 + 3.0 * unins));
        ym.price_index = price.clone();
        providers *= 1.0 + lever.provider_trend + 0.003 * noise.normal();
        firms *= 1.0 + 0.01 * (lever.dynamism - 1.0) + 0.02 * noise.normal();
        ym.provider_count = providers as u64;
        ym.firm_count = firms.max(5.0) as u64;
        ym.product_count = (firms * 6.0 * lever.dynamism.sqrt()) as u64;
        ym.admin_costs = AdminCosts {
            provider_billing: Money::from_cents((spend * lever.admin_provider * n(&mut noise, 0.03)) as i64),
            insurer_admin: Money::from_cents((spend * lever.admin_insurer * (sh[1] + sh[2] * 0.6 + 0.1)) as i64),
            consumer_time: Money::from_cents((spend * 0.004) as i64),
        };
        for i in 0..ServiceLine::COUNT {
            let eps = ym.care_episodes as f64 / ServiceLine::COUNT as f64;
            let wait = (6.0 + (i % 5) as f64 * 5.0) * lever.wait_mult * (1.0 + 0.4 * pandemic);
            ym.wait_episodes[i] = eps as u64;
            ym.wait_days_sum[i] = eps * wait;
        }
        let ex = lever.esi_factor;
        let offer = [0.28, 0.5, 0.9, 0.98, 0.99];
        for (i, o) in offer.iter().enumerate() {
            ym.esi_offer_rate_by_size[i] = (o * (1.0 - downturn * 0.05) * (0.3 + 0.7 * ex) * if sh[2] > 0.8 { 0.2 } else { 1.0 }).clamp(0.0, 1.0);
        }
        ym.esi_worker_offer_rate = 0.7 * (0.3 + 0.7 * ex) * if sh[2] > 0.8 { 0.2 } else { 1.0 };
        ym.esi_takeup_rate = 0.78 - 0.03 * downturn;
        ym.self_funded_share = 0.62 + 0.02 * y as f64 * 0.1;
        let enrolled = pop_f * 0.5 * ym.esi_worker_offer_rate * ym.esi_takeup_rate;
        ym.employer_spend_per_enrollee = Money::from_dollars(7_900.0 * price_mean);
        ym.worker_premium_contributions = Money::from_dollars(enrolled * 2_200.0 * price_mean);
        ym.wage_pass_through_estimate = (0.55 + 0.04 * noise.normal()).clamp(0.0, 1.0);
        ym.job_lock_workers = (pop_f * 0.5 * 0.05 * (1.0 - sh[2]) * (0.5 + ex * 0.5)) as u64;
        ym.job_lock_declined_moves = (ym.job_lock_workers as f64 * 0.12) as u64;
        ym.cobra_enrollees = (pop_f * 0.004 * (1.0 + 4.0 * downturn)) as u64;
        ym.employers_dropping_coverage = (200.0 * (1.0 + 3.0 * downturn) * (1.2 - 0.2 * ex)) as u64;
        ym.wages_total = Money::from_dollars(pop_f * 0.5 * 62_000.0 * (1.0 + 0.03 * y as f64));
        ym.employer_health_cost_total = Money::from_dollars(enrolled * 7_900.0 * price_mean);
        ym.government_spending = Money::from_cents((spend * sh[2] + spend * 0.02) as i64);
        ym.health_taxes = Money::from_cents((spend * sh[2] * 0.93 * (1.0 - 0.1 * downturn)) as i64);
        ym.finalize();
        pop *= 1.0 + 0.004 - ym.deaths_total as f64 / pop_f;
        years.push(ym);
    }
    let last = years.last().cloned().unwrap_or_else(|| YearMetrics::new(0));
    let groups = demo_groups(s, &last, &lever, seed);
    let life_histories = demo_lives(s, seed);
    let market_history = demo_market(s, seed, &lever, &price_by_year, name_h);
    RunResult { scenario_name: s.name.clone(), run_index: run, seed, years, groups, life_histories, market_history, calibration: None }
}

// ---------------------------------------------------------------------------
// Groups
// ---------------------------------------------------------------------------

fn demo_groups(s: &Scenario, last: &YearMetrics, lever: &Levers, seed: u64) -> Vec<GroupMetrics> {
    use hs_core::metrics::{AgeBand, RiskBand};
    let age_share = [0.22, 0.21, 0.17, 0.19, 0.12, 0.09];
    let age_unins = [0.04, 1.25, 1.15, 0.9, 0.02, 0.01];
    let age_mort = [0.0006, 0.0012, 0.0035, 0.0105, 0.026, 0.085];
    let risk_share = [0.3, 0.4, 0.3];
    let risk_cost: [f64; 3] = [0.35, 0.9, 2.3];
    let inc_unins = [1.9, 1.3, 0.9, 0.55, 0.3];
    let inc_amount = [14_000.0, 31_000.0, 52_000.0, 82_000.0, 170_000.0];
    let size_share = [0.12, 0.15, 0.13, 0.16, 0.2];
    let size_unins = [1.6, 1.2, 0.9, 0.6, 0.4];
    let mut rng = Rng::stream(seed, 0x4752_4f55, hash_str(&s.name));
    let pop = last.population as f64;
    let base_unins = lever.uninsured.max(0.002);
    let years = s.years as f64;
    let mut out = Vec::new();
    for spec in GroupSpec::standard_set() {
        let ai = spec.age_band.map(|b| AgeBand::ALL.iter().position(|x| *x == b).unwrap_or(0));
        let ri = spec.risk_band.map(|b| RiskBand::ALL.iter().position(|x| *x == b).unwrap_or(0));
        let qi = spec.income_quintile.map(|q| q as usize - 1);
        let si = spec.employer_size.map(|b| SizeBand::ALL.iter().position(|x| *x == b).unwrap_or(0));
        let mut share = 1.0;
        let mut unins_mult = 1.0;
        let mut mort = 0.0085 / 1.0;
        let mut cost = 1.0;
        let mut income = 58_000.0;
        if let Some(a) = ai {
            share *= age_share[a];
            unins_mult *= age_unins[a];
            mort = age_mort[a];
        }
        if let Some(r) = ri {
            share *= risk_share[r];
            cost *= risk_cost[r];
            mort *= risk_cost[r].powf(0.8);
        }
        if let Some(q) = qi {
            share *= 0.2;
            unins_mult *= inc_unins[q];
            income = inc_amount[q];
        }
        if let Some(i) = si {
            share *= size_share[i];
            unins_mult *= size_unins[i];
        }
        let mut never = 0.03;
        if let Some(f) = spec.flag {
            let (sh, um, c, nv): (f64, f64, f64, f64) = match f {
                GroupFlag::CongenitalCondition => (0.012, 0.8, 4.0, 0.015),
                GroupFlag::SickAtStart => (0.05, 1.1, 3.5, 0.03),
                GroupFlag::NeverInsured => (0.04, 6.0, 1.1, 1.0),
                GroupFlag::JobLocked => (0.08, 0.3, 1.2, 0.0),
            };
            share *= sh;
            unins_mult *= um;
            cost *= c;
            mort *= c.powf(0.7);
            never = nv;
        }
        // Normalise the multiplier so the mean across the population stays near the lever.
        let unins = (base_unins * unins_mult * 0.95).clamp(0.0, 0.95);
        let people = (pop * share).round().max(0.0);
        let wob = rng.lognormal(0.04);
        let mut g = GroupMetrics::new(spec);
        g.people = people as u64;
        g.person_months = (people * 12.0 * years * 0.97) as u64;
        g.insured_person_months = (g.person_months as f64 * (1.0 - unins)) as u64;
        g.never_insured = (people * (unins * unins_mult.sqrt() * never.clamp(0.05, 1.0) * if never >= 1.0 { 5.0 } else { 0.35 }).min(1.0)) as u64;
        g.deaths = (people * mort * years * wob) as u64;
        g.deaths_attributable_to_forgone_care = people * years * 0.00022 * unins * cost * lever.forgone_mult * wob * 6.0;
        g.bankruptcies = (people * 0.0007 * years * cost.sqrt() * (0.4 + 8.0 * unins) * lever.safety * wob) as u64;
        g.forgone_episodes = (people * years * 0.16 * (unins / 0.085).powf(0.6) * cost.sqrt() * lever.forgone_mult * wob) as u64;
        g.dalys_lost = people * years * 0.08 * cost.powf(0.7) * (1.0 + 0.3 * unins);
        let oop_share = lever.shares[0] * (0.7 + 3.0 * unins);
        g.oop_total = Money::from_dollars(people * years * lever.spend_pc * cost * oop_share * 0.5);
        g.income_total = Money::from_dollars(people * years * income * 0.5);
        g.medical_debt_end = Money::from_dollars(people * 260.0 * cost * (0.4 + 8.0 * unins) * lever.safety);
        g.finalize();
        out.push(g);
    }
    out
}

// ---------------------------------------------------------------------------
// Life histories
// ---------------------------------------------------------------------------

const CONDITIONS: [(&str, f64, bool); 9] = [
    ("type 2 diabetes", 6_000.0, false),
    ("breast cancer", 85_000.0, true),
    ("heart failure", 48_000.0, true),
    ("major depression", 3_500.0, false),
    ("hip fracture", 38_000.0, true),
    ("pneumonia", 14_000.0, true),
    ("chronic kidney disease", 30_000.0, true),
    ("COPD", 9_000.0, false),
    ("appendicitis", 22_000.0, true),
];

/// Coverage held under `policy` by a person with these traits and a shared draw `w` (lower draws are insured first).
fn coverage_of(p: &Policy, age: f64, income_q: u32, w: f64, employed: bool) -> Option<&'static str> {
    let l = target_levers(p);
    if let PublicCoverage::SinglePayer = p.coverage {
        return Some("single-payer public coverage");
    }
    if age >= 65.0 && matches!(p.coverage, PublicCoverage::CurrentUs { medicare: true, .. }) {
        return Some("Medicare");
    }
    let q_adj = [1.8, 1.3, 0.9, 0.5, 0.3][(income_q.clamp(1, 5) - 1) as usize];
    if w < 1.0 - (l.uninsured * q_adj).min(0.95) {
        Some(match &p.coverage {
            PublicCoverage::CurrentUs { medicaid: true, .. } if income_q == 1 => "Medicaid",
            PublicCoverage::UniversalBasic => "universal basic coverage",
            PublicCoverage::UniversalCatastrophic { .. } => "catastrophic public plan",
            PublicCoverage::CurrentUs { aca_subsidies: true, .. } | PublicCoverage::MandateSubsidy if !employed => "subsidised exchange plan",
            _ if employed && p.tax.employer_exclusion => "employer plan",
            _ => "individual private plan",
        })
    } else {
        None
    }
}

fn demo_lives(s: &Scenario, seed: u64) -> Vec<LifeHistory> {
    let n = s.life_history_sample.min(40);
    let m0 = s.warmup_months().0;
    let total = s.total_months();
    let measured = (total - m0).max(1);
    let llm = match &s.deciders.consumer {
        DeciderKind::Llm { sample, .. } => Some(sample.unwrap_or(n).min(n)),
        _ => None,
    };
    let reasons = [
        "The premium is a big share of my income and I feel mostly well, so I am skipping the check-up this year.",
        "My doctor said waiting could make it worse. I will borrow from family and go ahead.",
        "I would rather keep my savings for rent; the symptoms are bearable for now.",
        "Coverage through work is not perfect but a gap would be riskier with my diagnosis.",
        "The emergency room cannot turn me away, so I will go there if it gets worse.",
    ];
    let mut out: Vec<LifeHistory> = Vec::new();
    for i in 0..n {
        let pid = (mix(seed ^ (i as u64 + 1)) % s.population_size.max(1) as u64) as u32;
        if out.iter().any(|h| h.person.0 == pid) {
            continue;
        }
        let u = |salt: u64| shared_u(seed, pid, salt);
        let age0 = (u(1) * u(2) * 90.0).floor();
        let sex = if u(3) < 0.5 { Sex::Female } else { Sex::Male };
        let income_q = 1 + (u(4) * 5.0) as u32 % 5;
        let w = u(5);
        let employed = (18.0..65.0).contains(&age0) && u(6) < 0.75;
        let mut ev: Vec<LifeEvent> = Vec::new();
        let add = |ev: &mut Vec<LifeEvent>, m: u32, kind, d: String, amount: Option<f64>| {
            ev.push(LifeEvent { month: Month(m), kind, detail: d, amount: amount.map(Money::from_dollars) })
        };
        let age_at = |m: u32| age0 + (m as f64 - m0 as f64) / 12.0;
        let mut cover = coverage_of(s.policy.policy_at(Month(m0)), age_at(m0), income_q, w, employed);
        add(&mut ev, m0, LifeEventKind::CoverageChange, format!("Coverage at start of measurement: {}", cover.unwrap_or("none")), None);
        if employed {
            add(&mut ev, m0, LifeEventKind::EmploymentChange, format!("Employed (income quintile {income_q})"), None);
        }
        // Policy changes and age-65 transitions.
        let mut checkpoints: Vec<u32> = s.policy.changes().iter().map(|c| c.month.0).filter(|m| *m >= m0).collect();
        let to65 = ((65.0 - age0) * 12.0).ceil() as i64 + m0 as i64;
        if (m0 as i64..total as i64).contains(&to65) {
            checkpoints.push(to65 as u32);
        }
        // A layoff at a shared time for some people.
        let layoff = (employed && u(7) < 0.3).then(|| m0 + (u(8) * measured as f64 * 0.8) as u32);
        let rehire = layoff.map(|m| m + 6 + (u(9) * 18.0) as u32);
        if let Some(m) = layoff {
            checkpoints.push(m);
        }
        if let Some(m) = rehire {
            checkpoints.push(m);
        }
        checkpoints.sort_unstable();
        let mut employed_now = employed;
        let mut dead: Option<u32> = None;
        // Diagnoses (same months and conditions in every scenario).
        let n_diag = (u(10) * (1.0 + age0 / 25.0)).floor() as u32;
        let mut diag: Vec<(u32, usize, u32)> = (0..n_diag.min(4))
            .map(|k| {
                let m = m0 + (u(20 + k as u64) * measured as f64) as u32;
                let c = (u(30 + k as u64) * CONDITIONS.len() as f64) as usize % CONDITIONS.len();
                (m, c, k)
            })
            .collect();
        diag.sort_unstable();
        let mut debt = 0.0f64;
        let mut cp = 0usize;
        let cover_at = |m: u32, employed_now: bool| coverage_of(s.policy.policy_at(Month(m)), age_at(m), income_q, w, employed_now);
        let mut llm_i = 0u32;
        let mut step = |ev: &mut Vec<LifeEvent>, m: u32, cover: &mut Option<&'static str>, employed_now: &mut bool| {
            while cp < checkpoints.len() && checkpoints[cp] <= m {
                let cm = checkpoints[cp];
                cp += 1;
                if Some(cm) == layoff {
                    *employed_now = false;
                    add(ev, cm, LifeEventKind::EmploymentChange, "Laid off".into(), None);
                } else if Some(cm) == rehire {
                    *employed_now = true;
                    add(ev, cm, LifeEventKind::EmploymentChange, "New job".into(), None);
                }
                let now = cover_at(cm, *employed_now);
                if now != *cover {
                    add(ev, cm, LifeEventKind::CoverageChange, format!("Coverage: {} to {}", cover.unwrap_or("none"), now.unwrap_or("none")), None);
                    *cover = now;
                }
            }
        };
        for (m, c, k) in diag {
            if dead.is_some_and(|d| m >= d) {
                break;
            }
            step(&mut ev, m, &mut cover, &mut employed_now);
            let (cname, cost, serious) = CONDITIONS[c];
            add(&mut ev, m, LifeEventKind::Diagnosis, format!("Diagnosed with {cname}"), None);
            if let Some(cnt) = llm
                && i < cnt
            {
                let r = reasons[((u(40 + k as u64) * reasons.len() as f64) as usize + llm_i as usize) % reasons.len()];
                llm_i += 1;
                add(&mut ev, m, LifeEventKind::Decision, r.to_string(), None);
            }
            let v = u(50 + k as u64);
            let price = cost * (0.8 + 0.4 * u(60 + k as u64)) * (1.0 + 0.035 * ((m - m0) as f64 / 12.0));
            let (p_receive, oop_share) = match cover {
                Some("Medicaid") | Some("single-payer public coverage") => (0.96, 0.02),
                Some(_) => (0.9, 0.18),
                None => (if serious && s.policy.policy_at(Month(m)).emergency.emtala { 0.6 } else { 0.25 }, 0.9),
            };
            if v < p_receive * 0.85 {
                let paid = price * oop_share;
                add(&mut ev, m + 1, LifeEventKind::CareReceived, format!("Treated for {cname} ({})", cover.unwrap_or("uninsured")), Some(price));
                if paid > 3_000.0 {
                    debt += paid * 0.4;
                    add(&mut ev, m + 2, LifeEventKind::MedicalDebt, "Bills beyond savings; part goes to collections".into(), Some(paid * 0.4));
                }
            } else if v < p_receive {
                add(&mut ev, m + 4, LifeEventKind::CareDelayed, format!("Care for {cname} delayed by about {} months", 2 + (u(70 + k as u64) * 6.0) as u32), None);
            } else {
                add(&mut ev, m, LifeEventKind::CareForgone, format!("Did not get care for {cname}: {}", if cover.is_none() { "no coverage and could not pay" } else { "cost sharing too high" }), Some(price));
                if serious && u(80 + k as u64) < 0.35 {
                    dead = Some(m + 1 + (u(90 + k as u64) * 10.0) as u32);
                }
            }
            if debt > 12_000.0 && u(100 + k as u64) < 0.5 {
                add(&mut ev, m + 6, LifeEventKind::Bankruptcy, "Filed for bankruptcy under medical debt".into(), Some(debt));
                debt = 0.0;
            }
        }
        step(&mut ev, total, &mut cover, &mut employed_now);
        // Death from other causes, fixed by a shared draw.
        if dead.is_none() && u(110) < (age_at(total) / 105.0).powi(6) {
            dead = Some(m0 + (u(111) * measured as f64) as u32);
        }
        if let Some(d) = dead {
            ev.retain(|e| e.month.0 <= d);
            add(&mut ev, d, LifeEventKind::Death, "Died".into(), None);
        }
        ev.sort_by_key(|e| e.month);
        out.push(LifeHistory { person: PersonId(pid), birth_month: -((age0 * 12.0) as i32), sex, events: ev });
    }
    out
}

// ---------------------------------------------------------------------------
// Market history
// ---------------------------------------------------------------------------

fn demo_market(s: &Scenario, seed: u64, lever: &Levers, price_by_year: &[Vec<f64>], name_h: u64) -> MarketHistory {
    let m0 = s.warmup_months().0;
    let last_policy = s.policy.policy_at(Month(s.total_months().saturating_sub(1)));
    let mut rng = Rng::stream(seed, name_h, 0x4d4b_5400);
    let measured = (s.years * 12).max(1) as f64;
    let none = matches!(last_policy.coverage, PublicCoverage::None);
    let low_cover = lever.uninsured > 0.1;
    type Cand = (CapabilityKind, bool, f64, f64, &'static str);
    let cands: Vec<Cand> = vec![
        (CapabilityKind::Advise(FeeBasis::FeeOnly), true, 0.85, 0.15, "a fee-only health advisor"),
        (CapabilityKind::Inform(InformKind::PriceComparison), last_policy.prices.posted_prices, 0.8, 0.2, "a price-comparison service built on posted prices"),
        (CapabilityKind::Finance(FinanceKind::MedicalCredit), true, if low_cover { 0.9 } else { 0.55 }, 0.3, "a medical-credit lender"),
        (CapabilityKind::Pool(PoolKind::MutualAid), none || low_cover, 0.8, 0.35, "a mutual-aid pool"),
        (CapabilityKind::Pool(PoolKind::SharingMinistry), none || low_cover, 0.6, 0.45, "a sharing ministry"),
        (CapabilityKind::Hold(HoldKind::DeathBenefitCounterparty), last_policy.insurance.health_status_insurance_legal, 0.7, 0.7, "a death-benefit counterparty paired with a life-maintenance organization"),
        (CapabilityKind::Broker(BrokerKind::MedicalTourism), last_policy.supply.fda_reciprocity || none, 0.65, 0.5, "a medical-tourism broker"),
        (CapabilityKind::Broker(BrokerKind::DirectContracting), last_policy.employer.erisa_preemption && !matches!(last_policy.coverage, PublicCoverage::SinglePayer), 0.6, 0.4, "a direct-contracting broker for employers"),
        (CapabilityKind::Inform(InformKind::QualityRatings), true, 0.5, 0.3, "a quality-rating service"),
    ];
    let mut h = MarketHistory::default();
    let mut next_ent = 1000u32;
    let ev = |month: u32, kind, d: String, ent: Option<u32>, cap| MarketEvent {
        month: Month(month),
        kind,
        firm: None,
        product: None,
        provider: None,
        enterprise: ent.map(EnterpriseId),
        model: None,
        capability: cap,
        description: d,
        spec: None,
    };
    for (cap, enabled, p, when, what) in cands {
        if enabled && rng.uniform() < p * lever.dynamism.min(1.6) / 1.2 {
            let month = m0 + ((when + 0.25 * rng.uniform()).min(0.95) * measured) as u32;
            let ent = next_ent;
            next_ent += 1;
            let d = format!("{} appeared: {what}", crate::analysis::capability_label(cap));
            h.first_appearances.push(CapabilityAppearance { capability: cap, month: Month(month), enterprise: EnterpriseId(ent), description: d.clone() });
            h.events.push(ev(month, MarketEventKind::CapabilityFirstAppearance, d.clone(), Some(ent), Some(cap)));
            h.events.push(ev(month, MarketEventKind::EnterpriseFounded, format!("Founded: {what}"), Some(ent), None));
        }
    }
    h.first_appearances.sort_by_key(|a| a.month);
    for y in 0..s.years {
        let base = m0 + y * 12;
        for _ in 0..rng.poisson(1.5 * lever.dynamism) {
            let m = base + (rng.uniform() * 12.0) as u32;
            let id = next_ent;
            next_ent += 1;
            let mut e = ev(m, MarketEventKind::EnterpriseFounded, "A new enterprise entered an existing business model".into(), Some(id), None);
            e.firm = Some(FirmId(id));
            h.events.push(e);
        }
        for _ in 0..rng.poisson(1.1 / lever.dynamism.max(0.4)) {
            let m = base + (rng.uniform() * 12.0) as u32;
            h.events.push(ev(m, MarketEventKind::EnterpriseExited, "An enterprise lost its capital and stopped".into(), Some(900 + (rng.next() % 90) as u32), None));
        }
        for _ in 0..rng.poisson(2.5 * lever.provider_trend.max(0.0) * 100.0 / 2.0) {
            let m = base + (rng.uniform() * 12.0) as u32;
            let mut e = ev(m, MarketEventKind::ProviderEntered, "A new clinic opened".into(), None, None);
            e.provider = Some(ProviderId((rng.next() % 5000) as u32));
            h.events.push(e);
        }
        for _ in 0..rng.poisson(1.8 * (1.3 - lever.provider_trend * 40.0).max(0.4)) {
            let m = base + (rng.uniform() * 12.0) as u32;
            let mut e = ev(m, MarketEventKind::ProviderExited, if rng.uniform() < 0.5 { "A hospital merged into a larger system" } else { "A practice closed" }.into(), None, None);
            e.provider = Some(ProviderId((rng.next() % 5000) as u32));
            h.events.push(e);
        }
    }
    h.events.sort_by_key(|e| e.month);
    for (y, idx) in price_by_year.iter().enumerate() {
        for q in 0..4u32 {
            let t = q as f64 / 4.0;
            let prev = if y == 0 { vec![1.0; idx.len()] } else { price_by_year[y - 1].clone() };
            h.price_paths.push(PricePoint { month: Month(m0 + y as u32 * 12 + q * 3), index: idx.iter().zip(&prev).map(|(a, b)| b + (a - b) * t).collect() });
        }
    }
    h
}

// ---------------------------------------------------------------------------
// Synthetic policy-search output (Explore page)
// ---------------------------------------------------------------------------

/// Randomly nudge the numbers and (rarely) flip the switches of a policy.
fn jitter_policy(p: &Policy, rng: &mut Rng) -> Policy {
    fn walk(v: &mut serde_json::Value, rng: &mut Rng) {
        match v {
            serde_json::Value::Object(m) => m.values_mut().for_each(|x| walk(x, rng)),
            serde_json::Value::Bool(b) => {
                if rng.uniform() < 0.07 {
                    *b = !*b;
                }
            }
            serde_json::Value::Number(n) => {
                if rng.uniform() < 0.4
                    && let Some(x) = n.as_f64()
                {
                    let y = x * (0.6 + 0.9 * rng.uniform());
                    *v = if n.is_f64() { serde_json::json!(y) } else { serde_json::json!(y.round() as i64) };
                }
            }
            _ => {}
        }
    }
    let mut v = serde_json::to_value(p).unwrap_or(serde_json::Value::Null);
    walk(&mut v, rng);
    serde_json::from_value(v).unwrap_or_else(|_| p.clone())
}

/// Synthetic output of a policy search: invented numbers shaped like the real thing.
pub fn demo_search(seed: u64) -> crate::explore_model::SearchResults {
    use crate::explore::{candidate_name, change_summary, non_dominated, policy_diff, value_of};
    use crate::explore_model::{Candidate, KeyNumber, NoteKind, Noteworthy, SearchResults};
    use crate::scenario_edit::policy_presets;
    const OBJ: [&str; 4] = ["spending_per_capita", "deaths_per_100k", "uninsured_rate", "medical_bankruptcies_per_100k"];
    let presets = policy_presets();
    let mut rng = Rng::stream(seed, 0x5345_4152, 0);
    let objectives = |p: &Policy, rng: &mut Rng| -> std::collections::BTreeMap<String, f64> {
        let l = target_levers(p);
        let (spend, unins, forg) = (l.spend_pc * (0.9 + 0.2 * rng.uniform()), (l.uninsured * (0.7 + 0.7 * rng.uniform())).max(0.004), l.forgone_mult * (0.85 + 0.35 * rng.uniform()));
        [
            ("spending_per_capita", spend),
            ("uninsured_rate", unins),
            ("admin_share", (l.admin_provider + l.admin_insurer) * (0.95 + 0.1 * rng.uniform())),
            ("forgone_needs_per_100k", 2_200.0 * forg * (1.0 + 5.0 * unins)),
            ("deaths_per_100k", 6.0 * forg * (1.0 + 6.0 * unins)),
            ("medical_bankruptcies_per_100k", 45.0 * (l.shares[0] / 0.11).powf(0.7) * (1.0 + 4.0 * unins) / l.safety.max(0.4)),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v))
        .collect()
    };
    let mut cands: Vec<Candidate> = Vec::new();
    let mut group: Vec<usize> = Vec::new();
    for (i, (name, _, p)) in presets.iter().enumerate() {
        let id = if i == 0 { "current_us".to_string() } else { format!("p{i}") };
        cands.push(Candidate { id, name: Some(name.to_string()), policy: p.clone(), objectives: objectives(p, &mut rng), non_dominated: false, robustness: None });
        group.push(i);
    }
    for k in 0..54 {
        let g = (rng.next() % presets.len() as u64) as usize;
        let p = jitter_policy(&presets[g].2, &mut rng);
        let ch = policy_diff(&presets[g].2, &p);
        let name = if ch.is_empty() { presets[g].0.to_string() } else { format!("{}, variant {}", presets[g].0, k + 1) };
        cands.push(Candidate { id: format!("c{k:03}"), name: Some(name), objectives: objectives(&p, &mut rng), policy: p, non_dominated: false, robustness: None });
        group.push(g);
    }
    let pts: Vec<Vec<f64>> = cands.iter().map(|c| OBJ.iter().map(|k| value_of(c, k)).collect()).collect();
    for (c, nd) in cands.iter_mut().zip(non_dominated(&pts)) {
        c.non_dominated = nd;
    }
    // Robustness: how often each candidate stays non-dominated when every outcome is nudged by assumption noise.
    let draws = 40u32;
    let mut stay = vec![0u32; cands.len()];
    for d in 0..draws {
        let mut r = Rng::stream(seed, 0x4452_4157, d as u64);
        let noisy: Vec<Vec<f64>> = pts.iter().map(|p| p.iter().map(|v| v * r.lognormal(0.06)).collect()).collect();
        for (i, nd) in non_dominated(&noisy).into_iter().enumerate() {
            stay[i] += nd as u32;
        }
    }
    for (c, s) in cands.iter_mut().zip(&stay) {
        c.robustness = Some(*s as f64 / draws as f64);
    }
    let get = |i: usize, k: &str| value_of(&cands[i], k);
    let nd_idx: Vec<usize> = (0..cands.len()).filter(|&i| cands[i].non_dominated).collect();
    let best_by = |idx: &[usize], k: &str| idx.iter().copied().min_by(|&a, &b| get(a, k).total_cmp(&get(b, k)));
    let num = |label: &str, value: f64, unit: &str| KeyNumber { label: label.into(), value, unit: unit.into() };
    let nm = |i: usize| candidate_name(&cands[i]);
    let id = |i: usize| cands[i].id.clone();
    let mut notes: Vec<Noteworthy> = Vec::new();
    if let (Some(cheap), Some(safe)) = (best_by(&nd_idx, "spending_per_capita"), best_by(&nd_idx, "deaths_per_100k")) {
        notes.push(Noteworthy {
            kind: NoteKind::Frontier,
            candidates: vec![id(cheap), id(safe)],
            title: "Cheapest and safest ends of the frontier".into(),
            numbers: vec![num("Cheapest: spending per person", get(cheap, "spending_per_capita"), "dollars"), num("Safest: spending per person", get(safe, "spending_per_capita"), "dollars"), num("Safest: deaths per 100,000", get(safe, "deaths_per_100k"), "number")],
            explanation: format!("Moving from {} to {} costs {} more per person and lowers deaths from forgone care from {:.1} to {:.1} per 100,000.", nm(cheap), nm(safe), crate::analysis::format_value(crate::analysis::Fmt::Dollars, get(safe, "spending_per_capita") - get(cheap, "spending_per_capita")), get(cheap, "deaths_per_100k"), get(safe, "deaths_per_100k")),
        });
    }
    if let Some(i) = best_by(&nd_idx, "uninsured_rate") {
        notes.push(Noteworthy {
            kind: NoteKind::Frontier,
            candidates: vec![id(i)],
            title: "Lowest uninsured rate".into(),
            numbers: vec![num("Uninsured rate", get(i, "uninsured_rate"), "share"), num("Spending per person", get(i, "spending_per_capita"), "dollars")],
            explanation: format!("{} leaves {} uninsured at {} per person.", nm(i), crate::analysis::format_value(crate::analysis::Fmt::Rate, get(i, "uninsured_rate")), crate::analysis::format_value(crate::analysis::Fmt::Dollars, get(i, "spending_per_capita"))),
        });
    }
    // Pairs of candidates from one preset: a cliff (one change, big move) and neighbours (little change, big move).
    let mut best_pair: Option<(usize, usize, f64, usize)> = None;
    for a in 0..cands.len() {
        for b in (a + 1)..cands.len() {
            if group[a] != group[b] {
                continue;
            }
            let n = policy_diff(&cands[a].policy, &cands[b].policy).len();
            let gap = (get(a, "deaths_per_100k") - get(b, "deaths_per_100k")).abs() / get(a, "deaths_per_100k").max(get(b, "deaths_per_100k"));
            if n >= 1 && best_pair.is_none_or(|(_, _, g, m)| gap / n as f64 > g / m as f64) {
                best_pair = Some((a, b, gap, n));
            }
        }
    }
    if let Some((a, b, _, n)) = best_pair {
        let (lo, hi) = if get(a, "deaths_per_100k") < get(b, "deaths_per_100k") { (a, b) } else { (b, a) };
        let ch = policy_diff(&cands[hi].policy, &cands[lo].policy);
        notes.push(Noteworthy {
            kind: if n == 1 { NoteKind::Cliff } else { NoteKind::UnexpectedNeighbors },
            candidates: vec![id(hi), id(lo)],
            title: if n == 1 { "One change, a large drop in deaths".into() } else { "Close policies, different outcomes".into() },
            numbers: vec![num("Deaths per 100,000 before", get(hi, "deaths_per_100k"), "number"), num("Deaths per 100,000 after", get(lo, "deaths_per_100k"), "number")],
            explanation: format!("These two differ in {} setting{} ({}) but deaths from forgone care fall from {:.1} to {:.1} per 100,000.", n, if n == 1 { "" } else { "s" }, change_summary(&ch, 2), get(hi, "deaths_per_100k"), get(lo, "deaths_per_100k")),
        });
    }
    if let Some(i) = best_by(&nd_idx, "spending_per_capita") {
        let reference = 0;
        notes.push(Noteworthy {
            kind: NoteKind::Distributional,
            candidates: vec![id(i), id(reference)],
            title: "Lower spending, different people covered".into(),
            numbers: vec![num("Bankruptcies per 100,000", get(i, "medical_bankruptcies_per_100k"), "number"), num("Current US bankruptcies per 100,000", get(reference, "medical_bankruptcies_per_100k"), "number")],
            explanation: format!("{} spends {} less per person than Current US, and medical bankruptcies go from {:.0} to {:.0} per 100,000.", nm(i), crate::analysis::format_value(crate::analysis::Fmt::Dollars, get(reference, "spending_per_capita") - get(i, "spending_per_capita")), get(reference, "medical_bankruptcies_per_100k"), get(i, "medical_bankruptcies_per_100k")),
        });
    }
    for (gi, label) in [(3usize, "single payer"), (5usize, "universal catastrophic")] {
        let members: Vec<usize> = (0..cands.len()).filter(|&i| group[i] == gi).collect();
        if let Some(i) = best_by(&members, "deaths_per_100k") {
            notes.push(Noteworthy {
                kind: NoteKind::ClusterBest,
                candidates: vec![id(i)],
                title: format!("Best of the {label} family"),
                numbers: vec![num("Deaths per 100,000", get(i, "deaths_per_100k"), "number"), num("Members of the family", members.len() as f64, "count")],
                explanation: format!("Of {} policies built on {label}, {} has the fewest deaths from forgone care.", members.len(), nm(i)),
            });
        }
    }
    let shaky = nd_idx.iter().copied().min_by(|&a, &b| cands[a].robustness.unwrap_or(1.0).total_cmp(&cands[b].robustness.unwrap_or(1.0)));
    if let Some(i) = shaky {
        let r = cands[i].robustness.unwrap_or(0.0);
        notes.push(Noteworthy {
            kind: NoteKind::Suspicious,
            candidates: vec![id(i)],
            title: "Non-dominated, but fragile".into(),
            numbers: vec![num("Share of draws non-dominated", r, "share")],
            explanation: format!("{} is on the frontier but only stays there in {:.0}% of assumption draws; check what it depends on before trusting it.", nm(i), r * 100.0),
        });
    }
    SearchResults {
        demo: true,
        created: crate::io::timestamp_now(),
        objectives: OBJ.iter().map(|s| s.to_string()).collect(),
        reference: Some("current_us".into()),
        draws: Some(draws),
        candidates: cands,
        noteworthy: notes,
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use crate::analysis::{paired_reduced, Reduction, ResultSet};
    use crate::io::RunMeta;
    use hs_core::policy::PolicyTimeline;

    fn scen(name: &str, p: Policy) -> Scenario {
        Scenario {
            name: name.into(),
            population_size: 20_000,
            years: 6,
            warmup_years: 2,
            runs: 8,
            life_history_sample: 20,
            policy: PolicyTimeline::constant(p),
            ..Scenario::default()
        }
    }

    fn run_all(s: &Scenario) -> Vec<RunResult> {
        let (tx, _rx) = std::sync::mpsc::channel();
        DemoRunner::instant().run(s, tx).unwrap()
    }

    #[test]
    fn results_are_deterministic_and_complete() {
        let s = scen("a", Policy::default());
        let (a, b) = (run_all(&s), run_all(&s));
        assert_eq!(a, b);
        assert_eq!(a.len(), 8);
        assert_eq!(a[0].years.len(), 6);
        assert_eq!(a[0].groups.len(), GroupSpec::standard_set().len());
        assert!(a[0].years.iter().all(|y| y.price_index.len() == ServiceLine::COUNT && y.population > 0));
        assert!(a[0].years[0].uninsured_rate > 0.05 && a[0].years[0].uninsured_rate < 0.15);
        assert!(!a[0].life_histories.is_empty());
        // JSON round trip, as the run manager saves them.
        let j = a[0].to_json_string().unwrap();
        let back = RunResult::from_json_str(&j).unwrap();
        // serde_json may differ from the original float in the last digit; integers and structure are exact.
        assert_eq!(back.years.len(), a[0].years.len());
        assert_eq!(back.years[2].spending_total, a[0].years[2].spending_total);
        assert_eq!(back.life_histories, a[0].life_histories);
        assert_eq!(back.market_history.events, a[0].market_history.events);
    }

    #[test]
    fn scenarios_differ_in_the_expected_direction_with_shared_seeds() {
        let cur = run_all(&scen("cur", Policy::default()));
        let sp = run_all(&scen("sp", Policy::single_payer()));
        let fm = run_all(&scen("fm", Policy::free_market()));
        assert_eq!(cur[3].seed, sp[3].seed);
        let mk = |n: &str, r: Vec<RunResult>| ResultSet::build(1, r, RunMeta::default(), None, None).map(|mut s| { s.name = n.into(); s }).unwrap();
        let (cur, sp, fm) = (mk("cur", cur), mk("sp", sp), mk("fm", fm));
        let d = paired_reduced(&sp, &cur, "uninsured_rate", Reduction::Final).unwrap();
        assert!(d.diff.mean < -0.05 && d.excludes_zero);
        let d = paired_reduced(&fm, &cur, "uninsured_rate", Reduction::Final).unwrap();
        assert!(d.diff.mean > 0.05);
        // Shared recessions: regime months are identical across scenarios.
        assert_eq!(cur.runs[2].years[3].regime_months, fm.runs[2].years[3].regime_months);
    }

    #[test]
    fn same_person_same_illnesses_across_scenarios() {
        let a = run_all(&scen("cur", Policy::default()));
        let b = run_all(&scen("fm", Policy::free_market()));
        let ha = &a[0].life_histories;
        let hb = &b[0].life_histories;
        assert_eq!(ha.iter().map(|h| h.person).collect::<Vec<_>>(), hb.iter().map(|h| h.person).collect::<Vec<_>>());
        let diag = |h: &LifeHistory| h.events.iter().filter(|e| e.kind == LifeEventKind::Diagnosis).map(|e| (e.month, e.detail.clone())).collect::<Vec<_>>();
        // A person who dies early in one scenario may miss later diagnoses; the first ones agree.
        for (x, y) in ha.iter().zip(hb) {
            let (dx, dy) = (diag(x), diag(y));
            let n = dx.len().min(dy.len());
            assert_eq!(dx[..n.min(1)], dy[..n.min(1)]);
        }
    }

    #[test]
    fn policy_change_moves_outcomes_gradually() {
        let mut d = crate::scenario_edit::ScenarioDraft::with_policy("t", "", Policy::default());
        d.scenario = Scenario { population_size: 20_000, years: 8, warmup_years: 1, runs: 4, life_history_sample: 5, name: "t".into(), ..Scenario::default() };
        let i = d.add_change(12 + 36, "single payer");
        d.stages[i].policy = Policy::single_payer();
        let r = run_all(&d.to_scenario().unwrap());
        let u: Vec<f64> = r[0].years.iter().map(|y| y.uninsured_rate).collect();
        assert!(u[2] > 0.05, "before the change: {u:?}");
        assert!(u[3] < u[2] && u[3] > u[7], "gradual: {u:?}");
        assert!(u[7] < 0.04);
    }

    #[test]
    fn demo_search_is_consistent() {
        let r = demo_search(7);
        assert!(r.candidates.len() > 50);
        assert!(r.candidates.iter().any(|c| c.non_dominated));
        assert!(r.candidates.iter().all(|c| c.robustness.is_some_and(|x| (0.0..=1.0).contains(&x))));
        assert!(r.noteworthy.iter().all(|n| n.candidates.iter().all(|id| r.candidates.iter().any(|c| &c.id == id))));
        assert!(r.noteworthy.iter().any(|n| n.kind == crate::explore_model::NoteKind::Suspicious));
    }

    #[test]
    fn cancelling_a_demo_run_returns_the_cancel_error() {
        let (tx, rx) = std::sync::mpsc::channel();
        drop(rx);
        let e = DemoRunner::instant().run(&scen("a", Policy::default()), tx).unwrap_err();
        assert!(e.to_string().contains("cancelled"));
    }
}
