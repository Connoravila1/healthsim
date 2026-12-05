//! `hs-market`: composes delivery and coverage into [`hs_core::care::CareSystem`].
//!
//! [`Market`] owns the delivery market, the coverage market, the enterprise registry, the
//! population's life course and **the one employer table** (the single source of truth: population
//! changes headcounts and firm births in it, coverage's benefit decisions are copied into it each
//! month with [`hs_coverage::Coverage::sync_employers_out`] and population's changes are lent back
//! with `sync_employers_in`).
//!
//! # Monthly order
//! * `annual` (annual month): `delivery.annual` (payer leverage from coverage's view),
//!   `coverage.annual` (rates, plans, enrollment from delivery's view), then entrepreneurship
//!   ([`entrepreneur`]).
//! * `begin_month`: the life course (work, households, wealth, firms) with the health crate's work
//!   capacity ([`Market::set_work_capacity`]) and coverage's pre-65 access signal, job offers
//!   evaluated by coverage and applied ([`jobs`]), then `coverage.begin_month`, `delivery.begin_month`.
//! * `resolve`: for each need in order: `payer_context` -> offers -> consumer decision
//!   ([`consumer`]) -> `book` -> `adjudicate` -> `collect_patient_share` -> `settle`.
//! * `end_month`: `delivery.end_month`, `coverage.end_month`.
//!
//! # Money identity
//! For every delivered episode `booking.billed = split.total() + written_off` where `written_off`
//! is the part nobody owes (surprise-billing and network rules). [`YearFlows`] accumulates both so
//! the identity can be checked per year; `CareResult::price_paid_total` is `split.total()`.
//!
//! # Simplifications
//! * Needs that cannot be booked this month are not carried over; delivery's queue answers with a
//!   wait (`Booking::delay_months`) instead.
//! * Provider charity write-offs are not reported separately in settlements (`provider_charity` is zero).
//! * The expected-cost model of coverage is its default (risk score), not the health crate's.

pub mod consumer;
pub mod entrepreneur;
pub mod extras;
pub mod jobs;
pub mod params;

use consumer::{Seek, RuleSeeker};
use hs_core::care::{CareNeed, CareResult, CareSystem, ForgoneReason, ServiceLine};
use hs_core::ctx::Ctx;
use hs_core::decide::{ActorRef, DecisionPoint, DecisionRequest, Action};
use hs_core::employer::Employer;
use hs_core::ids::{PersonId, ProviderId};
use hs_core::metrics::LifeEventKind;
use hs_core::params::ParamSet;
use hs_core::people::People;
use hs_core::rng::{StreamKind, sample};
use hs_core::scenario::ActorKind;
use hs_core::units::Money;
use hs_coverage::Coverage;
use hs_delivery::{Delivery, RegionSupply};
use hs_llm::LlmDecider;
use hs_market_api::{CoverageMarket, DeliveryMarket, Enterprises, Refusal, Settlement, assemble_split};
use hs_population::{LifeCourse, RegionClass, Synthesized};
use params::MarketParams;
use std::sync::Arc;
use hs_core::time::{Duration, Instant};

/// Money flows of care episodes over a year (reset with [`Market::take_flows`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct YearFlows {
    /// Sum of `Booking::billed` over delivered episodes.
    pub billed: Money,
    /// Sum of amounts nobody owes (written off under network and surprise-billing rules).
    pub written_off: Money,
    /// Sum of `CareResult::payer_split` over delivered episodes.
    pub split: hs_core::care::PayerSplit,
    /// Episodes delivered.
    pub delivered: u64,
    /// Needs forgone, by [`ForgoneReason`] in the order NotSought, Unaffordable, Refused, NoCapacity, NotAvailable, Died.
    pub forgone: [u64; 6],
    /// Episodes where `Collection` parts did not sum to the patient's share (should stay 0).
    pub collection_gaps: u64,
}

impl YearFlows {
    /// `billed - written_off - split.total()` in cents: zero when every billed dollar is accounted for.
    pub fn residual(&self) -> i64 {
        (self.billed - self.written_off - self.split.total()).cents()
    }
}

fn reason_index(r: ForgoneReason) -> usize {
    match r {
        ForgoneReason::NotSought => 0,
        ForgoneReason::Unaffordable => 1,
        ForgoneReason::Refused => 2,
        ForgoneReason::NoCapacity => 3,
        ForgoneReason::NotAvailable => 4,
        ForgoneReason::Died => 5,
    }
}

/// Wall time per phase (only measured when [`Market::timings_on`] is set).
#[derive(Clone, Copy, Debug, Default)]
pub struct MarketTimings {
    /// Life course.
    pub life: Duration,
    /// Job offers.
    pub jobs: Duration,
    /// Coverage `begin_month` and `end_month`.
    pub coverage_monthly: Duration,
    /// Delivery `begin_month` and `end_month`.
    pub delivery_monthly: Duration,
    /// Annual events (delivery, coverage, entrepreneurs).
    pub annual: Duration,
    /// `resolve`: payer context, offers, decisions, booking.
    pub resolve_decide: Duration,
    /// `resolve`: adjudication and collection.
    pub resolve_pay: Duration,
    /// Inside `resolve_decide`: the patient's payer context.
    pub d_payer: Duration,
    /// Inside `resolve_decide`: building the offers.
    pub d_offers: Duration,
    /// Inside `resolve_decide`: the consumer's choice.
    pub d_choice: Duration,
    /// Inside `resolve_decide`: booking.
    pub d_book: Duration,
}

/// The composed market. Cloneable, so a world can be forked at a month boundary.
#[derive(Clone)]
pub struct Market {
    pub(crate) prm: MarketParams,
    /// Delivery.
    pub delivery: Delivery,
    /// Coverage and household finance.
    pub coverage: Coverage,
    /// All enterprises.
    pub ents: Enterprises,
    /// The life course (work, households, firms).
    pub life: LifeCourse,
    /// The employer table: the single source of truth.
    pub employers: Vec<Employer>,
    work_cap: Vec<f32>,
    pre65: Vec<f32>,
    n_regions: usize,
    llm: Option<Arc<LlmDecider>>,
    flows: YearFlows,
    /// Cumulative hospital cost of charity and non-Medicare bad debt.
    pub hospital_uncompensated_cost: Money,
    /// Cumulative hospital cost of charity and bad debt across all payers.
    pub hospital_all_payer_uncompensated_cost: Money,
    /// Cumulative delivered inpatient hospital episodes.
    pub hospital_admissions: u64,
    needs_y: Vec<u32>,
    unmet_y: Vec<u32>,
    /// Names of conditions for life-history text (set by the simulation crate).
    pub condition_namer: Option<fn(hs_core::care::ConditionCode) -> String>,
    /// Measure phase times.
    pub timings_on: bool,
    /// Accumulated phase times.
    pub timings: MarketTimings,
}

impl Market {
    /// Build from parameters and a fresh synthesis (people are not taken; the caller keeps them).
    pub fn new(params: &ParamSet, synth: &Synthesized) -> Market {
        let supply: Vec<RegionSupply> = synth
            .regions
            .iter()
            .map(|r| RegionSupply {
                region: r.id,
                urbanicity: match r.class {
                    RegionClass::Urban => 0.9,
                    RegionClass::Suburban => 0.6,
                    RegionClass::Rural => 0.15,
                },
                hospital_dominance: (0.25 * r.concentration_index).clamp(0.05, 0.9) as f32,
            })
            .collect();
        let n_regions = synth.regions.len().max(1);
        Market {
            prm: MarketParams::from_params(params),
            delivery: Delivery::new(params).with_region_supply(supply),
            coverage: Coverage::new(params).with_employers(synth.employers.clone()),
            ents: Enterprises::default(),
            life: LifeCourse::new(params, synth),
            employers: synth.employers.clone(),
            work_cap: Vec::new(),
            pre65: Vec::new(),
            n_regions,
            llm: None,
            flows: YearFlows::default(),
            hospital_uncompensated_cost: Money::ZERO,
            hospital_all_payer_uncompensated_cost: Money::ZERO,
            hospital_admissions: 0,
            needs_y: vec![0; n_regions * ServiceLine::COUNT],
            unmet_y: vec![0; n_regions * ServiceLine::COUNT],
            condition_namer: None,
            timings_on: false,
            timings: MarketTimings::default(),
        }
    }

    /// Route consumer decisions of the sampled people to this LLM decider (batched once per month).
    pub fn with_llm(mut self, llm: Arc<LlmDecider>) -> Market {
        self.llm = Some(llm);
        self
    }

    /// Work capacity per person (`0..=1`, from the health crate), used by the next `begin_month`.
    pub fn set_work_capacity(&mut self, cap: Vec<f32>) {
        self.work_cap = cap;
    }

    /// Take the year's money flows, resetting them.
    pub fn take_flows(&mut self) -> YearFlows {
        std::mem::take(&mut self.flows)
    }

    /// The year's money flows so far.
    pub fn flows(&self) -> &YearFlows {
        &self.flows
    }

    fn t(&self) -> Option<Instant> {
        self.timings_on.then(Instant::now)
    }

    fn refresh_pre65(&mut self, ctx: &Ctx, people: &People) {
        let now = ctx.month;
        let neutral = 0.5;
        let mut v = vec![neutral; people.len()];
        for p in people.alive_ids() {
            let age = people.age_years(p, now);
            if (55..65).contains(&age) {
                v[p.idx()] = self.coverage.pre65_access(people, p, now, self.prm.pre65_unaffordable_share);
            }
        }
        self.pre65 = v;
    }

    fn decide_externally(&mut self, ctx: &Ctx, people: &People, needs: &[CareNeed]) -> Vec<Option<Seek>> {
        let mut out: Vec<Option<Seek>> = vec![None; needs.len()];
        let ext = ctx.deciders.external(ActorKind::Consumer).cloned();
        if ext.is_none() && self.llm.is_none() {
            return out;
        }
        let pop = people.len() as u64;
        let mut idx: Vec<usize> = Vec::new();
        let mut batch: Vec<(DecisionPoint, DecisionRequest)> = Vec::new();
        let mut n_offers: Vec<usize> = Vec::new();
        for (i, need) in needs.iter().enumerate() {
            if !people.alive[need.person.idx()] || !ctx.deciders.consumer_uses_external(ctx.seed(), need.person.raw(), pop) {
                continue;
            }
            let payer = self.coverage.payer_context(ctx, people, need.person);
            let offers = self.delivery.offers(ctx, need, &payer);
            if offers.is_empty() {
                continue;
            }
            let cond = self.condition_name(need.condition);
            let req = consumer::seek_request(&self.prm, people, &payer, need, &offers, &cond, ctx.month);
            let at = DecisionPoint { run_id: ctx.run_id, actor: ActorRef { kind: ActorKind::Consumer, id: need.person.raw() }, period: ctx.month };
            idx.push(i);
            n_offers.push(offers.len());
            batch.push((at, req));
        }
        if batch.is_empty() {
            return out;
        }
        let responses = match &self.llm {
            Some(llm) => llm.decide_many(&batch),
            None => {
                let d = ext.expect("external decider");
                batch
                    .iter()
                    .map(|(at, req)| {
                        let mut rng = ctx.rng(StreamKind::Decision, at.actor.id, 0x5eec);
                        d.decide(at, req, &mut rng)
                    })
                    .collect()
            }
        };
        for ((i, r), n) in idx.into_iter().zip(responses).zip(n_offers) {
            if let Action::Care(c) = r.action {
                out[i] = Some(consumer::seek_from_choice(c, n));
            }
        }
        out
    }

    fn condition_name(&self, c: hs_core::care::ConditionCode) -> String {
        self.condition_namer.map_or_else(|| format!("condition {}", c.0), |f| f(c))
    }

    /// Resolve a batch and identify the service actually booked for each completed encounter.
    /// The callback observes substitutions and diversions after settlement.
    pub fn resolve_observing_deliveries(
        &mut self,
        ctx: &mut Ctx,
        people: &mut People,
        needs: &[CareNeed],
        mut delivered: impl FnMut(&CareNeed, ServiceLine),
    ) -> Vec<CareResult> {
        let t = self.t();
        self.coverage.cover_newborns(people, ctx.month);
        let ext = self.decide_externally(ctx, people, needs);
        if let Some(t) = t {
            self.timings.resolve_decide += t.elapsed();
        }
        let mut out = Vec::with_capacity(needs.len());
        for (i, need) in needs.iter().enumerate() {
            let (r, service) = self.resolve_one(ctx, people, need, ext[i]);
            if let Some(service) = service {
                delivered(need, service);
            }
            debug_assert!(r.split_is_consistent());
            out.push(r);
        }
        out
    }

    fn resolve_one(&mut self, ctx: &mut Ctx, people: &mut People, need: &CareNeed, ext: Option<Seek>) -> (CareResult, Option<ServiceLine>) {
        let i = need.person.idx();
        let region = people.region[i].idx().min(self.n_regions - 1);
        let cell = region * ServiceLine::COUNT + need.service.index();
        self.needs_y[cell] += 1;
        let forgo = |m: &mut Market, ctx: &mut Ctx, r: ForgoneReason| {
            m.flows.forgone[reason_index(r)] += 1;
            if matches!(r, ForgoneReason::Unaffordable | ForgoneReason::Refused | ForgoneReason::NoCapacity | ForgoneReason::NotAvailable) {
                m.unmet_y[cell] += 1;
            }
            let month = ctx.month;
            ctx.sink.life_event_with(need.person, month, LifeEventKind::CareForgone, None, || {
                format!("{} for {} not received ({r:?})", need.service, m.condition_name(need.condition))
            });
            (CareResult::forgone(need, r), None)
        };
        if !people.alive[i] {
            return forgo(self, ctx, ForgoneReason::Died);
        }
        let t0 = self.t();
        let payer = self.coverage.payer_context(ctx, people, need.person);
        if let Some(t) = t0 {
            self.timings.d_payer += t.elapsed();
        }
        let t1 = self.t();
        let offers = self.delivery.offers(ctx, need, &payer);
        if let Some(t) = t1 {
            self.timings.d_offers += t.elapsed();
        }
        if offers.is_empty() {
            ctx.sink.incr("market.nocap.no_offers");
            return forgo(self, ctx, ForgoneReason::NoCapacity);
        }
        let mut rng = ctx.rng(StreamKind::Decision, need.person.raw(), (need.episode_id.0 as u32) ^ (need.service.index() as u32 * 7919));
        let t2 = self.t();
        let seek = match ext {
            Some(s) => s,
            None => self.rule_decide(people, need, &payer, &offers, &mut rng),
        };
        if let Some(t) = t2 {
            self.timings.d_choice += t.elapsed();
        }
        let k = match seek {
            Seek::Go(k) => k,
            Seek::Skip(r) => return forgo(self, ctx, r),
        };
        let offer = &offers[k];
        let t3 = self.t();
        let booking = self.delivery.book(ctx, need, offer, &payer);
        if let Some(t) = t3 {
            self.timings.d_book += t.elapsed();
        }
        if let Some(t) = t0 {
            self.timings.resolve_decide += t.elapsed();
        }
        if !booking.delivered {
            let r = match booking.refusal {
                Some(Refusal::PaymentRequired) => ForgoneReason::Refused,
                Some(Refusal::NotOffered) => ForgoneReason::NotAvailable,
                _ => {
                    ctx.sink.incr("market.nocap.booking");
                    ForgoneReason::NoCapacity
                }
            };
            return forgo(self, ctx, r);
        }
        let t1 = self.t();
        let offer = booking.diverted_offer.as_deref().unwrap_or(offer);
        let hospital = self.delivery.provider(offer.provider).is_some_and(|p| p.ptype.is_hospital());
        let adj = self.coverage.adjudicate(ctx, people, &self.ents, need, offer, &booking);
        let col = if adj.patient_owes > Money::ZERO {
            self.coverage.collect_after_discount(ctx, people, &mut self.ents, need.person, adj.patient_owes, hospital, booking.charity_discount)
        } else {
            hs_market_api::Collection::default()
        };
        let (split, mut admin) = assemble_split(&adj, &col);
        admin.provider_billing = booking.provider_admin;
        if col.paid + col.charity + col.crowdfunded + col.financed + col.uncollected != adj.patient_owes {
            self.flows.collection_gaps += 1;
        }
        self.delivery.settle(
            ctx,
            &mut self.ents,
            &Settlement { provider: offer.provider, service: offer.service, split, provider_charity: col.provider_charity },
        );
        if hospital {
            self.hospital_admissions += u64::from(offer.service.is_inpatient());
            let medicare = booking.billed_to == hs_market_api::PayerKey::Public(hs_market_api::PublicProgram::Medicare);
            let bad_debt = if medicare { col.provider_charity } else { split.uncompensated };
            let charges = booking.billed + booking.charity_discount;
            if charges > Money::ZERO {
                let cost = |unpaid: Money| {
                    let share = (booking.charity_discount + unpaid).dollars() / charges.dollars();
                    booking.production_cost.mul_f64(share.clamp(0.0, 1.0))
                };
                self.hospital_uncompensated_cost += cost(bad_debt);
                self.hospital_all_payer_uncompensated_cost += cost(split.uncompensated);
            }
        }
        self.flows.billed += booking.billed;
        self.flows.written_off += adj.written_off;
        self.flows.split += split;
        self.flows.delivered += 1;
        let total = split.total();
        let delayed = booking.delay_months > need.deferrable_months;
        let cond = self.condition_name(need.condition);
        let kind = if delayed { LifeEventKind::CareDelayed } else { LifeEventKind::CareReceived };
        ctx.sink.life_event_with(need.person, ctx.month, kind, Some(total), || {
            format!("{} for {cond}; patient share {}", need.service, split.out_of_pocket + split.uncompensated)
        });
        if col.bankruptcy {
            ctx.sink.life_event(need.person, ctx.month, LifeEventKind::Bankruptcy, "medical bills led to bankruptcy", Some(col.uncollected));
        }
        if let Some(t) = t1 {
            self.timings.resolve_pay += t.elapsed();
        }
        let result = CareResult {
            episode_id: need.episode_id,
            person: need.person,
            service: need.service,
            received: true,
            delay_months: booking.delay_months,
            provider: Some(ProviderId(offer.provider.0)),
            product: adj.product.or_else(|| match payer.coverage.first().map(|c| c.payer) {
                Some(hs_market_api::PayerKey::Product(p)) => Some(p),
                _ => None,
            }),
            price_paid_total: total,
            payer_split: split,
            medicaid_paid: adj.medicaid_paid.min(split.public),
            forgone_reason: None,
            quality: booking.quality,
            queue_wait_days: booking.wait_days,
            admin_cost: admin,
        };
        (result, Some(offer.service))
    }

    fn rule_decide(
        &self,
        people: &People,
        need: &CareNeed,
        payer: &hs_market_api::PayerContext,
        offers: &[hs_market_api::CareOffer],
        rng: &mut hs_core::rng::StreamRng,
    ) -> Seek {
        let i = need.person.idx();
        let prm = &self.prm;
        let Some(k) = consumer::choose_offer(prm, offers, payer, need, people.health_literacy[i], rng) else {
            return Seek::Skip(ForgoneReason::NoCapacity);
        };
        let o = &offers[k];
        let oop = consumer::patient_cost(prm, o, payer, need);
        if need.urgency != hs_core::care::Urgency::Emergent
            && !payer.charity_eligible
            && oop > prm.unaffordable_liquidity_multiple * payer.liquidity.dollars().max(0.0)
        {
            return Seek::Skip(ForgoneReason::Unaffordable);
        }
        let income = people.household_income(people.household[i]).dollars().max(0.0) / 12.0;
        let p = consumer::seek_probability(
            prm,
            need,
            oop,
            o.expected_wait_days as f64,
            income,
            people.care_seeking[i],
            people.health_literacy[i],
            people.present_bias[i],
        );
        if sample::uniform(rng) < p { Seek::Go(k) } else { Seek::Skip(ForgoneReason::NotSought) }
    }
}

impl Market {
    /// A dated parameter change fired: every component re-reads its parameters from `ctx.params`.
    pub fn params_changed(&mut self, ctx: &mut Ctx, people: &People) {
        self.reload_scheduled_params(ctx, people, true);
    }

    /// Refresh inputs while allowing tax credit changes to leave employer enrollment closed.
    pub fn reload_scheduled_params(&mut self, ctx: &mut Ctx, people: &People, reopen: bool) {
        self.prm = MarketParams::from_params(&ctx.params);
        self.delivery.on_params_changed(ctx, people);
        self.coverage.reload_params(ctx, people.alive_count() as f64, reopen);
    }
}

impl CareSystem for Market {
    fn on_start(&mut self, ctx: &mut Ctx, people: &mut People) {
        self.delivery.on_start(ctx, people, &mut self.ents);
        self.coverage.on_start(ctx, people, &mut self.ents);
        self.coverage.sync_employers_out(&mut self.employers);
        self.refresh_pre65(ctx, people);
    }

    fn annual(&mut self, ctx: &mut Ctx, people: &mut People) {
        let t = self.t();
        self.delivery.annual(ctx, people, &mut self.ents, &self.coverage);
        self.coverage.sync_employers_in(&self.employers);
        self.coverage.annual(ctx, people, &mut self.ents, &self.delivery);
        self.coverage.sync_employers_out(&mut self.employers);
        self.entrepreneurs(ctx, people);
        self.refresh_pre65(ctx, people);
        if let Some(t) = t {
            self.timings.annual += t.elapsed();
        }
    }

    fn begin_month(&mut self, ctx: &mut Ctx, people: &mut People) {
        let t = self.t();
        {
            let cap = &self.work_cap;
            let pre = &self.pre65;
            self.life.step_month_with(
                ctx,
                people,
                &mut self.employers,
                &|p: PersonId| cap.get(p.idx()).copied().unwrap_or(1.0),
                &|p: PersonId| pre.get(p.idx()).copied().unwrap_or(0.5),
            );
        }
        if let Some(t) = t {
            self.timings.life += t.elapsed();
        }
        let t = self.t();
        self.process_job_offers(ctx, people);
        if let Some(t) = t {
            self.timings.jobs += t.elapsed();
        }
        let t = self.t();
        self.coverage.sync_employers_in(&self.employers);
        self.coverage.begin_month(ctx, people, &mut self.ents);
        self.coverage.sync_employers_out(&mut self.employers);
        if let Some(t) = t {
            self.timings.coverage_monthly += t.elapsed();
        }
        let t = self.t();
        self.delivery.begin_month(ctx, &mut self.ents);
        if let Some(t) = t {
            self.timings.delivery_monthly += t.elapsed();
        }
    }

    fn resolve(&mut self, ctx: &mut Ctx, people: &mut People, needs: &[CareNeed]) -> Vec<CareResult> {
        self.resolve_observing_deliveries(ctx, people, needs, |_, _| {})
    }

    fn end_month(&mut self, ctx: &mut Ctx, people: &mut People) {
        let t = self.t();
        self.delivery.end_month(ctx, &mut self.ents);
        if let Some(t) = t {
            self.timings.delivery_monthly += t.elapsed();
        }
        let t = self.t();
        self.coverage.record_provider_support(self.delivery.take_operating_support());
        self.coverage.end_month(ctx, people, &mut self.ents);
        if let Some(t) = t {
            self.timings.coverage_monthly += t.elapsed();
        }
    }
}

/// The native decider for consumer `SeekCare` requests, for use as an LLM decider's fallback.
pub fn native_consumer_fallback() -> Arc<dyn hs_core::decide::Decider> {
    Arc::new(RuleSeeker)
}

impl Market {
    pub(crate) fn needs_cells(&self) -> (&[u32], &[u32]) {
        (&self.needs_y, &self.unmet_y)
    }
    pub(crate) fn reset_cells(&mut self) {
        self.needs_y.iter_mut().for_each(|x| *x = 0);
        self.unmet_y.iter_mut().for_each(|x| *x = 0);
    }
    pub(crate) fn regions(&self) -> usize {
        self.n_regions
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hs_core::care::PayerSplit;

    #[test]
    fn residual_is_zero_when_every_billed_dollar_is_placed() {
        let mut f = YearFlows {
            billed: Money::from_whole_dollars(1000),
            written_off: Money::from_whole_dollars(100),
            split: PayerSplit { out_of_pocket: Money::from_whole_dollars(200), private_insurance: Money::from_whole_dollars(500), public: Money::from_whole_dollars(200), ..PayerSplit::default() },
            ..YearFlows::default()
        };
        assert_eq!(f.residual(), 0);
        f.written_off = Money::ZERO;
        assert_eq!(f.residual(), Money::from_whole_dollars(100).cents());
    }

    #[test]
    fn every_forgone_reason_has_its_own_slot() {
        let all = [ForgoneReason::NotSought, ForgoneReason::Unaffordable, ForgoneReason::Refused, ForgoneReason::NoCapacity, ForgoneReason::NotAvailable, ForgoneReason::Died];
        let mut seen: Vec<usize> = all.iter().map(|r| reason_index(*r)).collect();
        seen.sort();
        assert_eq!(seen, vec![0, 1, 2, 3, 4, 5]);
    }

    #[test]
    fn market_params_all_exist_in_the_registry() {
        let ps = ParamSet::load_dir(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../params")).expect("params load");
        let _ = MarketParams::from_params(&ps);
    }
}
