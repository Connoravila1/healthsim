//! Generic engine for persistent (chronic) conditions.
//!
//! Every persistent non-cancer condition shares one life cycle, driven by
//! the parameters `health.<condition>.*` and the static [`Spec`] table:
//!
//! 1. **Onset** from an age/sex incidence curve times the person's
//!    relative risk ([`crate::risk`]). New cases are undiagnosed.
//! 2. **Diagnosis** by symptomatic presentation (a work-up need that only
//!    produces a diagnosis if the care is actually received) or by detection at
//!    a wellness visit.
//! 3. **Treatment**: maintenance needs every `fill_months` (drugs, dialysis,
//!    therapy) plus monitoring visits. Care received within the grace period
//!    keeps the condition *treated*; treated cases become *controlled* with
//!    probability `ctrl_prob` (scaled by adherence and quality).
//! 4. **Consequences of care failure**: untreated/uncontrolled cases progress
//!    faster, remit less, carry a higher excess death hazard and disability,
//!    and raise risk of events (through [`crate::risk`]).
//!
//! Condition-specific mechanics (heart attacks, diabetic complications,
//! exacerbations, ...) live in the family modules.

use crate::common::*;
use crate::curves::{Loader, SexCurve, monthly, prob};
use crate::draws::Draws;
use crate::params::{ApplyArgs, Args, Params};
use crate::risk::Out;
use crate::state::{CondState, PersonHealth, fl};
use hs_core::care::{ConditionCode, Consequence, ServiceLine, Urgency};

/// Static description of how a condition is worked up and treated.
pub struct Spec {
    /// The condition.
    pub cond: Cond,
    /// Number of stages.
    pub n: u8,
    /// Work-up needs raised when the person presents with symptoms: (service, units).
    pub workup: &'static [(ServiceLine, f32)],
    /// Urgency of the work-up.
    pub workup_urg: Urgency,
    /// Treatment lines by stage 1..=3: (service, relative units). Absolute
    /// units = `health.<cond>.primary_units` x relative x months per fill.
    pub primary: [&'static [(ServiceLine, f32)]; 3],
    /// Monitoring lines (service, minimum stage). Visits per year are the
    /// parameters `health.<cond>.visits.<service>`.
    pub monitor: &'static [(ServiceLine, u8)],
}

use ServiceLine as S;

const RX: &[(S, f32)] = &[(S::PharmacyGeneric, 1.0)];
const NONE: &[(S, f32)] = &[];

/// The specs of every generic condition.
pub static SPECS: &[Spec] = &[
    Spec { cond: Cond::Hypertension, n: 1, workup: &[(S::PrimaryCare, 1.0)], workup_urg: Urgency::Scheduled, primary: [RX, RX, RX], monitor: &[(S::PrimaryCare, 1), (S::Lab, 1)] },
    Spec { cond: Cond::Cad, n: 1, workup: &[(S::SpecialistVisit, 1.0), (S::Imaging, 1.0), (S::Lab, 1.0)], workup_urg: Urgency::Urgent, primary: [RX, RX, RX], monitor: &[(S::SpecialistVisit, 1), (S::Lab, 1)] },
    Spec { cond: Cond::StrokeHx, n: 3, workup: &[], workup_urg: Urgency::Scheduled, primary: [RX, RX, RX], monitor: &[(S::PrimaryCare, 1), (S::SpecialistVisit, 1), (S::Rehab, 2)] },
    Spec { cond: Cond::HeartFailure, n: 3, workup: &[(S::SpecialistVisit, 1.0), (S::Imaging, 1.0), (S::Lab, 1.0)], workup_urg: Urgency::Urgent, primary: [RX, RX, RX], monitor: &[(S::SpecialistVisit, 1), (S::Lab, 1)] },
    Spec { cond: Cond::Diabetes2, n: 1, workup: &[(S::PrimaryCare, 1.0), (S::Lab, 1.0)], workup_urg: Urgency::Scheduled, primary: [&[(S::PharmacyGeneric, 1.0), (S::PharmacyBrand, 0.0)], RX, RX], monitor: &[(S::PrimaryCare, 1), (S::Lab, 1), (S::SpecialistVisit, 1)] },
    Spec { cond: Cond::Diabetes1, n: 1, workup: &[(S::Emergency, 1.0), (S::Lab, 2.0)], workup_urg: Urgency::Urgent, primary: [&[(S::PharmacyBrand, 1.0)], RX, RX], monitor: &[(S::SpecialistVisit, 1), (S::Lab, 1)] },
    Spec { cond: Cond::Ckd, n: 2, workup: &[(S::PrimaryCare, 1.0), (S::Lab, 2.0)], workup_urg: Urgency::Scheduled, primary: [RX, RX, RX], monitor: &[(S::SpecialistVisit, 1), (S::Lab, 1)] },
    Spec { cond: Cond::Esrd, n: 2, workup: &[], workup_urg: Urgency::Urgent, primary: [&[(S::Dialysis, 1.0)], &[(S::PharmacySpecialty, 1.0)], NONE], monitor: &[(S::SpecialistVisit, 1), (S::Lab, 1)] },
    Spec { cond: Cond::DiabeticFoot, n: 1, workup: &[], workup_urg: Urgency::Scheduled, primary: [NONE, NONE, NONE], monitor: &[(S::SpecialistVisit, 1), (S::Rehab, 1)] },
    Spec { cond: Cond::Copd, n: 3, workup: &[(S::PrimaryCare, 1.0), (S::Imaging, 1.0), (S::Lab, 1.0)], workup_urg: Urgency::Scheduled, primary: [&[(S::PharmacyBrand, 1.0)], &[(S::PharmacyBrand, 1.0)], &[(S::PharmacyBrand, 1.0)]], monitor: &[(S::PrimaryCare, 1), (S::SpecialistVisit, 2), (S::Rehab, 3)] },
    Spec { cond: Cond::Asthma, n: 2, workup: &[(S::PrimaryCare, 1.0), (S::Lab, 1.0)], workup_urg: Urgency::Scheduled, primary: [&[(S::PharmacyGeneric, 0.5)], &[(S::PharmacyBrand, 1.0)], NONE], monitor: &[(S::PrimaryCare, 1)] },
    Spec { cond: Cond::Depression, n: 1, workup: &[(S::PrimaryCare, 1.0)], workup_urg: Urgency::Scheduled, primary: [&[(S::MentalHealth, 2.0), (S::PharmacyGeneric, 1.0)], NONE, NONE], monitor: &[(S::PrimaryCare, 1)] },
    Spec { cond: Cond::Smi, n: 1, workup: &[(S::MentalHealth, 1.0), (S::PrimaryCare, 1.0)], workup_urg: Urgency::Urgent, primary: [&[(S::PharmacyGeneric, 1.0), (S::MentalHealth, 1.0)], NONE, NONE], monitor: &[(S::SpecialistVisit, 1), (S::Lab, 1)] },
    Spec { cond: Cond::SubstanceUse, n: 2, workup: &[(S::PrimaryCare, 1.0)], workup_urg: Urgency::Scheduled, primary: [&[(S::SubstanceUse, 2.0)], &[(S::SubstanceUse, 2.0), (S::PharmacyGeneric, 1.0)], NONE], monitor: &[(S::PrimaryCare, 1)] },
    Spec { cond: Cond::Dementia, n: 3, workup: &[(S::SpecialistVisit, 1.0), (S::Imaging, 1.0), (S::Lab, 1.0)], workup_urg: Urgency::Scheduled, primary: [&[(S::PharmacyGeneric, 1.0)], &[(S::PharmacyGeneric, 1.0)], NONE], monitor: &[(S::SpecialistVisit, 1), (S::PrimaryCare, 1)] },
    Spec { cond: Cond::Osteoarthritis, n: 3, workup: &[(S::PrimaryCare, 1.0), (S::Imaging, 1.0)], workup_urg: Urgency::Scheduled, primary: [&[(S::PharmacyGeneric, 0.5)], RX, RX], monitor: &[(S::PrimaryCare, 1), (S::SpecialistVisit, 2), (S::Rehab, 2)] },
    Spec { cond: Cond::JointReplacement, n: 1, workup: &[], workup_urg: Urgency::Scheduled, primary: [NONE, NONE, NONE], monitor: &[(S::SpecialistVisit, 1)] },
    Spec { cond: Cond::BackPain, n: 1, workup: &[(S::PrimaryCare, 1.0), (S::Imaging, 0.3)], workup_urg: Urgency::Scheduled, primary: [&[(S::PharmacyGeneric, 0.5), (S::Rehab, 1.0)], NONE, NONE], monitor: &[(S::PrimaryCare, 1)] },
    Spec { cond: Cond::Congenital, n: 2, workup: &[], workup_urg: Urgency::Scheduled, primary: [&[(S::PharmacyGeneric, 0.5)], &[(S::PharmacyGeneric, 0.5)], NONE], monitor: &[(S::SpecialistVisit, 1), (S::Imaging, 2)] },
];

/// Parameter-key segment of a service line.
pub fn svc_key(s: ServiceLine) -> &'static str {
    match s {
        S::PrimaryCare => "primary_care",
        S::SpecialistVisit => "specialist_visit",
        S::Lab => "lab",
        S::Imaging => "imaging",
        S::Rehab => "rehab",
        S::MentalHealth => "mental_health",
        S::Telehealth => "telehealth",
        _ => "other",
    }
}

/// Resolved parameters of one generic condition.
#[derive(Clone, Debug)]
pub struct ChronParams {
    /// Index into [`SPECS`].
    pub spec: usize,
    /// Onset hazard per month for the average person, if the condition has an incidence curve.
    pub inc: Option<SexCurve>,
    /// Monthly hazard of presenting with symptoms while undiagnosed.
    pub presents: f32,
    /// Probability that an undiagnosed case is found at a wellness visit.
    pub wellness_detect: f32,
    /// Probability that treatment achieves control (at adherence 1, reference quality).
    pub ctrl_prob: f32,
    /// Months without treatment after which control is lost.
    pub grace: u8,
    /// Months between maintenance fills.
    pub fill: u8,
    /// Monthly stage-up hazard when treated and controlled.
    pub prog_ctrl: [f32; 3],
    /// Monthly stage-up hazard when untreated or uncontrolled.
    pub prog_unctrl: [f32; 3],
    /// Monthly remission hazard when controlled.
    pub remit_ctrl: f32,
    /// Monthly remission hazard when not controlled.
    pub remit_unctrl: f32,
    /// Monthly excess death hazard by stage, when controlled.
    pub mort: [f32; 3],
    /// Multiplier on `mort` when untreated.
    pub mort_unctrl: f32,
    /// Months over which the untreated excess builds up after treatment lapses.
    pub mort_ramp: f32,
    /// Exponent of the age gradient of the excess hazard: `(age / 70)^e`, age held at 30..=100.
    pub mort_age_exp: f32,
    /// Sensitivity of the hazard to care quality (hazard x kq x (q_ref - q)).
    pub kq: f32,
    /// Disability weight by stage.
    pub dis: [f32; 3],
    /// Added disability when not controlled.
    pub dis_unctrl: f32,
    /// Annual cost by stage (USD), treated.
    pub cost: [f32; 3],
    /// Cost multiplier when not controlled.
    pub cost_unctrl: f32,
    /// Units per month of treatment (multiplies the spec's relative units).
    pub units: f32,
    /// Months between monitoring visits for each spec monitor line (0 = none).
    pub mon_interval: [u16; 4],
    /// Prevalence (fraction) of the starting population.
    pub prev: SexCurve,
    /// Share of prevalent cases that are diagnosed at the start.
    pub dx_share: f32,
    /// Share of diagnosed cases that are controlled at the start.
    pub ctrl_share: f32,
    /// Relative weights of stages 1..=3 among prevalent cases.
    pub stage_w: [f32; 3],
}

impl ChronParams {
    /// Load the parameters of `SPECS[spec]`.
    pub fn load(ld: &Loader, spec: usize, fill_default: f32) -> ChronParams {
        let sp = &SPECS[spec];
        let k = sp.cond.key();
        let p = |f: &str| format!("health.{k}.{f}");
        let n = sp.n as usize;
        let arr = |f: &str, scale: f32, req: bool| -> [f32; 3] {
            std::array::from_fn(|i| {
                if i < n {
                    let key = p(&format!("{f}.s{}", i + 1));
                    if req { ld.f(&key) * scale } else { ld.opt(&key, 0.0) * scale }
                } else {
                    0.0
                }
            })
        };
        let has_inc = ld.has(&p("inc.a0"));
        let mut mon = [0u16; 4];
        for (i, (line, _)) in sp.monitor.iter().enumerate().take(4) {
            let v = ld.f(&p(&format!("visits.{}", svc_key(*line))));
            mon[i] = if v > 0.0 { (12.0 / v).round().max(1.0) as u16 } else { 0 };
        }
        ChronParams {
            spec,
            inc: has_inc.then(|| ld.sex_curve(&p("inc"), 1.0 / 12_000.0)),
            presents: monthly(ld.f(&p("presents_annual"))),
            wellness_detect: ld.f(&p("wellness_detect")),
            ctrl_prob: ld.f(&p("ctrl_prob")),
            grace: ld.f(&p("grace_months")) as u8,
            fill: ld.opt(&p("fill_months"), fill_default) as u8,
            prog_ctrl: arr("prog_controlled_annual", 1.0 / 12.0, false),
            prog_unctrl: arr("prog_uncontrolled_annual", 1.0 / 12.0, false),
            remit_ctrl: ld.opt(&p("remit_controlled_annual"), 0.0) / 12.0,
            remit_unctrl: ld.opt(&p("remit_uncontrolled_annual"), 0.0) / 12.0,
            mort: arr("excess_mortality_annual", 1.0 / 12.0, false),
            mort_unctrl: ld.opt(&p("excess_mortality_untreated_mult"), 1.0),
            mort_ramp: ld.opt(&p("excess_mortality_ramp_months"), 6.0),
            mort_age_exp: ld.opt(&p("excess_mortality_age_exponent"), 0.0),
            kq: ld.opt(&p("quality_sensitivity"), 0.0),
            dis: arr("disability", 1.0, true),
            dis_unctrl: ld.opt(&p("disability_uncontrolled_add"), 0.0),
            cost: arr("cost_annual_usd", 1.0, true),
            cost_unctrl: ld.opt(&p("cost_uncontrolled_mult"), 1.0),
            units: ld.opt(&p("primary_units"), 1.0),
            mon_interval: mon,
            prev: ld.sex_curve(&p("prevalence"), 1.0),
            dx_share: ld.f(&p("prevalence_diagnosed_share")),
            ctrl_share: ld.f(&p("prevalence_controlled_share")),
            stage_w: arr("prevalence_stage_weight", 1.0, true),
        }
    }

    /// The static spec.
    #[inline]
    pub fn spec(&self) -> &'static Spec {
        &SPECS[self.spec]
    }
}

/// Probability that treatment received now achieves control.
fn control_prob(cp: &ChronParams, ph: &PersonHealth, q_ref: f32, quality: f32) -> f32 {
    let adh = 0.4 + 0.6 * ph.adherence;
    let qf = (1.0 + 0.6 * (quality - q_ref)).clamp(0.5, 1.3);
    (cp.ctrl_prob * adh * qf).clamp(0.0, 0.98)
}

impl Params {
    /// Excess-death hazard of a generic condition, split by what drives it.
    pub fn chronic_hazard(&self, cp: &ChronParams, s: &CondState, ph: &PersonHealth, age: u32) -> Haz {
        let base = cp.mort[(s.stage as usize).clamp(1, 3) - 1] * (age.clamp(30, 100) as f32 / 70.0).powf(cp.mort_age_exp);
        if base <= 0.0 {
            return Haz::default();
        }
        let m = cp.mort_unctrl;
        let treated = s.flag(fl::TREATED);
        let actual = if s.controlled() {
            base
        } else if treated {
            base * (1.0 + (m - 1.0) * 0.5)
        } else {
            // Treatment that lapsed recently has not yet lost its protection: the excess builds up over `mort_ramp` months.
            let lapse = if s.dx() { (s.a.saturating_sub(cp.grace) as f32 / cp.mort_ramp.max(0.5)).clamp(0.0, 1.0) } else { 1.0 };
            base * (1.0 + (m - 1.0) * lapse)
        };
        // Counterfactual: the same person if the care had been received in time (diagnosed, treated,
        // with the population's chance of control). Only a recorded care failure (`b > 0`: a forgone
        // or late fill or work-up) separates the two; being undiagnosed or not yet treated for
        // reasons other than a failed need is not attributed to the health system.
        let cf_mult = 1.0 + (m - 1.0) * (1.0 - cp.ctrl_prob);
        let cf = if s.b > 0 { (base * cf_mult).min(actual) } else { actual };
        let quality = if treated { actual * cp.kq * (self.risk.rf.q_ref - ph.quality) } else { 0.0 };
        Haz { cf, forgone: actual - cf, delayed: 0.0, quality }
    }

    /// Disability weight of a generic condition.
    pub fn chronic_disability(&self, cp: &ChronParams, s: &CondState) -> f32 {
        if !s.has() {
            return 0.0;
        }
        let d = cp.dis[(s.stage as usize).clamp(1, 3) - 1];
        if s.controlled() { d } else { d + cp.dis_unctrl }
    }

    /// Expected annual cost (USD) of a generic condition.
    pub fn chronic_cost(&self, cp: &ChronParams, s: &CondState, ph: &PersonHealth) -> f32 {
        if !s.has() {
            return 0.0;
        }
        let c = cp.cost[(s.stage as usize).clamp(1, 3) - 1];
        let c = if s.controlled() || !s.dx() { c } else { c * cp.cost_unctrl };
        c * ph.cost_mult
    }

    /// The consequence of forgoing this condition's treatment need now.
    pub fn maintenance_consequence(&self, cp: &ChronParams, s: &CondState, who: &Who) -> Consequence {
        let st = (s.stage as usize).clamp(1, 3) - 1;
        let base = cp.mort[st] * 12.0;
        let direct = base * (cp.mort_unctrl - 1.0);
        // Indirect: heart attack and stroke risk raised by uncontrolled blood pressure and glucose.
        let indirect = match cp.spec().cond {
            Cond::Hypertension => {
                let r = &self.risk.rr[Out::Mi.idx()];
                (r.htn_u / r.htn_c.max(0.1) - 1.0).max(0.0) * self.cvd.annual_death_risk(who.age, who.female)
            }
            Cond::Diabetes2 | Cond::Diabetes1 => {
                0.5 * self.cvd.annual_death_risk(who.age, who.female) * (cp.mort_unctrl - 1.0).max(0.0) * 0.3
            }
            _ => 0.0,
        };
        let accel = if cp.prog_ctrl[st] > 0.0 { (cp.prog_unctrl[st] / cp.prog_ctrl[st] - 1.0).clamp(0.0, 3.0) } else { 0.0 };
        cons(direct + indirect, cp.dis_unctrl * 0.02, accel, cp.cost_unctrl)
    }

    /// Step every generic condition one month: onset, progression, remission,
    /// symptomatic presentation and the maintenance needs.
    pub(crate) fn step_chronic(&self, a: &mut Args) {
        let mut d = Draws::new(a.clk, a.who.id, salt::CVD ^ 0x100);
        let now = a.clk.month;
        // Monitoring visits of several conditions are one visit in practice: one per service line and month.
        let mut monitored = 0u32;
        for cp in self.chron.iter() {
            let spec = cp.spec();
            let ci = spec.cond.idx();
            let mut s = a.ph.c[ci];
            if s.stage == 0 {
                let Some(inc) = &cp.inc else { continue };
                let base = inc.at(a.who.age, a.who.female);
                if base <= 0.0 {
                    continue;
                }
                let mult = Out::of_cond(spec.cond).map_or(1.0, |o| self.risk.mult(o, a.who, a.ph));
                if d.u(ci as u32 * 4) < prob(base * mult) as f64 {
                    self.onset_cond(a, spec.cond);
                }
                continue;
            }
            // Existing condition.
            s.months = s.months.saturating_add(1);
            let dx = s.dx();
            if dx {
                s.a = s.a.saturating_add(1);
                if s.a > cp.grace {
                    s.set_flag(fl::TREATED, false);
                    s.set_flag(fl::CTRL, false);
                }
            }
            let treated = s.flag(fl::TREATED);
            let ctrl = s.controlled();
            let accel = if a.ph.accel_left > 0 { 1.0 + a.ph.accel } else { 1.0 };
            // Progression and remission (independent uniforms 1 and 2).
            let st = (s.stage as usize).min(3) - 1;
            if s.stage < spec.n {
                let h = if ctrl { cp.prog_ctrl[st] } else { cp.prog_unctrl[st] * accel };
                if h > 0.0 && d.u(ci as u32 * 4 + 1) < prob(h) as f64 {
                    s.stage += 1;
                }
            }
            let rh = if ctrl { cp.remit_ctrl } else if treated { (cp.remit_ctrl + cp.remit_unctrl) * 0.5 } else { cp.remit_unctrl };
            if rh > 0.0 && d.u(ci as u32 * 4 + 2) < prob(rh) as f64 {
                s = CondState::default();
                a.ph.c[ci] = s;
                continue;
            }
            // Symptomatic presentation while undiagnosed.
            if !dx && cp.presents > 0.0 && !spec.workup.is_empty() {
                let h = cp.presents * (0.4 + 1.2 * a.who.care_seeking);
                if d.u(ci as u32 * 4 + 3) < prob(h) as f64 {
                    let ep = a.ph.new_episode(a.who.id);
                    let cons_ = self.workup_consequence(cp, &s);
                    for (svc, units) in spec.workup {
                        a.e.need(a.who, now, ep, spec.cond.code(), *svc, spec.workup_urg, *units, false, 1, cons_);
                    }
                }
            }
            // Maintenance needs for diagnosed cases.
            if dx {
                let phase = (s.months as u32 + a.ph.stagger as u32) % cp.fill.max(1) as u32;
                let lines = spec.primary[st.min(2)];
                if phase == 0 && !lines.is_empty() {
                    let ep = a.ph.new_episode(a.who.id);
                    let mut c = self.maintenance_consequence(cp, &s, a.who);
                    // One missed month of treatment is not a year without it: dialysis can kill within weeks, a missed fill or visit rarely does.
                    let cap = if lines.iter().any(|(l, _)| *l == S::Dialysis) { 0.35 } else { 0.02 };
                    c.added_mortality_hazard = c.added_mortality_hazard.min(cap);
                    for (svc, rel) in lines {
                        if *rel <= 0.0 {
                            continue;
                        }
                        let units = cp.units * rel * cp.fill as f32;
                        a.e.need(a.who, now, ep, spec.cond.code(), *svc, Urgency::Maintenance, units, *svc != S::Dialysis, 1, c);
                    }
                }
                for (i, (svc, min_stage)) in spec.monitor.iter().enumerate().take(4) {
                    let iv = cp.mon_interval[i] as u32;
                    if iv > 0 && s.stage >= *min_stage && monitored & (1 << svc.index()) == 0 && (s.months as u32 + a.ph.stagger as u32 + i as u32 * 5).is_multiple_of(iv) {
                        monitored |= 1 << svc.index();
                        let ep = a.ph.new_episode(a.who.id);
                        let c = cons(0.0, 0.0, 0.0, 1.0 + (cp.cost_unctrl - 1.0) * 0.1);
                        a.e.need(a.who, now, ep, spec.cond.code(), *svc, Urgency::Maintenance, 1.0, true, 3, c);
                    }
                }
            }
            a.ph.c[ci] = s;
        }
    }

    fn workup_consequence(&self, cp: &ChronParams, s: &CondState) -> Consequence {
        let st = (s.stage as usize).clamp(1, 3) - 1;
        cons(cp.mort[st] * 12.0 * (cp.mort_unctrl - 1.0) * 0.5, 0.0, 0.5, 1.0 + (cp.cost_unctrl - 1.0) * 0.3)
    }

    /// A new case starts (hook for condition-specific onset side effects).
    pub(crate) fn onset_cond(&self, a: &mut Args, c: Cond) {
        let s = a.ph.cond_mut(c);
        *s = CondState { stage: 1, ..CondState::default() };
        match c {
            Cond::Diabetes2 | Cond::Diabetes1 => {}
            Cond::SubstanceUse => {}
            _ => {}
        }
        a.e.onset(a.who, c.code().0);
    }

    /// Apply the result of a work-up or treatment need of a generic condition.
    pub(crate) fn apply_chronic(&self, a: &mut ApplyArgs, cp: &ChronParams) {
        let ci = cp.spec().cond.idx();
        let need = a.need;
        let res = a.res;
        let mut s = a.ph.c[ci];
        if !s.has() {
            return;
        }
        let timely = res.is_timely(need);
        let delayed = res.is_delayed(need);
        match need.urgency {
            Urgency::Maintenance => {
                let primary = cp.spec().primary[(s.stage as usize).clamp(1, 3) - 1].iter().any(|(svc, _)| *svc == need.service);
                if primary {
                    if res.received {
                        s.a = if timely { 0 } else { res.delay_months.min(cp.grace + 1) };
                        s.b = u8::from(s.a > cp.grace);
                        if s.a <= cp.grace {
                            s.set_flag(fl::TREATED, true);
                            if !s.controlled() {
                                let p = control_prob(cp, a.ph, self.risk.rf.q_ref, res.quality);
                                let mut d = Draws::new(a.clk, a.who_id, salt::CONTROL);
                                if d.hit(ci as u32, p) {
                                    s.set_flag(fl::CTRL, true);
                                }
                            }
                        }
                    } else {
                        s.b = 1;
                        s.a = s.a.saturating_add(cp.fill.max(1));
                        if s.a > cp.grace {
                            s.set_flag(fl::TREATED, false);
                            s.set_flag(fl::CTRL, false);
                        }
                    }
                    if !timely && !delayed {
                        // forgone: permanent damage and acceleration from the consequence
                        a.care_failure(&need.consequence_if_forgone, 1.0);
                    } else if delayed {
                        let f = a.delay_fraction();
                        a.care_failure(&need.consequence_if_forgone, f * 0.5);
                    }
                }
            }
            _ => {
                // Work-up (presentation): diagnosis only if the care is received.
                if res.received && !s.dx() {
                    let mut d = Draws::new(a.clk, a.who_id, salt::DX);
                    if d.hit(ci as u32, self.gp.workup_sensitivity) {
                        s.set_flag(fl::DX, true);
                        s.months = 0;
                        s.b = 0;
                        s.a = cp.grace.saturating_add(1); // untreated until the first fill is received
                        a.diagnosed(cp.spec().cond);
                    }
                } else if !res.received {
                    s.b = 1;
                    a.care_failure(&need.consequence_if_forgone, 0.2);
                }
            }
        }
        a.ph.c[ci] = s;
    }

    /// Detection of undiagnosed generic conditions at a received wellness visit.
    pub(crate) fn wellness_detect_chronic(&self, a: &mut ApplyArgs) {
        let mut d = Draws::new(a.clk, a.who_id, salt::WELLNESS);
        for cp in self.chron.iter() {
            let ci = cp.spec().cond.idx();
            let s = a.ph.c[ci];
            if s.has() && !s.dx() && cp.wellness_detect > 0.0 && d.hit(ci as u32, cp.wellness_detect) {
                let st = &mut a.ph.c[ci];
                st.set_flag(fl::DX, true);
                st.months = 0;
                st.b = 0;
                st.a = cp.grace.saturating_add(1);
                a.diagnosed(cp.spec().cond);
            }
        }
    }
}

/// The code of a [`Cond`] as a condition code (convenience for matching).
#[inline]
pub fn cond_code(c: Cond) -> ConditionCode {
    c.code()
}
