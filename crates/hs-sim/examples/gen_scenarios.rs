//! Writes the scenario library into `scenarios/` (run once; the files are then edited by hand).
use hs_core::macroecon::{MacroMode, MacroSpec, Shock, ShockKind};
use hs_core::policy::*;
use hs_core::scenario::Scenario;
use hs_core::units::{Money, Month};

fn base(name: &str, description: &str, policy: Policy) -> Scenario {
    Scenario {
        name: name.into(),
        description: description.into(),
        start_year: Some(2019),
        population_size: 100_000,
        years: 10,
        warmup_years: 5,
        runs: 100,
        policy: PolicyTimeline::constant(policy),
        ..Scenario::default()
    }
}

fn write(s: &Scenario) {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scenarios");
    let text = format!("# {}\n# Compare with the baseline: healthsim-cli compare scenarios/baseline_us.toml scenarios/{}.toml\n# Money amounts in this file are cents.\n\n{}", s.description, s.name, s.to_toml_string().unwrap());
    std::fs::write(dir.join(format!("{}.toml", s.name)), text).unwrap();
}

fn main() {
    let cur = Policy::current_us();
    let ucc = |name: &str, d: Deductible, desc: &str| {
        let p = Policy { coverage: PublicCoverage::UniversalCatastrophic { deductible: d }, ..cur.clone() };
        write(&base(name, desc, p));
    };
    ucc("ucc_flat", Deductible::Flat { amount: Money::from_whole_dollars(5_000) }, "Universal catastrophic coverage with a flat $5,000 deductible per person per year; private insurance covers what sits below it. Other rules as today.");
    ucc("ucc_income", Deductible::IncomeScaled { threshold: Money::from_whole_dollars(1_000), rate: 0.10 }, "Universal catastrophic coverage whose deductible is 10% of household income (at least $1,000), so the public plan starts paying sooner for poorer households. Other rules as today.");
    write(&base("single_payer", "Single payer: one public insurer pays every provider at Medicare rates, no employer exclusion, no private coverage of covered services.", Policy::single_payer()));
    write(&base("universal_basic", "A basic benefit package for everyone with private top-ups allowed (Einav-Finkelstein style). Other rules as today.", Policy { coverage: PublicCoverage::UniversalBasic, ..cur.clone() }));
    write(&base("mandate_subsidy", "Individual mandate plus income-scaled subsidies for private plans, Swiss and Dutch style. Other rules as today.", Policy { coverage: PublicCoverage::MandateSubsidy, ..cur.clone() }));
    write(&base("free_market", "A mostly free market: no public coverage programs, no tax preferences, no insurance mandates or price rules, minimal supply restrictions, charity as the only safety net. EMTALA stays on.", Policy::free_market()));
    let mut fm = Policy::free_market();
    fm.emergency.emtala = false;
    write(&base("free_market_no_emtala", "The free-market scenario with the emergency-care obligation (EMTALA) removed, so hospitals may turn away people who cannot pay.", fm));

    // A transition: the US system for the five warm-up years and the first measured years, then single payer.
    let mut t = base("transition_us_to_single_payer", "The current US system until the end of measured year 2, then a switch to single payer, to watch the transition years rather than only the end state.", cur.clone());
    t.years = 15;
    let change = PolicyChange { month: Month(5 * 12 + 36), patch: PolicyPatch::between(&cur, &Policy::single_payer()).unwrap(), label: "switch to single payer".into(), param_overrides: Default::default() };
    t.policy = PolicyTimeline::new(cur.clone(), vec![change]).unwrap();
    t.runs = 50;
    write(&t);

    // 2008 crisis: measured year 0 = 2007, crisis in October 2008.
    let mut c = base("us_2008_crisis", "The current US system through a financial crisis in late 2008 (stochastic macro path with a severe crisis shock): what happens to employment, employer coverage and medical debt.", cur.clone());
    c.start_year = Some(2007);
    c.warmup_years = 2;
    c.years = 6;
    c.runs = 50;
    c.macro_spec = MacroSpec { mode: MacroMode::Stochastic { params: Default::default() }, shocks: vec![Shock { month: Month(2 * 12 + 21), kind: ShockKind::FinancialCrisis { severity: 0.8 } }] };
    write(&c);

    // Covid: a pandemic from March 2020.
    let mut v = base("us_covid", "The current US system hit by a pandemic in March 2020: infection deaths, suspended elective care and the knock-on to coverage. The pandemic parameters are knobs to calibrate, not measurements.", cur.clone());
    v.warmup_years = 2;
    v.years = 5;
    v.runs = 50;
    v.macro_spec = MacroSpec {
        mode: MacroMode::Stochastic { params: Default::default() },
        shocks: vec![Shock { month: Month(2 * 12 + 14), kind: ShockKind::Pandemic { attack_rate: 0.6, ifr_by_age_ref: "health.pandemic.ifr".into(), duration_months: 36, elective_suspension_months: 2, capacity_surge: 0.1 } }],
    };
    write(&v);
}
