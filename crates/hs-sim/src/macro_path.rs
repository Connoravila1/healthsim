//! Realising the macro path of a run.
//!
//! Steady and historical modes give a fixed path; the stochastic mode draws regimes and noise from
//! `StreamKind::Macro` streams keyed only by the run seed, so **every scenario with the same seed lives
//! through the same path**. Dated `FinancialCrisis` shocks are then overlaid on whichever base path
//! (they are dated in the scenario, so they are the same in every run of that scenario).
//!
//! The stochastic path draws the regime each month from the transition probabilities of
//! [`StochasticParams`], then each variable as the regime mean plus noise of
//! `noise_sd_fraction x (spread of the regime means)`; unemployment follows an AR(1) pull toward the
//! regime mean (12% of the gap per month) so it does not jump.

use hs_core::error::Result;
use hs_core::macroecon::{MacroMode, MacroModel, MacroState, PathMacro, Regime, ShockKind, StochasticParams};
use hs_core::rng::{RunSeeds, StreamKind, sample};
use hs_core::scenario::Scenario;
use hs_core::units::Month;
use std::sync::Arc;

fn fields(s: &MacroState) -> [f64; 9] {
    [s.wage_growth, s.cpi_inflation, s.medical_price_inflation, s.policy_rate, s.yield_10y, s.equity_return, s.house_price_return, s.gdp_growth, s.credit_spread]
}

fn with_fields(mut s: MacroState, f: [f64; 9]) -> MacroState {
    s.wage_growth = f[0];
    s.cpi_inflation = f[1];
    s.medical_price_inflation = f[2];
    s.policy_rate = f[3];
    s.yield_10y = f[4];
    s.equity_return = f[5];
    s.house_price_return = f[6];
    s.gdp_growth = f[7];
    s.credit_spread = f[8];
    s
}

/// A stochastic path of `months` months.
#[allow(clippy::needless_range_loop)]
pub fn stochastic_path(sp: &StochasticParams, seeds: &RunSeeds, months: u32) -> Vec<MacroState> {
    let means = &sp.regime_means;
    let mut spread = [0.0f64; 9];
    for k in 0..9 {
        let v: Vec<f64> = means.iter().map(|m| fields(m)[k]).collect();
        spread[k] = v.iter().cloned().fold(f64::MIN, f64::max) - v.iter().cloned().fold(f64::MAX, f64::min);
    }
    let mut out = Vec::with_capacity(months as usize);
    let mut regime = Regime::Expansion;
    let mut u = means[0].unemployment_rate;
    for m in 0..months {
        if m > 0 {
            let mut g = seeds.stream(StreamKind::Macro, 0, m, 1);
            regime = sp.next_regime(regime, sample::uniform(&mut g));
        }
        let mean = &means[regime.index()];
        let mut g = seeds.stream(StreamKind::Macro, 1, m, 2);
        let mut f = fields(mean);
        for k in 0..9 {
            f[k] += sp.noise_sd_fraction * spread[k] * sample::standard_normal(&mut g);
        }
        let mut gu = seeds.stream(StreamKind::Macro, 2, m, 3);
        u += 0.12 * (mean.unemployment_rate - u) + 0.1 * sp.noise_sd_fraction * (means[2].unemployment_rate - means[0].unemployment_rate) * sample::standard_normal(&mut gu);
        u = u.clamp(0.02, 0.25);
        let mut s = with_fields(*mean, f);
        s.unemployment_rate = u;
        s.regime = regime;
        out.push(s);
    }
    out
}

/// Overlay the scenario's `FinancialCrisis` shocks on a base path: the state is blended toward the
/// crisis regime mean with weight `severity x ramp` (six-month ramp in, held for the crisis duration,
/// then decaying over the recovery duration); the regime reads `Crisis` while the weight is above one half.
pub fn overlay_crises(states: &mut [MacroState], scenario: &Scenario, sp: &StochasticParams) {
    for shock in &scenario.macro_spec.shocks {
        let ShockKind::FinancialCrisis { severity } = shock.kind else { continue };
        let crisis = &sp.regime_means[Regime::Crisis.index()];
        let (dur, rec) = (sp.crisis_mean_months.round() as u32, sp.recovery_mean_months.round().max(1.0) as u32);
        for (m, s) in states.iter_mut().enumerate() {
            let t = m as i64 - shock.month.0 as i64;
            if t < 0 {
                continue;
            }
            let t = t as u32;
            let w = if t < dur {
                severity * (((t + 1) as f64) / 6.0).min(1.0)
            } else if t < dur + rec {
                severity * (1.0 - (t - dur) as f64 / rec as f64)
            } else {
                0.0
            };
            if w <= 0.0 {
                continue;
            }
            let (a, b) = (fields(s), fields(crisis));
            let f: [f64; 9] = std::array::from_fn(|k| a[k] + w * (b[k] - a[k]));
            let u = s.unemployment_rate + w * (crisis.unemployment_rate - s.unemployment_rate);
            *s = with_fields(*s, f);
            s.unemployment_rate = u;
            if w > 0.5 {
                s.regime = if t < dur { Regime::Crisis } else { Regime::Recovery };
            }
        }
    }
}

/// The macro model of run `run_index`: the base path (steady, historical or stochastic) with crises overlaid.
pub fn realize(scenario: &Scenario, run_index: u32, params: &hs_core::params::ParamSet) -> Result<Arc<dyn MacroModel>> {
    let months = scenario.total_months();
    let seeds = RunSeeds::new(scenario.run_seed(run_index), &scenario.name);
    let has_crisis = scenario.macro_spec.shocks.iter().any(|s| matches!(s.kind, ShockKind::FinancialCrisis { .. }));
    let sp_default = || params.try_get("macro.expansion_mean_months").map(|_| StochasticParams::from_params(params)).unwrap_or_default();
    let (mut states, sp): (Vec<MacroState>, StochasticParams) = match &scenario.macro_spec.mode {
        MacroMode::Stochastic { params: sp } => (stochastic_path(sp, &seeds, months), sp.clone()),
        MacroMode::Steady { state } => {
            if !has_crisis {
                return Ok(Arc::new(hs_core::macroecon::SteadyMacro(*state)));
            }
            (vec![*state; months as usize], sp_default())
        }
        MacroMode::Historical { path, start } => {
            let pm = PathMacro::load_csv(path, *start)?;
            ((0..months).map(|m| *pm.state_at(Month(m))).collect(), sp_default())
        }
    };
    if has_crisis {
        overlay_crises(&mut states, scenario, &sp);
    }
    Ok(Arc::new(PathMacro::new(states, Month::ZERO)?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use hs_core::macroecon::{MacroSpec, Shock};

    fn stoch(name: &str) -> Scenario {
        Scenario {
            name: name.into(),
            years: 30,
            warmup_years: 5,
            macro_spec: MacroSpec { mode: MacroMode::Stochastic { params: StochasticParams::default() }, shocks: vec![] },
            ..Scenario::default()
        }
    }

    #[test]
    fn stochastic_path_is_identical_across_scenarios_and_has_downturns() {
        let ps = hs_core::params::ParamSet::new();
        let (a, b) = (stoch("a"), stoch("b"));
        let (ma, mb) = (realize(&a, 3, &ps).unwrap(), realize(&b, 3, &ps).unwrap());
        let mut downturn = 0;
        for m in 0..a.total_months() {
            assert_eq!(ma.state_at(Month(m)), mb.state_at(Month(m)), "month {m}");
            downturn += (ma.state_at(Month(m)).regime != Regime::Expansion) as u32;
        }
        assert!(downturn > 12, "a 35-year path has downturns: {downturn}");
        let other = realize(&a, 4, &ps).unwrap();
        assert!((0..60).any(|m| ma.state_at(Month(m)) != other.state_at(Month(m))), "different runs differ");
    }

    #[test]
    fn crisis_overlay_raises_unemployment_and_sets_regime() {
        let ps = hs_core::params::ParamSet::new();
        let mut s = Scenario { name: "c".into(), ..Scenario::default() };
        s.macro_spec.shocks.push(Shock { month: Month(24), kind: ShockKind::FinancialCrisis { severity: 1.0 } });
        let m = realize(&s, 0, &ps).unwrap();
        assert!(m.state_at(Month(10)).unemployment_rate < 0.05);
        assert!(m.state_at(Month(36)).unemployment_rate > 0.09);
        assert_eq!(m.state_at(Month(36)).regime, Regime::Crisis);
        assert!(m.state_at(Month(120)).unemployment_rate < 0.05);
    }
}
