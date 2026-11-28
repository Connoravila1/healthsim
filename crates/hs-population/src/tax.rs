//! Approximate federal, state and payroll marginal tax rates.
//!
//! Marginal rate = federal bracket rate at the tax unit's taxable income
//! + employee payroll tax on the worker's own wages + the region's state rate.
//!
//! This is the rate that prices the employer tax exclusion (premiums paid
//! through a cafeteria plan avoid income tax and the employee payroll tax).
//!
//! Simplifications: ordinary income only (no capital gains, credits, AMT, phase-outs, itemising);
//! the state rate is a flat marginal rate per region above a small threshold; the 2024 schedule
//! is used throughout and not indexed over the run.

use hs_core::params::ParamSet;

/// Federal filing status of a tax unit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Filing {
    /// Single filer.
    Single,
    /// Married filing jointly.
    Joint,
    /// Head of household (unmarried with a dependent child).
    HeadOfHousehold,
}

impl Filing {
    const fn idx(self) -> usize {
        match self {
            Filing::Single => 0,
            Filing::Joint => 1,
            Filing::HeadOfHousehold => 2,
        }
    }
}

/// The resolved tax schedule (dollars).
#[derive(Clone, Debug)]
pub struct TaxSchedule {
    thresholds: [[f64; 7]; 3],
    rates: [f64; 7],
    std_deduction: [f64; 3],
    ss_rate: f64,
    ss_base: f64,
    medicare: f64,
    addl_medicare: f64,
    addl_threshold: [f64; 2],
    se_factor: f64,
    state_threshold: f64,
}

impl TaxSchedule {
    /// Read `population.tax.*`.
    pub fn from_params(p: &ParamSet) -> TaxSchedule {
        let th = |st: &str| -> [f64; 7] { std::array::from_fn(|i| p.get(&format!("population.tax.fed.{st}.threshold.{i}"))) };
        let sd = |st: &str| p.get(&format!("population.tax.fed.standard_deduction.{st}"));
        TaxSchedule {
            thresholds: [th("single"), th("joint"), th("hoh")],
            rates: std::array::from_fn(|i| p.get(&format!("population.tax.fed.rate.{i}"))),
            std_deduction: [sd("single"), sd("joint"), sd("hoh")],
            ss_rate: p.get("population.tax.fica.ss_rate"),
            ss_base: p.get("population.tax.fica.ss_wage_base"),
            medicare: p.get("population.tax.fica.medicare_rate"),
            addl_medicare: p.get("population.tax.fica.addl_medicare_rate"),
            addl_threshold: [
                p.get("population.tax.fica.addl_medicare_threshold_single"),
                p.get("population.tax.fica.addl_medicare_threshold_joint"),
            ],
            se_factor: p.get("population.tax.self_employment_factor"),
            state_threshold: p.get("population.tax.state_taxable_threshold"),
        }
    }

    /// Federal marginal rate for `income` (gross ordinary income of the unit, before the standard deduction).
    pub fn federal_marginal(&self, filing: Filing, income: f64) -> f64 {
        let f = filing.idx();
        let taxable = income - self.std_deduction[f];
        if taxable <= 0.0 {
            return 0.0;
        }
        let i = self.thresholds[f].iter().rposition(|t| taxable >= *t).unwrap_or(0);
        self.rates[i]
    }

    /// Marginal payroll tax on the worker's own wages: employee share of Social Security (up to the base)
    /// and Medicare, plus the additional Medicare tax above the threshold; the self-employed pay both
    /// halves of the combined rate on 92.35% of net earnings.
    pub fn payroll_marginal(&self, own_wage: f64, unit_wages: f64, filing: Filing, self_employed: bool) -> f64 {
        let thr = self.addl_threshold[(filing == Filing::Joint) as usize];
        let addl = if unit_wages > thr { self.addl_medicare } else { 0.0 };
        let ss = if own_wage < self.ss_base { self.ss_rate } else { 0.0 };
        if self_employed {
            (2.0 * (ss + self.medicare) * self.se_factor + addl).min(0.4)
        } else {
            ss + self.medicare + addl
        }
    }

    /// Total marginal rate: federal + payroll + state, capped at 0.6.
    pub fn marginal_rate(
        &self,
        filing: Filing,
        unit_income: f64,
        own_wage: f64,
        unit_wages: f64,
        self_employed: bool,
        state_rate: f64,
    ) -> f64 {
        let state = if unit_income > self.state_threshold { state_rate } else { 0.0 };
        let payroll = if own_wage > 0.0 { self.payroll_marginal(own_wage, unit_wages, filing, self_employed) } else { 0.0 };
        (self.federal_marginal(filing, unit_income) + payroll + state).clamp(0.0, 0.6)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn schedule() -> TaxSchedule {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../params/population");
        TaxSchedule::from_params(&ParamSet::load_dir(dir).unwrap())
    }

    #[test]
    fn brackets_match_2024_schedule() {
        let t = schedule();
        assert_eq!(t.federal_marginal(Filing::Single, 10_000.0), 0.0, "below the standard deduction");
        assert_eq!(t.federal_marginal(Filing::Single, 14_600.0 + 5_000.0), 0.10);
        assert_eq!(t.federal_marginal(Filing::Single, 14_600.0 + 30_000.0), 0.12);
        assert_eq!(t.federal_marginal(Filing::Single, 80_000.0), 0.22);
        assert_eq!(t.federal_marginal(Filing::Joint, 80_000.0), 0.12);
        assert_eq!(t.federal_marginal(Filing::Joint, 160_000.0), 0.22);
        assert_eq!(t.federal_marginal(Filing::HeadOfHousehold, 80_000.0), 0.12);
        assert_eq!(t.federal_marginal(Filing::Single, 1_000_000.0), 0.37);
    }

    #[test]
    fn payroll_and_totals() {
        let t = schedule();
        assert!((t.payroll_marginal(50_000.0, 50_000.0, Filing::Single, false) - 0.0765).abs() < 1e-9);
        assert!((t.payroll_marginal(200_000.0, 200_000.0, Filing::Single, false) - 0.0145).abs() < 1e-9);
        assert!((t.payroll_marginal(300_000.0, 300_000.0, Filing::Single, false) - 0.0235).abs() < 1e-9);
        let se = t.payroll_marginal(50_000.0, 50_000.0, Filing::Single, true);
        assert!(se > 0.13 && se < 0.15, "{se}");
        let m = t.marginal_rate(Filing::Single, 70_000.0, 70_000.0, 70_000.0, false, 0.05);
        assert!((m - (0.22 + 0.0765 + 0.05)).abs() < 1e-9);
        assert_eq!(t.marginal_rate(Filing::Single, 0.0, 0.0, 0.0, false, 0.05), 0.0);
    }
}
