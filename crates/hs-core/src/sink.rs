//! The metrics and event sink passed to domain crates through [`Ctx`](crate::ctx::Ctx).
//!
//! A [`Sink`] is owned by one run and used by one thread at a time: the main
//! loop of a run is single-threaded, and runs execute in parallel at the top
//! level, each with its own `Ctx` and `Sink` (no globals, no locks). If a
//! domain crate parallelises inside a month with rayon, it should collect
//! per-thread results and write them to the sink afterwards, in a
//! deterministic order.
//!
//! The sink holds
//! * **counters** (sums over the current year, reset by [`Sink::close_year`]),
//! * **gauges** (latest value, e.g. number of providers),
//! * the **price index** per service line,
//! * **life events** for sampled people only, and
//! * the **market history**.
//!
//! Counter and gauge names are the constants in [`keys`] so that independent
//! crates agree; [`YearMetrics::apply_snapshot`](crate::metrics::YearMetrics::apply_snapshot)
//! reads them.

use crate::care::ServiceLine;
use crate::enterprise::{CapabilityKind, Enterprise, ExitReason};
use crate::ids::{EnterpriseId, PersonId};
use crate::metrics::{CapabilityAppearance, LifeEvent, MarketEventKind, LifeEventKind, LifeHistory, MarketEvent, MarketHistory, PricePoint};
use crate::people::People;
use crate::rng::hash_combine;
use crate::units::{Money, Month};
use std::collections::{BTreeMap, BTreeSet};

/// Standard counter and gauge names.
///
/// *Counters* are summed over a year with [`Sink::add`] / [`Sink::add_money`]
/// (money in cents). *Gauges* are set with [`Sink::set_gauge`].
pub mod keys {
    /// Counter: deaths from all causes.
    pub const DEATHS_TOTAL: &str = "deaths.total";
    /// Counter: expected deaths attributable to forgone or delayed care (fractional).
    pub const DEATHS_ATTRIBUTABLE: &str = "deaths.attributable_to_forgone_care";
    /// Counter: DALYs lost.
    pub const DALYS_LOST: &str = "dalys.lost";
    /// Counter: bankruptcy filings attributed to medical debt.
    pub const BANKRUPTCIES_MEDICAL: &str = "bankruptcies.medical";
    /// Counter (cents): premiums collected.
    pub const PREMIUMS_COLLECTED: &str = "premiums.collected";
    /// Counter (cents): charity spending including hospital charity care.
    pub const CHARITY_SPEND: &str = "charity.spend";
    /// Counter (cents): crowdfunding raised.
    pub const CROWDFUNDING_RAISED: &str = "crowdfunding.raised";
    /// Counter (cents): government health spending.
    pub const GOVERNMENT_SPEND: &str = "government.spend";
    /// Counter (cents): taxes collected for health.
    pub const HEALTH_TAXES: &str = "government.health_taxes";
    /// Counter (cents): wages paid to employees.
    pub const WAGES_TOTAL: &str = "labor.wages_total";
    /// Counter (cents): employer spending on employee health benefits (premium contributions and self-insured claims).
    pub const EMPLOYER_HEALTH_COST: &str = "labor.employer_health_cost";
    /// Counter (cents): administrative cost borne by providers beyond per-episode attribution.
    pub const ADMIN_PROVIDER: &str = "admin.provider_billing";
    /// Counter (cents): administrative cost borne by insurers and public payers beyond per-episode attribution.
    pub const ADMIN_INSURER: &str = "admin.insurer";
    /// Counter (cents): valued consumer time cost beyond per-episode attribution.
    pub const ADMIN_CONSUMER_TIME: &str = "admin.consumer_time";
    /// Counter: employers that dropped coverage this year.
    pub const ESI_EMPLOYERS_DROPPING: &str = "esi.employers_dropping";
    /// Counter (cents): premium contributions paid by workers for employer coverage.
    pub const ESI_WORKER_PREMIUMS: &str = "esi.worker_premiums";
    /// Counter: workers who declined a better-paying move because of coverage (job lock).
    pub const JOB_LOCK_DECLINED_MOVES: &str = "esi.job_lock_declined_moves";
    /// Gauge: the market crate's running estimate of the share of premium increases
    /// passed through to wages, `0..=1`.
    pub const WAGE_PASS_THROUGH: &str = "gauge.wage_pass_through";
    /// Counter: births.
    pub const BIRTHS: &str = "births";
    /// Gauge: insured people with inadequate coverage at year end.
    pub const UNDERINSURED: &str = "gauge.underinsured";
    /// Gauge: active providers.
    pub const PROVIDERS: &str = "gauge.providers";
    /// Gauge: active product firms.
    pub const FIRMS: &str = "gauge.firms";
    /// Gauge: products on the market.
    pub const PRODUCTS: &str = "gauge.products";
}

/// Deterministic hash-based sampling of the people whose life events are kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LifeSampler {
    seed: u64,
    threshold: u64,
}

impl LifeSampler {
    /// Keep roughly `sample` people out of `population` (each person is
    /// selected independently with probability `sample / population`, by
    /// hash of `(seed, id)`, so the set is the same in every scenario with the same
    /// seed and newborns are covered too).
    pub fn new(seed: u64, sample: u32, population: u32) -> Self {
        let p = if population == 0 { 0.0 } else { (sample as f64 / population as f64).min(1.0) };
        let threshold = if p >= 1.0 { u64::MAX } else { (p * u64::MAX as f64) as u64 };
        LifeSampler { seed: hash_combine(seed, 0x6c696665), threshold }
    }
    /// `true` if this person's events are recorded.
    #[inline]
    pub fn contains(&self, p: PersonId) -> bool {
        hash_combine(self.seed, p.raw()) <= self.threshold
    }
}

/// What the sink hands over at the end of each year.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct YearSnapshot {
    /// Counters summed over the year.
    pub counters: BTreeMap<&'static str, f64>,
    /// Gauges as of year end.
    pub gauges: BTreeMap<&'static str, f64>,
    /// Price index per service line at year end (empty or length [`ServiceLine::COUNT`]).
    pub price_index: Vec<f64>,
}

/// Collects counters, gauges, sampled life events and market history for one run.
#[derive(Clone, Debug)]
pub struct Sink {
    sampler: LifeSampler,
    counters: BTreeMap<&'static str, f64>,
    gauges: BTreeMap<&'static str, f64>,
    price_index: Vec<f64>,
    life: BTreeMap<PersonId, Vec<LifeEvent>>,
    market: MarketHistory,
    seen_capabilities: BTreeSet<CapabilityKind>,
}

impl Sink {
    /// A sink sampling about `life_sample` of `population` people for life histories.
    pub fn new(seed: u64, life_sample: u32, population: u32) -> Self {
        Sink {
            sampler: LifeSampler::new(seed, life_sample, population),
            counters: BTreeMap::new(),
            gauges: BTreeMap::new(),
            price_index: vec![1.0; ServiceLine::COUNT],
            life: BTreeMap::new(),
            market: MarketHistory::default(),
            seen_capabilities: BTreeSet::new(),
        }
    }

    /// Add to a counter.
    #[inline]
    pub fn add(&mut self, key: &'static str, amount: f64) {
        *self.counters.entry(key).or_insert(0.0) += amount;
    }

    /// Add one to a counter.
    #[inline]
    pub fn incr(&mut self, key: &'static str) {
        self.add(key, 1.0);
    }

    /// Add money (cents) to a counter.
    #[inline]
    pub fn add_money(&mut self, key: &'static str, amount: Money) {
        self.add(key, amount.cents() as f64);
    }

    /// Current counter value this year.
    pub fn counter(&self, key: &str) -> f64 {
        self.counters.get(key).copied().unwrap_or(0.0)
    }

    /// Set a gauge (latest value wins).
    pub fn set_gauge(&mut self, key: &'static str, value: f64) {
        self.gauges.insert(key, value);
    }

    /// Current gauge value.
    pub fn gauge(&self, key: &str) -> f64 {
        self.gauges.get(key).copied().unwrap_or(0.0)
    }

    /// Set the price index of one service line (1.0 = start of measurement).
    pub fn set_price_index(&mut self, service: ServiceLine, value: f64) {
        self.price_index[service.index()] = value;
    }

    /// The current price index vector.
    pub fn price_index(&self) -> &[f64] {
        &self.price_index
    }

    /// Append the current price index to the market history's price paths.
    pub fn record_price_point(&mut self, month: Month) {
        self.market.price_paths.push(PricePoint { month, index: self.price_index.clone() });
    }

    /// Take the year's counters (resetting them) together with gauges and the price index.
    pub fn close_year(&mut self) -> YearSnapshot {
        YearSnapshot {
            counters: std::mem::take(&mut self.counters),
            gauges: self.gauges.clone(),
            price_index: self.price_index.clone(),
        }
    }

    /// `true` if events for this person are being recorded.
    #[inline]
    pub fn is_sampled(&self, person: PersonId) -> bool {
        self.sampler.contains(person)
    }

    /// Record a life event for a sampled person; `detail` is only evaluated
    /// when the person is sampled, so formatting costs nothing otherwise.
    pub fn life_event_with(
        &mut self,
        person: PersonId,
        month: Month,
        kind: LifeEventKind,
        amount: Option<Money>,
        detail: impl FnOnce() -> String,
    ) {
        if self.sampler.contains(person) {
            self.life.entry(person).or_default().push(LifeEvent { month, kind, detail: detail(), amount });
        }
    }

    /// Record a life event with a fixed description (see [`life_event_with`](Sink::life_event_with)).
    pub fn life_event(&mut self, person: PersonId, month: Month, kind: LifeEventKind, detail: &str, amount: Option<Money>) {
        self.life_event_with(person, month, kind, amount, || detail.to_string());
    }

    /// Record a market event.
    pub fn market_event(&mut self, event: MarketEvent) {
        self.market.events.push(event);
    }

    /// Record an enterprise's founding with its business model in words, plus a
    /// `CapabilityFirstAppearance` event (and `first_appearances` entry) for every
    /// capability kind not seen before in this run.
    pub fn enterprise_founded(&mut self, month: Month, e: &Enterprise) {
        let description = e.model.describe();
        self.market_event(MarketEvent {
            month,
            kind: MarketEventKind::EnterpriseFounded,
            firm: None,
            product: None,
            provider: None,
            enterprise: Some(e.id),
            model: Some(e.model.clone()),
            capability: None,
            description: description.clone(),
            spec: None,
        });
        for kind in e.model.capability_kinds() {
            if self.seen_capabilities.insert(kind) {
                self.market.first_appearances.push(CapabilityAppearance {
                    capability: kind,
                    month,
                    enterprise: e.id,
                    description: description.clone(),
                });
                self.market_event(MarketEvent {
                    month,
                    kind: MarketEventKind::CapabilityFirstAppearance,
                    firm: None,
                    product: None,
                    provider: None,
                    enterprise: Some(e.id),
                    model: None,
                    capability: Some(kind),
                    description: format!("first appearance of {kind:?}: {description}"),
                    spec: None,
                });
            }
        }
    }

    /// Record an enterprise exit.
    pub fn enterprise_exited(&mut self, month: Month, id: EnterpriseId, reason: ExitReason, model_description: &str) {
        self.market_event(MarketEvent {
            month,
            kind: MarketEventKind::EnterpriseExited,
            firm: None,
            product: None,
            provider: None,
            enterprise: Some(id),
            model: None,
            capability: None,
            description: format!("{id} exited ({reason:?}): {model_description}"),
            spec: None,
        });
    }

    /// The market history so far.
    pub fn market_history(&self) -> &MarketHistory {
        &self.market
    }

    /// Finish: sorted life histories (with demographics from `people`) and the market history.
    pub fn finish(self, people: &People) -> (Vec<LifeHistory>, MarketHistory) {
        let histories = self
            .life
            .into_iter()
            .map(|(person, mut events)| {
                events.sort_by_key(|e| e.month);
                LifeHistory {
                    person,
                    birth_month: people.birth_month[person.idx()],
                    sex: people.sex[person.idx()],
                    events,
                }
            })
            .collect();
        (histories, self.market)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::RegionId;
    use crate::people::{NewPerson, Sex};

    #[test]
    fn counters_gauges_and_year_close() {
        let mut s = Sink::new(1, 0, 100);
        s.add(keys::DEATHS_TOTAL, 1.0);
        s.incr(keys::DEATHS_TOTAL);
        s.add_money(keys::CHARITY_SPEND, Money(250));
        s.set_gauge(keys::FIRMS, 3.0);
        s.set_gauge(keys::FIRMS, 4.0);
        assert_eq!(s.counter(keys::DEATHS_TOTAL), 2.0);
        let snap = s.close_year();
        assert_eq!(snap.counters[keys::DEATHS_TOTAL], 2.0);
        assert_eq!(snap.counters[keys::CHARITY_SPEND], 250.0);
        assert_eq!(snap.gauges[keys::FIRMS], 4.0);
        assert_eq!(s.counter(keys::DEATHS_TOTAL), 0.0, "counters reset");
        assert_eq!(s.gauge(keys::FIRMS), 4.0, "gauges persist");
    }

    #[test]
    fn life_sampling_is_deterministic_and_sized() {
        let a = LifeSampler::new(5, 200, 10_000);
        let b = LifeSampler::new(5, 200, 10_000);
        let hits = (0..10_000).filter(|i| a.contains(PersonId(*i))).count();
        assert!((hits as f64 - 200.0).abs() < 60.0, "{hits}");
        assert!((0..10_000).all(|i| a.contains(PersonId(i)) == b.contains(PersonId(i))));
        assert!((0..100).all(|i| LifeSampler::new(1, 100, 100).contains(PersonId(i))));
    }

    #[test]
    fn life_events_only_for_sampled_and_sorted() {
        let mut ppl = People::new();
        for _ in 0..3 {
            ppl.add_person(NewPerson::new(-100, Sex::Female, RegionId(0)));
        }
        let mut s = Sink::new(9, 100, 100); // everyone sampled
        let mut evaluated = 0;
        s.life_event_with(PersonId(1), Month(8), LifeEventKind::Death, None, || {
            evaluated += 1;
            "died".into()
        });
        s.life_event(PersonId(1), Month(2), LifeEventKind::Diagnosis, "dx", None);
        assert_eq!(evaluated, 1);
        let mut none = Sink::new(9, 0, 100);
        let mut lazily = 0;
        for i in 0..50 {
            none.life_event_with(PersonId(i + 1), Month(0), LifeEventKind::Other, None, || {
                lazily += 1;
                String::new()
            });
        }
        assert_eq!(lazily, 0, "detail not built for unsampled people");
        let (h, _) = s.finish(&ppl);
        assert_eq!(h.len(), 1);
        assert_eq!(h[0].events[0].month, Month(2));
        assert_eq!(h[0].events[1].kind, LifeEventKind::Death);
        assert_eq!(h[0].birth_month, -100);
    }

    #[test]
    fn first_appearances_recorded_once() {
        use crate::contract::ProductSpec;
        use crate::enterprise::{BusinessModel, Conduct, NewEnterprise};
        let mk = |id| {
            NewEnterprise {
                model: BusinessModel::insurer("i", ProductSpec::standard_major_medical("p")),
                capital: Money::ZERO,
                regions: vec![],
                conduct: Conduct::default(),
                latent_quality: 0.5,
            }
            .found(EnterpriseId(id), Month(3))
        };
        let mut s = Sink::new(1, 0, 1);
        s.enterprise_founded(Month(3), &mk(1));
        s.enterprise_founded(Month(4), &mk(2));
        let h = s.market_history();
        assert_eq!(h.first_appearances.len(), 1);
        assert_eq!(h.first_appearances[0].enterprise, EnterpriseId(1));
        assert_eq!(h.events.iter().filter(|e| e.kind == MarketEventKind::EnterpriseFounded).count(), 2);
        assert_eq!(h.events.iter().filter(|e| e.kind == MarketEventKind::CapabilityFirstAppearance).count(), 1);
        s.enterprise_exited(Month(9), EnterpriseId(1), ExitReason::Insolvent, "x");
        assert!(s.market_history().events.last().unwrap().description.contains("Insolvent"));
    }

    #[test]
    fn price_paths() {
        let mut s = Sink::new(1, 0, 1);
        s.set_price_index(ServiceLine::Lab, 1.1);
        s.record_price_point(Month(12));
        assert_eq!(s.market_history().price_paths[0].index[ServiceLine::Lab.index()], 1.1);
    }
}
