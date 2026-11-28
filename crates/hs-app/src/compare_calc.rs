//! The arithmetic behind the Compare page, free of drawing: paired changes of the
//! headline metrics (compared minus reference), plain-language labels, US-scale figures,
//! the generated summary sentences, and the shares drawn in the spending and group charts.

use crate::analysis::{group_digits, group_kind, Better, Fmt, GroupKind, GroupMetric, Reduction, ResultSet};
use crate::io::Res;
use hs_core::metrics::Summary;
use std::collections::BTreeMap;

/// The population the calibration targets are scaled to (NHE 2019 tables use 331.3 million).
pub const US_POPULATION: f64 = 331.0e6;

/// A headline metric as the Compare page names it.
#[derive(Clone, Copy, Debug)]
pub struct Plain {
    /// Everyday name.
    pub label: &'static str,
    /// What the number counts, in small type under the figure.
    pub unit: &'static str,
    /// Number format.
    pub fmt: Fmt,
    /// Which direction is better.
    pub better: Better,
}

/// The plain-language description of a headline key; `None` for any other metric.
pub fn plain(key: &str) -> Option<Plain> {
    let (label, unit, fmt, better) = match key {
        "spending_per_capita" => ("Spending per person", "dollars per person per year", Fmt::Dollars, Better::Neutral),
        "uninsured_rate" => ("People without insurance", "share of people", Fmt::Rate, Better::Lower),
        "deaths_attributable_to_forgone_care.per_100k" => ("Deaths from care not received", "per 100,000 people per year", Fmt::Number, Better::Lower),
        "medical_bankruptcies.per_100k" => ("Medical bankruptcies", "per 100,000 people per year", Fmt::Number, Better::Lower),
        "dalys_lost.per_100k" => ("Healthy years lost", "years (DALYs) per 100,000 people per year", Fmt::Number, Better::Lower),
        "admin_share" => ("Spent on administration", "share of all health spending", Fmt::Rate, Better::Lower),
        "forgone.total.per_100k" => ("Care needs left unmet", "needs forgone per 100,000 people per year", Fmt::Number, Better::Lower),
        "medical_debt_outstanding" => ("Medical debt", "dollars per person, end of year", Fmt::Dollars, Better::Lower),
        _ => return None,
    };
    Some(Plain { label, unit, fmt, better })
}

/// One run's value of a headline metric after reducing its years. Medical debt is a total over the
/// simulated people, so it is divided by the population to be a per-person figure.
pub fn run_value(set: &ResultSet, run: usize, key: &str, red: Reduction) -> Option<f64> {
    let m = set.per_run.get(run)?;
    let flow = crate::analysis::metric_info(key).flow;
    let v = red.apply(m.get(key)?, flow)?;
    if key == "medical_debt_outstanding" {
        let pop = red.apply(m.get("population")?, false)?;
        return if pop > 0.0 { Some(v / pop) } else { None };
    }
    Some(v)
}

/// Which way a change points for a metric.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// Moves in the better direction, outside run-to-run noise.
    Better,
    /// Moves in the worse direction, outside run-to-run noise.
    Worse,
    /// The paired 90% range includes zero.
    Noise,
    /// Outside noise, but the metric has no better direction.
    NoDirection,
}

/// Compared minus reference over runs paired by seed.
#[derive(Clone, Copy, Debug)]
pub struct Change {
    /// Number of run pairs.
    pub pairs: usize,
    /// Mean of the reference over the pairs.
    pub reference: f64,
    /// Mean of the compared set over the pairs.
    pub other: f64,
    /// Distribution of the per-pair difference (compared minus reference).
    pub diff: Summary,
    /// The p5 to p95 range of the difference excludes zero.
    pub excludes_zero: bool,
}

impl Change {
    /// Build from per-pair values; `None` when there are none.
    pub fn from_pairs(reference: &[f64], other: &[f64]) -> Option<Change> {
        let n = reference.len().min(other.len());
        if n == 0 {
            return None;
        }
        let d: Vec<f64> = (0..n).map(|i| other[i] - reference[i]).collect();
        let diff = Summary::from_samples(&d)?;
        let mean = |v: &[f64]| v[..n].iter().sum::<f64>() / n as f64;
        Some(Change { pairs: n, reference: mean(reference), other: mean(other), diff, excludes_zero: diff.p5 > 0.0 || diff.p95 < 0.0 })
    }

    /// Better, worse, or neither.
    pub fn verdict(&self, better: Better) -> Verdict {
        if !self.excludes_zero {
            return Verdict::Noise;
        }
        match (better, self.diff.mean < 0.0) {
            (Better::Neutral, _) => Verdict::NoDirection,
            (Better::Lower, true) | (Better::Higher, false) => Verdict::Better,
            _ => Verdict::Worse,
        }
    }

    /// log2 of compared over reference for the mean, p5 and p95 (so doubling is +1 and halving is -1), on the scale of the
    /// average reference. `None` when either average is zero or negative. A range end that reaches zero or below is minus infinity.
    pub fn log_ratio(&self) -> Option<(f64, f64, f64)> {
        let r = self.reference;
        if !(r > 0.0 && self.other > 0.0 && r.is_finite() && self.other.is_finite()) {
            return None;
        }
        let l = |d: f64| {
            let v = (r + d) / r;
            if v > 0.0 { v.log2() } else { f64::NEG_INFINITY }
        };
        Some((l(self.diff.mean), l(self.diff.p5), l(self.diff.p95)))
    }

    /// Mean, p5 and p95 of the difference as a percentage of the reference; `None` when the reference is zero.
    pub fn percent(&self) -> Option<(f64, f64, f64)> {
        let r = self.reference.abs();
        if r < 1e-9 {
            return None;
        }
        Some((self.diff.mean / r * 100.0, self.diff.p5 / r * 100.0, self.diff.p95 / r * 100.0))
    }
}

/// Paired change of one headline metric (compared minus reference), runs matched by index and checked by seed.
pub fn change(reference: &ResultSet, other: &ResultSet, key: &str, red: Reduction) -> Res<Change> {
    let by: BTreeMap<u32, usize> = other.runs.iter().enumerate().map(|(i, r)| (r.run_index, i)).collect();
    let (mut a, mut b) = (Vec::new(), Vec::new());
    for (ia, ra) in reference.runs.iter().enumerate() {
        let Some(&ib) = by.get(&ra.run_index) else { continue };
        if ra.seed != other.runs[ib].seed {
            return Err(format!(
                "run {} has seed {} in {} but {} in {}: paired comparison needs the same seed",
                ra.run_index, ra.seed, reference.name, other.runs[ib].seed, other.name
            ));
        }
        if let (Some(x), Some(y)) = (run_value(reference, ia, key, red), run_value(other, ib, key, red)) {
            a.push(x);
            b.push(y);
        }
    }
    Change::from_pairs(&a, &b).ok_or_else(|| "no runs in common".into())
}

// ---------------------------------------------------------------------------
// The difference chart's axis
// ---------------------------------------------------------------------------

/// Axis steps (as ratios of compared to reference) the difference chart can end on.
const RATIO_STEPS: [f64; 13] = [1.25, 1.5, 2.0, 4.0, 10.0, 20.0, 40.0, 100.0, 200.0, 1000.0, 1e4, 1e5, 1e6];

/// The half-width of the shared log axis and its tick ratios (largest first), for the largest extents of each
/// row in log2 units. The axis ends on a round ratio at or beyond every finite extent; ticks are spaced so labels do not touch.
pub fn ratio_axis(extents: &[f64]) -> (f64, Vec<f64>) {
    let max = extents.iter().copied().filter(|x| x.is_finite()).fold(0.0, f64::max);
    let cap = RATIO_STEPS.iter().copied().find(|s| s.log2() >= max * (1.0 - 1e-9)).unwrap_or(RATIO_STEPS[RATIO_STEPS.len() - 1]);
    let cap = if extents.iter().any(|x| x.is_finite()) { cap } else { 4.0 };
    let unit = 0.28 * cap.ln();
    let mut ticks: Vec<f64> = Vec::new();
    for t in RATIO_STEPS.iter().rev().copied().filter(|t| *t <= cap) {
        let last = ticks.last().copied().unwrap_or(f64::INFINITY);
        if t.ln() >= unit && (last.ln() - t.ln() >= unit || ticks.is_empty()) {
            ticks.push(t);
        }
    }
    (cap.log2(), ticks)
}

/// A tick label: "\u{d7}4" for a ratio above one, "\u{f7}4" below.
pub fn ratio_label(t: f64, up: bool) -> String {
    format!("{}{t}", if up { "\u{d7}" } else { "\u{f7}" })
}

/// A signed percentage for a label: "\u{2212}47%", "+3.2%".
pub fn percent_text(v: f64) -> String {
    if !v.is_finite() {
        return "n/a".into();
    }
    let a = v.abs();
    let body = if a >= 10.0 { format!("{a:.0}") } else { format!("{a:.1}") };
    let sign = if v < 0.0 && !body.trim_matches(['0', '.']).is_empty() { "\u{2212}" } else if v > 0.0 { "+" } else { "" };
    format!("{sign}{body}%")
}

// ---------------------------------------------------------------------------
// Rounded figures for sentences
// ---------------------------------------------------------------------------

/// `x` rounded to `n` significant figures.
pub fn round_sig(x: f64, n: i32) -> f64 {
    if x == 0.0 || !x.is_finite() {
        return x;
    }
    let p = 10f64.powi(n - 1 - x.abs().log10().floor() as i32);
    (x * p).round() / p
}

/// Dollars at three significant figures: "$1,240".
pub fn dollars_text(x: f64) -> String {
    let r = round_sig(x.abs(), 3);
    if r < 10.0 { format!("${r:.2}") } else { format!("${}", group_digits(r)) }
}

/// A count of people or events at two significant figures: "30 million", "6,200".
pub fn count_text(x: f64) -> String {
    let r = round_sig(x.abs(), 2);
    if r >= 1e6 {
        let m = r / 1e6;
        if (m - m.round()).abs() < 1e-9 { format!("{} million", m.round() as i64) } else { format!("{m:.1} million") }
    } else {
        group_digits(r)
    }
}

/// Percentage points of a share difference: "9.1", or "0.52" below one point.
pub fn points_text(share_diff: f64) -> String {
    let p = share_diff.abs() * 100.0;
    if p >= 1.0 { format!("{p:.1}") } else { format!("{:.2}", p.max(0.01)) }
}

/// How a reduction reads in a sentence.
fn per_period(red: Reduction) -> &'static str {
    match red {
        Reduction::Final | Reduction::Mean => "a year",
        Reduction::Sum => "in total over the whole period",
    }
}

fn less_more(v: f64) -> &'static str {
    if v < 0.0 { "less" } else { "more" }
}

fn fewer_more(v: f64) -> &'static str {
    if v < 0.0 { "fewer" } else { "more" }
}

/// The 90% range of a difference as two unsigned magnitudes with the word that follows them: "$900 to $1,600 less".
fn range_dollars(c: &Change) -> String {
    let (lo, hi) = (c.diff.p5, c.diff.p95);
    if c.excludes_zero {
        let (a, b) = if c.diff.mean < 0.0 { (hi.abs(), lo.abs()) } else { (lo.abs(), hi.abs()) };
        let r = |x: f64| round_sig(x, 2);
        format!("{} to {} {}", dollars_text(r(a)), dollars_text(r(b)), less_more(c.diff.mean))
    } else {
        format!("{} {} to {} {}", dollars_text(round_sig(lo, 2)), less_more(lo), dollars_text(round_sig(hi, 2)), less_more(hi))
    }
}

/// The generated paragraph comparing `other` with `reference`: one sentence per headline outcome. A direction is
/// claimed only when the paired 90% range excludes zero; otherwise the sentence says the difference is within noise.
/// `get` returns the paired change of a headline key.
pub fn summary_sentences(other: &str, reference: &str, red: Reduction, get: impl Fn(&str) -> Option<Change>) -> Vec<String> {
    let mut out = Vec::new();
    let mut named = false;
    let per = per_period(red);
    let per_person = if red == Reduction::Sum { "per person over the whole period" } else { "per person per year" };
    if let Some(c) = get("spending_per_capita") {
        if c.excludes_zero {
            out.push(format!(
                "{other} costs {} {} {per_person} than {reference} (90% of paired runs: {}).",
                dollars_text(c.diff.mean),
                less_more(c.diff.mean),
                range_dollars(&c)
            ));
            named = true;
        } else {
            out.push(format!("{other} and {reference} cost about the same {per_person}: the difference is within run-to-run noise (90% of paired runs: {}).", range_dollars(&c)));
        }
    }
    let who = if named { "It".to_string() } else { other.to_string() };
    if let Some(c) = get("uninsured_rate") {
        if c.excludes_zero {
            let people = count_text(c.diff.mean.abs() * US_POPULATION);
            out.push(format!("{who} leaves {} percentage points {} people uninsured: about {people} people at US scale.", points_text(c.diff.mean), fewer_more(c.diff.mean)));
        } else {
            out.push("The difference in the share of people without insurance is within run-to-run noise.".into());
        }
    }
    let scaled = |key: &str| get(key).map(|c| (c, c.diff.mean * US_POPULATION / 100_000.0));
    if let Some((c, n)) = scaled("deaths_attributable_to_forgone_care.per_100k") {
        if c.excludes_zero {
            out.push(format!("About {} {} deaths {per} from care not received, at US scale.", count_text(n), fewer_more(n)));
        } else {
            out.push("The difference in deaths from care not received is within run-to-run noise.".into());
        }
    }
    if let Some((c, n)) = scaled("medical_bankruptcies.per_100k") {
        if c.excludes_zero {
            out.push(format!("About {} {} medical bankruptcies {per}, at US scale.", count_text(n), fewer_more(n)));
        } else {
            out.push("The difference in medical bankruptcies is within run-to-run noise.".into());
        }
    }
    if let Some(c) = get("admin_share") {
        if c.excludes_zero {
            out.push(format!("Administration takes {} percentage points {} of every dollar spent.", points_text(c.diff.mean), less_more(c.diff.mean)));
        } else {
            out.push("The difference in the share spent on administration is within run-to-run noise.".into());
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Spending by payer
// ---------------------------------------------------------------------------

/// Spending per person by who pays, plus the public budget lines.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PayerShares {
    /// Public programs.
    pub public: f64,
    /// Private insurance.
    pub private: f64,
    /// Paid by patients.
    pub out_of_pocket: f64,
    /// Charity and unpaid bills.
    pub other: f64,
    /// Government spending per person.
    pub government: f64,
    /// Health taxes per person.
    pub taxes: f64,
}

impl PayerShares {
    /// The four payers added up.
    pub fn total(&self) -> f64 {
        self.public + self.private + self.out_of_pocket + self.other
    }
}

/// Per-person spending by payer for a result set under a reduction (flows are totals over years for `Sum`).
pub fn payer_shares(set: &ResultSet, red: Reduction) -> Option<PayerShares> {
    let pop = set.summary("population", red)?.mean;
    if pop <= 0.0 {
        return None;
    }
    let pp = |k: &str| set.summary(k, red).map(|s| s.mean / pop);
    Some(PayerShares {
        public: pp("spending_public")?,
        private: pp("spending_private_insurance")?,
        out_of_pocket: pp("spending_oop")?,
        other: pp("spending_charity").unwrap_or(0.0) + pp("spending_uncompensated").unwrap_or(0.0),
        government: pp("government_spending").unwrap_or(0.0),
        taxes: pp("health_taxes").unwrap_or(0.0),
    })
}

// ---------------------------------------------------------------------------
// Groups
// ---------------------------------------------------------------------------

/// How people are split in the "who is affected" charts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Split {
    /// Income fifths.
    #[default]
    Income,
    /// Age bands.
    Age,
}

impl Split {
    /// Prefix of the group labels.
    fn prefix(self) -> &'static str {
        match self {
            Split::Income => "income ",
            Split::Age => "age ",
        }
    }
}

/// `(category, value)` per group of this split for one result set; the uninsured share is `1 - coverage`.
/// Empty when the set has no such groups.
pub fn group_values(set: &ResultSet, split: Split, metric: GroupMetric, uninsured: bool) -> Vec<(String, f64)> {
    set.groups
        .iter()
        .filter(|g| group_kind(&g.spec) == GroupKind::Single && g.label.starts_with(split.prefix()))
        .filter_map(|g| {
            let v = g.stats.get(metric.index())?.as_ref()?.mean;
            Some((g.label[split.prefix().len()..].to_string(), if uninsured { 1.0 - v } else { v }))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ch(mean: f64, p5: f64, p95: f64, reference: f64) -> Change {
        let diff = Summary { n: 10, mean, min: p5, p5, p50: mean, p95, max: p95 };
        Change { pairs: 10, reference, other: reference + mean, diff, excludes_zero: p5 > 0.0 || p95 < 0.0 }
    }

    #[test]
    fn a_direction_needs_a_range_that_excludes_zero() {
        let sure = ch(-5.0, -8.0, -2.0, 100.0);
        let unsure = ch(-5.0, -8.0, 3.0, 100.0);
        assert_eq!(sure.verdict(Better::Lower), Verdict::Better);
        assert_eq!(sure.verdict(Better::Higher), Verdict::Worse);
        assert_eq!(sure.verdict(Better::Neutral), Verdict::NoDirection);
        assert_eq!(unsure.verdict(Better::Lower), Verdict::Noise);
        assert_eq!(ch(5.0, 2.0, 8.0, 100.0).verdict(Better::Lower), Verdict::Worse);
    }

    #[test]
    fn pairs_give_compared_minus_reference() {
        let c = Change::from_pairs(&[10.0, 20.0, 30.0], &[7.0, 15.0, 26.0]).unwrap();
        assert_eq!(c.pairs, 3);
        assert!((c.diff.mean + 4.0).abs() < 1e-12);
        assert_eq!((c.reference, c.other), (20.0, 16.0));
        assert!(c.excludes_zero);
        let (m, lo, hi) = c.percent().unwrap();
        assert!((m + 20.0).abs() < 1e-9 && lo < m && hi > m);
        assert!(Change::from_pairs(&[], &[]).is_none());
        assert!(Change::from_pairs(&[0.0, 0.0], &[1.0, 2.0]).unwrap().percent().is_none());
    }

    #[test]
    fn ratios_map_to_a_symmetric_log_scale() {
        let (m, lo, hi) = ch(100.0, 50.0, 150.0, 100.0).log_ratio().unwrap();
        assert!((m - 1.0).abs() < 1e-12, "doubling is +1");
        assert!((lo - 1.5f64.log2()).abs() < 1e-12 && (hi - 2.5f64.log2()).abs() < 1e-12);
        let (m, _, _) = ch(-50.0, -60.0, -40.0, 100.0).log_ratio().unwrap();
        assert!((m + 1.0).abs() < 1e-12, "halving is -1");
        // Equal factors up and down are equally far from zero.
        let up = ch(300.0, 300.0, 300.0, 100.0).log_ratio().unwrap().0;
        let down = ch(-75.0, -75.0, -75.0, 100.0).log_ratio().unwrap().0;
        assert!((up + down).abs() < 1e-12);
        // A range reaching zero is cut off at minus infinity; a zero or negative value has no ratio.
        assert_eq!(ch(-60.0, -100.0, -20.0, 100.0).log_ratio().unwrap().1, f64::NEG_INFINITY);
        assert!(ch(5.0, 1.0, 9.0, 0.0).log_ratio().is_none());
        assert!(ch(-100.0, -110.0, -90.0, 100.0).log_ratio().is_none());
    }

    #[test]
    fn the_ratio_axis_ends_on_a_round_ratio_with_spaced_ticks() {
        let (cap, ticks) = ratio_axis(&[0.4, 2.9, 1.0]);
        assert!((cap - 10f64.log2()).abs() < 1e-12);
        assert_eq!(ticks, vec![10.0, 4.0, 2.0]);
        assert_eq!(ratio_axis(&[0.5, f64::INFINITY]).1, vec![1.5, 1.25]);
        assert_eq!(ratio_axis(&[]).1, vec![4.0, 2.0]);
        assert_eq!(ratio_label(4.0, true), "\u{d7}4");
        assert_eq!(ratio_label(1.5, false), "\u{f7}1.5");
    }

    #[test]
    fn numbers_are_rounded_for_reading() {
        assert_eq!(dollars_text(-1243.7), "$1,240");
        assert_eq!(dollars_text(897.3), "$897");
        assert_eq!(count_text(30.1e6), "30 million");
        assert_eq!(count_text(3.14e6), "3.1 million");
        assert_eq!(count_text(6213.0), "6,200");
        assert_eq!(count_text(-84.0), "84");
        assert_eq!(points_text(-0.0912), "9.1");
        assert_eq!(points_text(0.0052), "0.52");
        assert_eq!(percent_text(-47.13), "\u{2212}47%");
        assert_eq!(percent_text(3.24), "+3.2%");
        assert_eq!(percent_text(0.0), "0.0%");
    }

    fn get(key: &str) -> Option<Change> {
        Some(match key {
            "spending_per_capita" => ch(-1240.0, -1600.0, -900.0, 12_000.0),
            "uninsured_rate" => ch(-0.091, -0.10, -0.08, 0.1),
            "deaths_attributable_to_forgone_care.per_100k" => ch(-1.87, -2.5, -1.2, 5.0),
            "medical_bankruptcies.per_100k" => ch(-12.0, -30.0, 4.0, 40.0),
            "admin_share" => ch(-0.062, -0.07, -0.05, 0.15),
            _ => return None,
        })
    }

    #[test]
    fn sentences_scale_to_the_us_and_round() {
        let s = summary_sentences("Single payer", "Current US", Reduction::Final, get);
        assert_eq!(s.len(), 5);
        assert_eq!(s[0], "Single payer costs $1,240 less per person per year than Current US (90% of paired runs: $900 to $1,600 less).");
        assert_eq!(s[1], "It leaves 9.1 percentage points fewer people uninsured: about 30 million people at US scale.");
        // 1.87 per 100,000 x 331 million / 100,000 = 6,190 deaths.
        assert_eq!(s[2], "About 6,200 fewer deaths a year from care not received, at US scale.");
        assert!(s[4].contains("6.2 percentage points less"));
    }

    #[test]
    fn a_range_through_zero_claims_no_direction() {
        let s = summary_sentences("Single payer", "Current US", Reduction::Final, get);
        assert!(s[3].contains("within run-to-run noise"));
        assert!(!s[3].contains("fewer") && !s[3].contains("more"));
        let none = |k: &str| get(k).map(|c| ch(c.diff.mean, -c.diff.mean.abs(), c.diff.mean.abs(), c.reference));
        let s = summary_sentences("Single payer", "Current US", Reduction::Final, none);
        assert_eq!(s.len(), 5);
        assert!(s.iter().all(|t| t.contains("within run-to-run noise")));
        assert!(s[1..].iter().all(|t| !t.contains("less") && !t.contains("fewer")));
        // With no direction in the first sentence the second names the system again.
        assert!(s[1].starts_with("The difference"));
    }

    #[test]
    fn increases_and_totals_over_years_read_correctly() {
        let up = |k: &str| get(k).map(|c| ch(-c.diff.mean, -c.diff.p95, -c.diff.p5, c.reference));
        let s = summary_sentences("Free market", "Current US", Reduction::Sum, up);
        assert!(s[0].starts_with("Free market costs $1,240 more per person over the whole period than Current US"));
        assert!(s[0].contains("$900 to $1,600 more"));
        assert!(s[1].contains("more people uninsured"));
        assert!(s[2].contains("more deaths in total over the whole period"));
    }

    #[test]
    fn group_labels_split_by_prefix() {
        assert_eq!(Split::Income.prefix(), "income ");
        assert_eq!("age 18-34"[Split::Age.prefix().len()..], *"18-34");
    }
}
