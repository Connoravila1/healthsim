//! Metrics collection for one run: yearly [`YearMetrics`], per-person accumulators behind the
//! "left behind" [`GroupMetrics`], and the price-index normalisation.

use hs_core::care::{CareNeed, CareResult, ServiceLine};
use hs_core::employer::{Employer, SizeBand};
use hs_core::ids::PersonId;
use hs_core::macroecon::MacroState;
use hs_core::metrics::{GroupAttrs, GroupMetrics, GroupSpec, YearMetrics};
use hs_core::people::People;
use hs_core::sink::keys;
use hs_core::units::{Money, Month};
use hs_core::ctx::Ctx;

/// Per-person accumulators over the measured period (index = person id; people born after the start
/// of measurement are not members of any group).
#[derive(Clone, Debug, Default)]
struct PersonAcc {
    member: Vec<bool>,
    size: Vec<Option<SizeBand>>,
    person_months: Vec<u16>,
    insured_months: Vec<u16>,
    oop: Vec<i64>,
    income: Vec<i64>,
    forgone: Vec<u16>,
    bankrupt: Vec<u8>,
    died: Vec<bool>,
    attrib: Vec<f32>,
    dalys: Vec<f32>,
}

/// Collects everything a [`hs_core::metrics::RunResult`] needs.
#[derive(Clone, Debug)]
pub struct Collector {
    /// Finished measured years.
    pub years: Vec<YearMetrics>,
    cur: YearMetrics,
    acc: PersonAcc,
    measuring: bool,
    baseline_month: Month,
    price_base: Vec<f64>,
    /// Needs raised over the whole run, by service line.
    pub needs_total: u64,
}

impl Collector {
    /// A collector for a run.
    pub fn new() -> Collector {
        Collector {
            years: Vec::new(),
            cur: YearMetrics::new(0),
            acc: PersonAcc::default(),
            measuring: false,
            baseline_month: Month::ZERO,
            price_base: vec![1.0; ServiceLine::COUNT],
            needs_total: 0,
        }
    }

    /// Start measuring at `now` (first measured month): fix the group membership and the price-index base.
    pub fn begin_measurement(&mut self, people: &People, employers: &[Employer], price_index: &[f64], now: Month) {
        self.measuring = true;
        self.cur = YearMetrics::new(0);
        self.baseline_month = now;
        self.price_base = price_index.iter().map(|x| if *x > 0.0 { *x } else { 1.0 }).collect();
        let n = people.len();
        let a = &mut self.acc;
        a.member = (0..n).map(|i| people.alive[i]).collect();
        a.size = (0..n).map(|i| people.employment[i].employer().and_then(|e| employers.get(e.idx())).map(|e| e.size_band)).collect();
        a.person_months = vec![0; n];
        a.insured_months = vec![0; n];
        a.oop = vec![0; n];
        a.income = vec![0; n];
        a.forgone = vec![0; n];
        a.bankrupt = vec![0; n];
        a.died = vec![false; n];
        a.attrib = vec![0.0; n];
        a.dalys = vec![0.0; n];
    }

    /// `true` once measurement has begun.
    pub fn is_measuring(&self) -> bool {
        self.measuring
    }

    /// Record one month's need/result pairs.
    pub fn observe_care(&mut self, needs: &[CareNeed], results: &[CareResult]) {
        self.needs_total += needs.len() as u64;
        for (n, r) in needs.iter().zip(results) {
            self.cur.observe_care(n, r);
            if self.measuring {
                let i = n.person.idx();
                if self.acc.member.get(i).copied().unwrap_or(false) {
                    self.acc.oop[i] += r.payer_split.out_of_pocket.cents();
                    self.acc.forgone[i] += (!r.received) as u16;
                }
            }
        }
    }

    /// Record the month's macro state.
    pub fn observe_macro(&mut self, s: &MacroState) {
        self.cur.observe_macro(s);
    }

    /// Per-person monthly accumulation (after the month's events). `now` is the month just simulated.
    pub fn observe_people(&mut self, people: &People, now: Month, deaths: &[(PersonId, f32, f32)]) {
        if !self.measuring {
            return;
        }
        let a = &mut self.acc;
        for i in 0..a.member.len().min(people.len()) {
            if !a.member[i] || a.died[i] {
                continue;
            }
            if !people.alive[i] {
                continue;
            }
            let p = PersonId(i as u32);
            a.person_months[i] += 1;
            a.insured_months[i] += people.has_insurance(p, now) as u16;
            a.income[i] += people.income[i].cents() / 12;
            a.dalys[i] += people.disability[i] / 12.0;
            if people.last_bankruptcy[i] == Some(now) {
                a.bankrupt[i] += 1;
            }
        }
        for (p, attrib, yll) in deaths {
            let i = p.idx();
            if i < a.member.len() && a.member[i] {
                a.died[i] = true;
                a.attrib[i] = *attrib;
                a.dalys[i] += *yll;
            }
        }
    }

    /// Close a year. `snap` comes from the sink; measured years are kept, others dropped.
    pub fn close_year(&mut self, ctx: &Ctx, people: &People, employers: &[Employer], snap: &hs_core::sink::YearSnapshot, now: Month) {
        if !self.measuring {
            self.cur = YearMetrics::new(0);
            return;
        }
        let mut y = std::mem::replace(&mut self.cur, YearMetrics::new(self.years.len() as u32 + 1));
        y.year = self.years.len() as u32;
        y.observe_people(people, now);
        y.observe_employment(employers, people, now);
        y.apply_snapshot(snap);
        for (x, b) in y.price_index.iter_mut().zip(&self.price_base) {
            *x /= *b;
        }
        let _ = (ctx, keys::BIRTHS);
        y.finalize();
        self.years.push(y);
    }

    /// Normalise a price-index vector by the measurement base.
    pub fn normalise_index(&self, v: &mut [f64]) {
        for (x, b) in v.iter_mut().zip(&self.price_base) {
            *x /= *b;
        }
    }

    /// Group outcomes over the measured period.
    pub fn groups(&self, people: &People) -> Vec<GroupMetrics> {
        let a = &self.acc;
        let specs = GroupSpec::standard_set();
        let mut out: Vec<GroupMetrics> = specs.iter().cloned().map(GroupMetrics::new).collect();
        for i in 0..a.member.len().min(people.len()) {
            if !a.member[i] {
                continue;
            }
            let attrs = GroupAttrs::of(people, PersonId(i as u32), self.baseline_month).with_employer_size(a.size[i]);
            for (g, spec) in out.iter_mut().zip(&specs) {
                if !spec.matches(&attrs) {
                    continue;
                }
                g.people += 1;
                g.person_months += a.person_months[i] as u64;
                g.insured_person_months += a.insured_months[i] as u64;
                g.never_insured += (a.insured_months[i] == 0 && a.person_months[i] > 0) as u64;
                g.deaths += a.died[i] as u64;
                g.deaths_attributable_to_forgone_care += a.attrib[i] as f64;
                g.bankruptcies += a.bankrupt[i] as u64;
                g.forgone_episodes += a.forgone[i] as u64;
                g.dalys_lost += a.dalys[i] as f64;
                g.oop_total += Money::from_cents(a.oop[i]);
                g.income_total += Money::from_cents(a.income[i]);
                if people.alive[i] {
                    g.medical_debt_end += people.debt_medical[i];
                }
            }
        }
        for g in out.iter_mut() {
            g.finalize();
        }
        out
    }
}

impl Default for Collector {
    fn default() -> Self {
        Collector::new()
    }
}
