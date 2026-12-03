//! [`HealthSystem`]: the [`HealthModel`] implementation.

use crate::common::*;
use crate::curves::Loader;
use crate::infect::Wave;
use crate::params::{ApplyArgs, Params};
use crate::state::{AcuteRec, PersonHealth};
use hs_core::care::{CareNeed, CareResult, HealthModel, ServiceLine, Urgency};
use hs_core::ctx::Ctx;
use hs_core::error::{Error, Result};
use hs_core::ids::PersonId;
use hs_core::macroecon::ShockKind;
use hs_core::metrics::LifeEventKind;
use hs_core::params::ParamSet;
use hs_core::people::{NewPerson, People, PersonFlags, Sex, NO_SLOT};
use hs_core::sink::keys as core_keys;
use hs_core::units::Month;
use hs_core::par::*;

/// Extra sink counter names written by the health model (beyond [`hs_core::sink::keys`]).
pub mod keys {
    /// Counter: expected deaths attributable to *forgone* care (fractional).
    pub const DEATHS_FORGONE: &str = "health.deaths.attributable.forgone";
    /// Counter: expected deaths attributable to *delayed* care.
    pub const DEATHS_DELAYED: &str = "health.deaths.attributable.delayed";
    /// Counter: expected deaths attributable to *low-quality* care.
    pub const DEATHS_LOW_QUALITY: &str = "health.deaths.attributable.low_quality";
    /// Counter: DALYs lost to years of life lost (deaths).
    pub const DALYS_YLL: &str = "health.dalys.years_of_life_lost";
    /// Counter: DALYs lost to disability.
    pub const DALYS_YLD: &str = "health.dalys.years_lived_with_disability";
    /// Counter: DALYs attributable to care failure (years of life lost in attributable deaths).
    pub const DALYS_ATTRIBUTABLE: &str = "health.dalys.attributable_to_forgone_care";
    /// Counter: stillbirths.
    pub const STILLBIRTHS: &str = "health.stillbirths";
    /// Counter: pregnancies started.
    pub const CONCEPTIONS: &str = "health.conceptions";
    /// Counter: miscarriages.
    pub const MISCARRIAGES: &str = "health.miscarriages";
    /// Counter: diagnoses made.
    pub const DIAGNOSES: &str = "health.diagnoses";
    /// Counter: care needs raised.
    pub const NEEDS: &str = "health.needs.raised";
    /// Counter: care needs forgone.
    pub const NEEDS_FORGONE: &str = "health.needs.forgone";
    /// Counter: care needs received late.
    pub const NEEDS_DELAYED: &str = "health.needs.delayed";
    /// Counter: months of informal (family) long-term care.
    pub const INFORMAL_CARE_MONTHS: &str = "health.informal_care_months";
    /// Counter: pandemic infections.
    pub const PANDEMIC_INFECTIONS: &str = "health.pandemic.infections";
}

/// Running totals kept by the health model (whole run).
#[derive(Clone, Debug, Default)]
pub struct HealthStats {
    /// Deaths.
    pub deaths: u64,
    /// Deaths by [`Cause::idx`].
    pub deaths_by_cause: [u64; N_CAUSE],
    /// Deaths by [`Cause::idx`] and age band (`[0,1,15,45,65,85]`, see [`crate::mortality::SHARE_BANDS`]).
    pub deaths_by_cause_band: [[u64; 6]; N_CAUSE],
    /// ... of women only, same layout.
    pub deaths_by_cause_band_female: [[u64; 6]; N_CAUSE],
    /// Deaths by sex (0 female, 1 male), the bands of [`crate::mortality::SHARE_BANDS`] and whether the cause is
    /// explicitly modelled (index 1) or the background (index 0): the numerators of the modelled share.
    pub deaths_share_band: [[[u64; 8]; 2]; 2],
    /// Expected deaths attributable to care failure.
    pub attributable: f64,
    /// ... by [`Cause::idx`].
    pub attributable_by_cause: [f64; N_CAUSE],
    /// ... by [`Cause::idx`] as `[forgone, delayed, low quality]`.
    pub attrib_split_by_cause: [[f64; 3]; N_CAUSE],
    /// Kidney-cause deaths by the person's state at death: `[CKD, dialysis, transplanted, none]`, with their attributable shares.
    pub kidney_deaths_by_state: [(u64, f64); 4],
    /// ... forgone care.
    pub attrib_forgone: f64,
    /// ... delayed care.
    pub attrib_delayed: f64,
    /// ... low quality.
    pub attrib_quality: f64,
    /// Deaths at 65 and over, and those of them in hospice at the time.
    pub deaths_65plus: [u64; 2],
    /// Years of life lost.
    pub yll: f64,
    /// Years lived with disability.
    pub yld: f64,
    /// Births.
    pub births: u64,
    /// Stillbirths.
    pub stillbirths: u64,
    /// Miscarriages.
    pub miscarriages: u64,
    /// Pregnancies started.
    pub conceptions: u64,
    /// Diagnoses.
    pub diagnoses: u64,
    /// Needs raised.
    pub needs: u64,
    /// Needs forgone.
    pub forgone: u64,
    /// Needs received late.
    pub delayed: u64,
    /// Pandemic infections.
    pub pandemic_infections: u64,
}

/// The health model. See the crate docs.
#[derive(Clone)]
pub struct HealthSystem {
    pub(crate) prm: Params,
    pub(crate) store: Vec<PersonHealth>,
    waves: Vec<Wave>,
    n_waves: u32,
    suspended_until: Month,
    trace_on: bool,
    trace: Vec<(u32, u16)>,
    stats: HealthStats,
    last_class_month: Option<u32>,
    death_log: Vec<(PersonId, f32, f32)>,
}

/// People per parallel work item.
const CHUNK: usize = 2048;

pub(crate) fn who_of(people: &People, i: usize, now: Month) -> Who {
    let id = PersonId(i as u32);
    let age_m = people.age_months(id, now).0;
    Who {
        id,
        idx: i,
        age_m,
        age: age_m / 12,
        female: people.sex[i] == Sex::Female,
        care_seeking: people.care_seeking[i],
        literacy: people.health_literacy[i],
        limited: people.flags[i].contains(PersonFlags::WORK_LIMITED),
    }
}

impl HealthSystem {
    /// Build from parameters (the `health.*` keys of `params/health/*.toml`).
    pub fn new(ps: &ParamSet) -> Result<HealthSystem> {
        let ld = Loader::new(ps);
        let prm = Params::load(&ld);
        let missing = ld.missing();
        if !missing.is_empty() {
            return Err(Error::Invalid(missing.iter().map(|k| format!("health parameter '{k}' is not defined")).collect()));
        }
        Ok(HealthSystem {
            prm,
            store: Vec::new(),
            waves: Vec::new(),
            n_waves: 0,
            suspended_until: Month(0),
            trace_on: false,
            trace: Vec::new(),
            stats: HealthStats::default(),
            last_class_month: None,
            death_log: Vec::new(),
        })
    }

    /// Load `params/health` (or any directory containing the health parameter files).
    pub fn from_dir(dir: impl AsRef<std::path::Path>) -> Result<HealthSystem> {
        HealthSystem::new(&ParamSet::load_dir(dir)?)
    }

    /// Deaths since the last call as `(person, attributable share, years of life lost)`, for group reporting.
    pub fn take_death_log(&mut self) -> Vec<(PersonId, f32, f32)> {
        std::mem::take(&mut self.death_log)
    }

    /// Running totals.
    pub fn stats(&self) -> &HealthStats {
        &self.stats
    }

    /// Resolved parameters.
    pub fn params(&self) -> &Params {
        &self.prm
    }

    /// Record every onset (person, condition code) in a trace readable with
    /// [`take_trace`](HealthSystem::take_trace); used by the common-random-numbers tests.
    pub fn set_trace(&mut self, on: bool) {
        self.trace_on = on;
    }

    /// Take the onset trace recorded since the last call.
    pub fn take_trace(&mut self) -> Vec<(u32, u16)> {
        std::mem::take(&mut self.trace)
    }

    fn clock(ctx: &Ctx) -> Clock {
        Clock { seeds: ctx.seeds, month: ctx.month }
    }

    /// Give every person without a state one (people added by other crates after the start).
    fn ensure_slots(&mut self, ctx: &Ctx, people: &mut People) {
        let clk = Self::clock(ctx);
        let now = ctx.month;
        for i in self.store.len()..people.len() {
            let who = who_of(people, i, now);
            let mut ph = PersonHealth::default();
            if people.alive[i] {
                self.prm.init_person(&clk, &who, &mut ph);
            }
            let (sick, cong) = self.prm.start_flags(&ph);
            if sick {
                people.flags[i].insert(PersonFlags::SICK_AT_START);
            }
            if cong {
                people.flags[i].insert(PersonFlags::CONGENITAL);
            }
            self.store.push(ph);
            people.health_slot[i] = i as u32;
        }
        for i in 0..people.len().min(self.store.len()) {
            if people.health_slot[i] == NO_SLOT {
                people.health_slot[i] = i as u32;
            }
        }
    }

    /// Copy disability and risk scores to the people columns; refresh risk classes every third month.
    fn update_summary(&mut self, ctx: &Ctx, people: &mut People, force_classes: bool) {
        let mut sum = 0.0f64;
        let mut n = 0usize;
        for (i, ph) in self.store.iter().enumerate() {
            if people.alive[i] {
                sum += ph.cost_exp as f64;
                n += 1;
            }
        }
        let mean = if n > 0 { (sum / n as f64) as f32 } else { 1.0 }.max(1.0);
        let floor = self.prm.gp.risk_floor;
        for (i, ph) in self.store.iter().enumerate() {
            if people.alive[i] {
                if ph.preg_month > 0 {
                    people.flags[i].insert(PersonFlags::PREGNANT);
                } else {
                    people.flags[i].remove(PersonFlags::PREGNANT);
                }
                people.disability[i] = ph.dis.clamp(0.0, 1.0);
                people.risk_score[i] = (ph.cost_exp / mean).max(floor);
            }
        }
        let due = self.last_class_month.is_none_or(|m| ctx.month.0 >= m + 3);
        if force_classes || due {
            people.recompute_risk_classes();
            self.last_class_month = Some(ctx.month.0);
        }
    }

    fn record_deaths(&mut self, ctx: &mut Ctx, people: &mut People, deaths: &[DeathRec]) {
        for d in deaths {
            let i = d.person.idx();
            if !people.alive[i] {
                continue;
            }
            let age = people.age_years(d.person, ctx.month);
            let female = people.sex[i] == Sex::Female;
            people.mark_dead(d.person, ctx.month);
            let yll = self.prm.mort.life_expectancy(age, female) as f64;
            let attrib = (d.forgone + d.delayed + d.quality).min(1.0) as f64;
            self.death_log.push((d.person, attrib as f32, yll as f32));
            let s = &mut ctx.sink;
            s.incr(core_keys::DEATHS_TOTAL);
            s.incr(d.cause.counter());
            s.add(core_keys::DEATHS_ATTRIBUTABLE, attrib);
            s.add(keys::DEATHS_FORGONE, d.forgone as f64);
            s.add(keys::DEATHS_DELAYED, d.delayed as f64);
            s.add(keys::DEATHS_LOW_QUALITY, d.quality as f64);
            s.add(core_keys::DALYS_LOST, yll);
            s.add(keys::DALYS_YLL, yll);
            s.add(keys::DALYS_ATTRIBUTABLE, yll * attrib);
            let st = &mut self.stats;
            st.deaths += 1;
            st.deaths_by_cause[d.cause.idx()] += 1;
            let band = crate::mortality::SHARE_BANDS.iter().rposition(|&a| a <= age).unwrap_or(0);
            st.deaths_by_cause_band[d.cause.idx()][band.min(5)] += 1;
            st.deaths_share_band[(d.cause != Cause::Background) as usize][if female { 0 } else { 1 }][band] += 1;
            if female {
                st.deaths_by_cause_band_female[d.cause.idx()][band.min(5)] += 1;
            }
            if age >= 65 {
                st.deaths_65plus[0] += 1;
                st.deaths_65plus[1] += self.store[i].hospice as u64;
            }
            st.attributable += attrib;
            st.attributable_by_cause[d.cause.idx()] += attrib;
            if d.cause == Cause::Kidney {
                let ph = &self.store[i];
                let k = if ph.c[Cond::Esrd.idx()].has() { 1 + (ph.c[Cond::Esrd.idx()].stage == 2) as usize } else if ph.c[Cond::Ckd.idx()].has() { 0 } else { 3 };
                st.kidney_deaths_by_state[k].0 += 1;
                st.kidney_deaths_by_state[k].1 += attrib;
            }
            let sp = &mut st.attrib_split_by_cause[d.cause.idx()];
            sp[0] += d.forgone as f64;
            sp[1] += d.delayed as f64;
            sp[2] += d.quality as f64;
            st.attrib_forgone += d.forgone as f64;
            st.attrib_delayed += d.delayed as f64;
            st.attrib_quality += d.quality as f64;
            st.yll += yll;
            let (cause, month) = (d.cause, ctx.month);
            s.life_event_with(d.person, month, LifeEventKind::Death, None, || {
                format!(
                    "died at {age}: {}{}",
                    cause.label().replace('_', " "),
                    if attrib > 0.01 { format!(" ({:.0}% attributable to care failure)", attrib * 100.0) } else { String::new() }
                )
            });
        }
    }

    fn flush_events(ctx: &mut Ctx, events: &[Ev], month: Month) {
        for ev in events {
            if !ctx.sink.is_sampled(ev.person) {
                continue;
            }
            let (kind, text) = match ev.kind {
                EvKind::Diagnosis => (LifeEventKind::Diagnosis, format!("diagnosed: {}", crate::api::condition_name(hs_core::care::ConditionCode(ev.code)))),
                EvKind::Acute => (LifeEventKind::Diagnosis, format!("acute episode: {}", crate::api::condition_name(hs_core::care::ConditionCode(ev.code)))),
                EvKind::Pregnancy => (LifeEventKind::Household, "pregnancy begins".to_string()),
                EvKind::Birth => (LifeEventKind::Household, if ev.code == 1 { "gave birth (cesarean)".into() } else { "gave birth".into() }),
                EvKind::Pandemic => (LifeEventKind::Diagnosis, "infected in the pandemic".to_string()),
                EvKind::Dependency => (LifeEventKind::Other, format!("needs long-term support (level {})", ev.code)),
            };
            ctx.sink.life_event(ev.person, month, kind, &text, None);
        }
    }

    /// Create newborns for this month's deliveries; returns their care needs.
    fn create_births(&mut self, ctx: &mut Ctx, people: &mut People, births: &[BirthReq]) -> Vec<CareNeed> {
        let clk = Self::clock(ctx);
        let mut needs = Vec::new();
        for req in births {
            let m = req.mother.idx();
            if !people.alive[m] && people.death_month[m] != Some(ctx.month) {
                // Mother died earlier: no birth.
                continue;
            }
            let (male, congenital) = self.prm.newborn_traits(&clk, req.mother);
            let mut np = NewPerson::new(ctx.month.0 as i32, if male { Sex::Male } else { Sex::Female }, people.region[m]);
            np.household = Some(people.household[m]);
            np.traits.care_seeking = people.care_seeking[m];
            np.traits.health_literacy = people.health_literacy[m];
            if congenital > 0 {
                np.flags.insert(PersonFlags::CONGENITAL);
            }
            let id = people.add_person(np);
            people.link_parent(req.mother, id);
            people.health_slot[id.idx()] = id.idx() as u32;
            let who = who_of(people, id.idx(), ctx.month);
            let mut ph = PersonHealth::default();
            let n = self.prm.init_newborn(&clk, req.mother, req, congenital, &mut ph, &who);
            ph.dis = self.prm.disability(&who, &ph);
            ph.cost_exp = self.prm.expected_cost(&who, &ph);
            debug_assert_eq!(self.store.len(), id.idx());
            self.store.push(ph);
            needs.extend(n);
            ctx.sink.incr(core_keys::BIRTHS);
            self.stats.births += 1;
            let month = ctx.month;
            ctx.sink.life_event(id, month, LifeEventKind::Birth, if congenital > 0 { "born with a congenital condition" } else { "born" }, None);
            ctx.sink.life_event_with(req.mother, month, LifeEventKind::Household, None, || {
                if req.csection { "gave birth (cesarean)".to_string() } else { "gave birth".to_string() }
            });
        }
        needs
    }

    fn start_waves(&mut self, ctx: &Ctx) {
        for sh in ctx.shocks_now() {
            if let ShockKind::Pandemic { attack_rate, ifr_by_age_ref, duration_months, elective_suspension_months, .. } = &sh.kind {
                let ld = Loader::new(&ctx.params);
                let ifr = ld.curve(ifr_by_age_ref, 1.0);
                assert!(ld.missing().is_empty(), "pandemic IFR table '{ifr_by_age_ref}.a<age>' is not defined: {:?}", ld.missing());
                self.waves.push(Wave::new(self.n_waves, sh.month, *attack_rate as f32, *duration_months, ifr));
                self.n_waves += 1;
                self.suspended_until = self.suspended_until.max(Month(sh.month.0 + *elective_suspension_months));
            }
        }
        let now = ctx.month;
        self.waves.retain(|w| now.0 < w.start.0 + w.monthly_p.len() as u32);
    }
}

impl HealthModel for HealthSystem {
    fn on_start(&mut self, ctx: &mut Ctx, people: &mut People) {
        let clk = Self::clock(ctx);
        let now = ctx.month;
        let n = people.len();
        let prm = &self.prm;
        let ppl: &People = people;
        let mut store: Vec<PersonHealth> = (0..n)
            .into_par_iter()
            .map(|i| {
                let mut ph = PersonHealth::default();
                if ppl.alive[i] {
                    prm.init_person(&clk, &who_of(ppl, i, now), &mut ph);
                }
                ph
            })
            .collect();
        // Relative-risk normalisation from the seeded population, then refresh summaries.
        {
            let alive = (0..n).filter(|&i| ppl.alive[i]).map(|i| (who_of(ppl, i, now), &store[i]));
            self.prm.risk.calibrate(alive, 25);
        }
        let prm = &self.prm;
        store.par_iter_mut().enumerate().for_each(|(i, ph)| {
            if ppl.alive[i] {
                let who = who_of(ppl, i, now);
                ph.dis = prm.disability(&who, ph);
                ph.cost_exp = prm.expected_cost(&who, ph);
            }
        });
        for (i, ph) in store.iter().enumerate() {
            people.health_slot[i] = i as u32;
            let (sick, cong) = self.prm.start_flags(ph);
            if sick {
                people.flags[i].insert(PersonFlags::SICK_AT_START);
            }
            if cong {
                people.flags[i].insert(PersonFlags::CONGENITAL);
            }
        }
        self.store = store;
        self.update_summary(ctx, people, true);
    }

    fn step_month(&mut self, ctx: &mut Ctx, people: &mut People) -> Vec<CareNeed> {
        self.ensure_slots(ctx, people);
        self.start_waves(ctx);
        let clk = Self::clock(ctx);
        let now = ctx.month;
        let suspended = now < self.suspended_until;
        let trace_on = self.trace_on;
        let prm = &self.prm;
        let waves = &self.waves[..];
        let ppl: &People = people;
        let parts: Vec<Emit> = self
            .store
            .par_chunks_mut(CHUNK)
            .enumerate()
            .map(|(ci, slice)| {
                let mut e = Emit { trace_on, ..Emit::default() };
                for (k, ph) in slice.iter_mut().enumerate() {
                    let i = ci * CHUNK + k;
                    if !ppl.alive[i] {
                        continue;
                    }
                    let who = who_of(ppl, i, now);
                    let start = e.needs.len();
                    prm.step_person(&clk, &who, ph, &mut e, waves, suspended);
                    e.needs[start..].sort_by_key(|n| (n.episode_id, n.service));
                }
                e
            })
            .collect();
        let mut all = Emit::default();
        for p in parts {
            all.append(p);
        }
        let month = ctx.month;
        // Counters.
        let c = all.ctr;
        ctx.sink.add(core_keys::DALYS_LOST, c.yld);
        ctx.sink.add(keys::DALYS_YLD, c.yld);
        ctx.sink.add(keys::CONCEPTIONS, c.conceptions as f64);
        ctx.sink.add(keys::STILLBIRTHS, c.stillbirths as f64);
        ctx.sink.add(keys::MISCARRIAGES, c.miscarriages as f64);
        ctx.sink.add(keys::PANDEMIC_INFECTIONS, c.pandemic_infections as f64);
        self.stats.yld += c.yld;
        self.stats.conceptions += c.conceptions as u64;
        self.stats.stillbirths += c.stillbirths as u64;
        self.stats.miscarriages += c.miscarriages as u64;
        self.stats.pandemic_infections += c.pandemic_infections as u64;
        if self.trace_on {
            self.trace.append(&mut all.trace);
        }
        Self::flush_events(ctx, &all.events, month);
        self.record_deaths(ctx, people, &all.deaths);
        let mut needs = std::mem::take(&mut all.needs);
        let birth_needs = self.create_births(ctx, people, &all.births);
        needs.extend(birth_needs);
        let companions: Vec<CareNeed> = needs.iter().filter_map(|n| self.prm.professional.companion(n)).collect();
        needs.extend(companions);
        needs.sort_by_key(|n| (n.person, n.episode_id, n.service));
        ctx.sink.add(keys::NEEDS, needs.len() as f64);
        self.stats.needs += needs.len() as u64;
        self.update_summary(ctx, people, false);
        needs
    }

    fn apply_results(&mut self, ctx: &mut Ctx, people: &mut People, needs: &[CareNeed], results: &[CareResult]) {
        assert_eq!(needs.len(), results.len(), "resolve must return exactly one result per need");
        let clk = Self::clock(ctx);
        let now = ctx.month;
        let prm = &self.prm;
        let store = &mut self.store;
        let q_ref = prm.risk.rf.q_ref;
        let mut deaths: Vec<DeathRec> = Vec::new();
        let (mut n_forgone, mut n_delayed, mut n_dx) = (0u64, 0u64, 0u32);
        let mut dead: Option<PersonId> = None;
        let mut i = 0;
        while i < needs.len() {
            let first = &needs[i];
            let mut j = i + 1;
            while j < needs.len() && needs[j].person == first.person && needs[j].episode_id == first.episode_id {
                j += 1;
            }
            let pid = first.person;
            let idx = pid.idx();
            if idx >= store.len() || !people.alive[idx] || dead == Some(pid) {
                i = j;
                continue;
            }
            let mut ph = store[idx];
            let age = people.age_years(pid, now);
            let female = people.sex[idx] == Sex::Female;
            for k in i..j {
                let (need, res) = (&needs[k], &results[k]);
                debug_assert_eq!(need.person, res.person);
                // Bookkeeping common to every need.
                if res.received {
                    if res.is_timely(need) {
                        ph.n_received = ph.n_received.saturating_add(1);
                    } else {
                        ph.n_delayed = ph.n_delayed.saturating_add(1);
                        n_delayed += 1;
                        ctx.sink.life_event_with(pid, now, LifeEventKind::CareDelayed, None, || {
                            format!("{} for {} received {} months late", need.service, crate::api::condition_name(need.condition), res.delay_months)
                        });
                    }
                    if res.quality > 0.0 {
                        crate::acute::update_quality(&mut ph, res.quality, prm.risk.rf.q_alpha);
                    }
                    if need.urgency == Urgency::Maintenance {
                        ph.prevention = 1.0 - (1.0 - ph.prevention) * (1.0 - prm.risk.rf.gain_maint);
                    }
                    if matches!(need.service, hs_core::care::ServiceLine::InpatientMedical | hs_core::care::ServiceLine::InpatientSurgical) {
                        prm.schedule_post_acute(&mut ph, &clk, pid, age, need.base_units, (k - i) as u32);
                    }
                } else {
                    ph.n_forgone = ph.n_forgone.saturating_add(1);
                    ph.since_forgone = 0;
                    n_forgone += 1;
                    ctx.sink.life_event_with(pid, now, LifeEventKind::CareForgone, None, || {
                        format!(
                            "{} for {} not received ({})",
                            need.service,
                            crate::api::condition_name(need.condition),
                            res.forgone_reason.map_or("unknown".to_string(), |r| format!("{r:?}"))
                        )
                    });
                }
                let caregiver = need.condition == code::LTC
                    && !res.received
                    && people.living_members(people.household[idx]).any(|m| {
                        m != pid
                            && m.idx() < store.len()
                            && store[m.idx()].ltc_level == 0
                            && (prm.aging.caregiver_min_age..=prm.aging.caregiver_max_age).contains(&people.age_years(m, now))
                    });
                let mut a = ApplyArgs {
                    clk: &clk,
                    who_id: pid,
                    age,
                    female,
                    ph: &mut ph,
                    need,
                    res,
                    sink: &mut ctx.sink,
                    now,
                    gp: &prm.gp,
                    q_ref,
                    n_diagnoses: &mut n_dx,
                };
                dispatch(prm, &mut a, caregiver);
            }
            // Acute episodes of this group.
            let ep = (first.episode_id.0 & 0xFFFF_FFFF) as u32;
            for slot in 0..3 {
                let rec: AcuteRec = ph.acute[slot];
                if rec.code == 0 || rec.episode != ep {
                    continue;
                }
                ph.acute[slot] = AcuteRec::default();
                let (cause, kq) = prm.acute_meta(rec.code);
                let o = prm.resolve_episode(&clk, pid, &needs[i..j], &results[i..j], &rec, kq);
                if o.died {
                    let p = o.p.max(1e-9);
                    deaths.push(DeathRec {
                        person: pid,
                        cause,
                        forgone: (o.forgone / p).clamp(0.0, 1.0),
                        delayed: (o.delayed / p).clamp(0.0, 1.0),
                        quality: (o.quality.max(0.0) / p).clamp(0.0, 1.0),
                    });
                    dead = Some(pid);
                    break;
                }
                let mut a = ApplyArgs {
                    clk: &clk,
                    who_id: pid,
                    age,
                    female,
                    ph: &mut ph,
                    need: first,
                    res: &results[i],
                    sink: &mut ctx.sink,
                    now,
                    gp: &prm.gp,
                    q_ref,
                    n_diagnoses: &mut n_dx,
                };
                match rec.code {
                    100 => prm.done_mi(&mut a, &o),
                    101 => prm.done_stroke(&mut a, &o),
                    102 => prm.done_hf(&mut a, &o),
                    103 | 114 => prm.done_infection(&mut a, &o, rec.sev),
                    107 => prm.done_injury(&mut a, &o, rec.sev == 1),
                    116 => prm.done_delivery(&mut a, &o),
                    132 => prm.done_foot(&mut a, &o),
                    _ => {}
                }
                // Anyone who reaches care for an acute condition they did not know about learns of it.
                if o.any_received {
                    match rec.code {
                        109 => {
                            let s = &mut a.ph.c[Cond::SubstanceUse.idx()];
                            if s.has() {
                                s.set_flag(crate::state::fl::DX, true);
                            }
                        }
                        110 => {
                            let s = &mut a.ph.c[Cond::Copd.idx()];
                            if s.has() {
                                s.set_flag(crate::state::fl::DX, true);
                            }
                        }
                        _ => {}
                    }
                }
            }
            store[idx] = ph;
            i = j;
        }
        ctx.sink.add(keys::NEEDS_FORGONE, n_forgone as f64);
        ctx.sink.add(keys::NEEDS_DELAYED, n_delayed as f64);
        ctx.sink.add(keys::DIAGNOSES, n_dx as f64);
        self.stats.forgone += n_forgone;
        self.stats.delayed += n_delayed;
        self.stats.diagnoses += n_dx as u64;
        self.record_deaths(ctx, people, &deaths);
        self.update_summary(ctx, people, false);
    }
}

/// Route one need to the module that owns its condition.
fn dispatch(prm: &Params, a: &mut ApplyArgs, caregiver: bool) {
    let need = a.need;
    let c = need.condition;
    let acute_codes = |x: u16| matches!(x, 100..=103 | 107..=112 | 114 | 116 | 118 | 132);
    if c.0 == 0 {
        if need.urgency == Urgency::Preventive {
            prm.apply_preventive(a);
        }
        return;
    }
    if let Some(cond) = Cond::from_code(c) {
        if cond.is_cancer() {
            prm.apply_cancer(a, cond);
        } else if let Some(cp) = prm.cp(cond) {
            prm.apply_chronic(a, cp);
        }
        return;
    }
    match c.0 {
        x if acute_codes(x) => {
            // The outcome is resolved for the whole episode; nothing per need.
        }
        115 => prm.apply_prenatal(a),
        126 => prm.apply_ltc(a, caregiver),
        129 => prm.apply_joint(a),
        130 => prm.apply_transplant(a),
        119..=125 | 200.. => prm.apply_preventive(a),
        _ => generic_failure(a),
    }
    let _ = ServiceLine::Lab;
}

/// Consequence-driven effect of a need with no dedicated mechanism: a forgone need adds the
/// need's 12-month death probability as a care-gap hazard and its long-run effects; a late one a fraction.
fn generic_failure(a: &mut ApplyArgs) {
    let c = a.need.consequence_if_forgone;
    if !a.res.received {
        a.gap(&c, 1.0, 1.0);
        a.care_failure(&c, 1.0);
    } else if a.res.is_delayed(a.need) {
        let f = a.delay_fraction();
        a.gap(&c, f * 0.5, 0.0);
        a.care_failure(&c, f * 0.5);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_parameters_are_all_reported() {
        let Err(Error::Invalid(msgs)) = HealthSystem::new(&ParamSet::new()) else { panic!("an empty parameter set must be rejected") };
        assert!(msgs.len() > 1000, "every undefined key is listed, not just the first: {}", msgs.len());
        assert!(msgs.iter().any(|m| m.contains("health.mortality.qx_per1000.female.a0")));
    }

    #[test]
    fn model_builds_from_the_shipped_parameters() {
        let hs = HealthSystem::from_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../../params/health")).expect("builds");
        let p = hs.params();
        // The life table is reproduced by the tabulated hazards at the knots (annual probability).
        let q = 1.0 - (-p.mort.hazard[0][65]).exp();
        assert!((q - 0.0097).abs() < 0.0006, "female q65 {q}");
        // Dependency levels rise with frailty and with dementia stage.
        let a = &p.aging;
        assert_eq!(a.level(0.1, 0), 0);
        assert!(a.level(0.95, 0) >= a.level(0.5, 0));
        assert!(a.level(0.1, 3) >= 2, "severe dementia needs high-level care whatever the frailty");
    }
}
