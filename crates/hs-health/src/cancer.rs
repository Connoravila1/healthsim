//! Cancers: breast, colorectal, lung, prostate and an aggregate of the rest.
//!
//! # Mechanism
//!
//! * **Onset** (preclinical, localized, undiagnosed) from an incidence curve
//!   (SEER) times relative risk (smoking for lung, weight, colonoscopy for
//!   colorectal, prevention score).
//! * **Preclinical progression** localized -> regional -> distant at fixed
//!   hazards. Prostate (and optionally others) has an *indolent* share that never
//!   progresses or kills (overdiagnosis).
//! * **Detection** is either symptomatic (a work-up need is raised; the cancer
//!   is diagnosed only if the work-up care is *received*) or by a screening test
//!   received while the cancer is still preclinical (sensitivity by stage).
//!   Screening therefore shifts the stage at diagnosis, and a person without
//!   access to care is diagnosed later and at a later stage.
//! * **Treatment plan** drawn at diagnosis (surgery, chemotherapy, radiation
//!   indicated or not, by stage). Each monthly step of the plan is a care need
//!   carrying a weight; the share of the *due* plan that was received timely,
//!   late or never sets the treated fraction `e`.
//! * **Survival**: monthly death hazard is the geometric blend
//!   `h_untreated^(1-e) * h_treated^e` of the stage-specific SEER relative
//!   survival (treated) and an assumed untreated survival, times a quality
//!   term. Counterfactual hazard is `h_treated`. Localized and regional cancers are
//!   considered cured after `cure_months` without death.
//!
//! # Simplifications
//! Cancer sub-types, recurrence after remission, second primaries and the
//! cost of palliative care at the end of life are not modelled separately.

use crate::common::*;
use crate::curves::{Loader, SexCurve, monthly, prob};
use crate::draws::Draws;
use crate::params::{ApplyArgs, Args, Params};
use crate::risk::Out;
use crate::state::{CondState, PersonHealth, fl};
use hs_core::care::{CareNeed, Consequence, ServiceLine, Urgency};

/// Longest plan, in months after diagnosis, that the plan tables cover.
const PLAN_MAX: usize = 20;

/// Parameters of one cancer site.
#[derive(Clone, Debug)]
pub struct Site {
    /// Which sexes can have it: `None` both, `Some(true)` women only, `Some(false)` men only.
    pub only: Option<bool>,
    /// Onset hazard per month for the average person.
    pub inc: SexCurve,
    /// Monthly preclinical progression hazards (localized to regional, regional to distant).
    pub prog: [f32; 2],
    /// Monthly hazard of presenting with symptoms, by stage.
    pub present: [f32; 3],
    /// Screening sensitivity by stage.
    pub sens: [f32; 3],
    /// Monthly death hazard when fully treated, by stage.
    pub h_t: [f32; 3],
    /// Monthly death hazard when untreated, by stage.
    pub h_u: [f32; 3],
    /// Chance that surgery, chemotherapy and radiation are in the plan, by stage.
    pub p_surg: [f32; 3],
    /// ... chemotherapy.
    pub p_chemo: [f32; 3],
    /// ... radiation.
    pub p_rad: [f32; 3],
    /// Surgery units (cases or bed-days).
    pub surg_units: f32,
    /// Chemotherapy cycles (stages 1-2).
    pub cycles: u8,
    /// Specialty-drug units per chemotherapy cycle.
    pub chemo_rx: f32,
    /// Radiation sessions in the whole course.
    pub rad_sessions: f32,
    /// Share of onsets that are indolent.
    pub indolent: f32,
    /// Annual cost in the first year after diagnosis by stage (USD).
    pub cost_first: [f32; 3],
    /// Annual cost of follow-up (USD).
    pub cost_after: f32,
    /// Months of adjuvant (hormonal) drug therapy after the plan.
    pub adjuvant_months: u16,
    /// Quality sensitivity of the death hazard.
    pub kq: f32,
}

/// Cancer parameters.
#[derive(Clone, Debug)]
pub struct CancerParams {
    /// Sites in [`Cond::cancer`] order.
    pub site: Vec<Site>,
    /// Plan weight of surgery.
    pub w_surg: f32,
    /// ... chemotherapy.
    pub w_chemo: f32,
    /// ... radiation.
    pub w_rad: f32,
    /// Months over which radiation is delivered.
    pub rad_months: u8,
    /// Months of palliative systemic treatment for distant cancer.
    pub pall_months: u8,
    /// Months after which localized and regional cancers count as cured.
    pub cure_months: u16,
    /// Monthly hazard of re-presenting after a first presentation that did not lead to diagnosis.
    pub represent: f32,
    /// Disability while in treatment.
    pub dis_treat: f32,
    /// ... metastatic disease.
    pub dis_meta: f32,
    /// ... survivors.
    pub dis_surv: f32,
    /// Progression speed of diagnosed cancers relative to untreated, at no treatment.
    pub prog_untreated: f32,
    /// Reduction of colorectal incidence after a colonoscopy in the last 10 years.
    pub colo_reduction: f32,
    /// Cost multiplier of later treatment if the cancer is left to advance.
    pub cost_late: f32,
    /// Months between surveillance visits.
    pub survey_interval: u16,
    /// Prevalence (diagnosed cases and survivors) by site.
    pub prev: Vec<SexCurve>,
    /// Stage mix of prevalent cases by site.
    pub stage_w: Vec<[f32; 3]>,
}

impl CancerParams {
    /// Load.
    pub fn load(ld: &Loader) -> Self {
        let site = (0..5)
            .map(|i| {
                let c = Cond::cancer(i);
                let p = |f: &str| format!("health.{}.{f}", c.key());
                let a3 = |f: &str| -> [f32; 3] { std::array::from_fn(|s| ld.f(&p(&format!("{f}.s{}", s + 1)))) };
                let surv = |f: &str| -> [f32; 3] { a3(f).map(|s| -s.clamp(0.001, 0.9999).ln() / 60.0) };
                Site {
                    only: match i {
                        0 => Some(true),
                        3 => Some(false),
                        _ => None,
                    },
                    inc: ld.sex_curve(&p("inc"), 1.0 / 12_000.0),
                    prog: [monthly(ld.f(&p("progression_annual.s1"))), monthly(ld.f(&p("progression_annual.s2")))],
                    present: a3("presentation_annual").map(monthly),
                    sens: a3("screen_sensitivity"),
                    h_t: surv("survival5_treated"),
                    h_u: surv("survival5_untreated"),
                    p_surg: a3("p_surgery"),
                    p_chemo: a3("p_chemotherapy"),
                    p_rad: a3("p_radiation"),
                    surg_units: ld.f(&p("surgery_units")),
                    cycles: ld.f(&p("chemo_cycles")) as u8,
                    chemo_rx: ld.f(&p("chemo_drug_units_per_cycle")),
                    rad_sessions: ld.f(&p("radiation_sessions")),
                    indolent: ld.f(&p("indolent_share")),
                    cost_first: a3("cost_first_year_usd"),
                    cost_after: ld.f(&p("cost_followup_annual_usd")),
                    adjuvant_months: ld.f(&p("adjuvant_drug_months")) as u16,
                    kq: ld.f(&p("quality_sensitivity")),
                }
            })
            .collect();
        CancerParams {
            site,
            w_surg: ld.f("health.cancer.plan_weight.surgery"),
            w_chemo: ld.f("health.cancer.plan_weight.chemotherapy"),
            w_rad: ld.f("health.cancer.plan_weight.radiation"),
            rad_months: ld.f("health.cancer.radiation_months") as u8,
            pall_months: ld.f("health.cancer.palliative_months") as u8,
            cure_months: ld.f("health.cancer.cure_months") as u16,
            represent: monthly(ld.f("health.cancer.represent_annual")),
            dis_treat: ld.f("health.cancer.disability.treatment"),
            dis_meta: ld.f("health.cancer.disability.metastatic"),
            dis_surv: ld.f("health.cancer.disability.survivor"),
            prog_untreated: ld.f("health.cancer.progression_untreated_mult"),
            colo_reduction: ld.f("health.cancer.colonoscopy_incidence_reduction"),
            cost_late: ld.f("health.cancer.late_treatment_cost_mult"),
            survey_interval: ld.f("health.cancer.surveillance_interval_months") as u16,
            prev: (0..5).map(|i| ld.sex_curve(&format!("health.{}.prevalence", Cond::cancer(i).key()), 1.0)).collect(),
            stage_w: (0..5)
                .map(|i| std::array::from_fn(|s| ld.f(&format!("health.{}.prevalence_stage_weight.s{}", Cond::cancer(i).key(), s + 1))))
                .collect(),
        }
    }
}

/// What the plan asks for in one month after diagnosis.
#[derive(Clone, Copy, Debug, Default)]
struct PlanMonth {
    surg: f32,
    chemo: f32,
    rad: f32,
}

impl CancerParams {
    fn indicated(&self, site: &Site, stage: u8, flags: u8) -> (bool, bool, bool) {
        let _ = site;
        (flags & fl::SURG != 0 && stage < 3, flags & fl::CHEMO != 0, flags & fl::RAD != 0)
    }

    /// Weights of the plan in month `m` after diagnosis (normalised so the whole plan sums to 1).
    fn plan_month(&self, site: &Site, stage: u8, flags: u8, m: u32) -> PlanMonth {
        let (s, c, r) = self.indicated(site, stage, flags);
        let (ws, wc, wr) = (
            if s { self.w_surg } else { 0.0 },
            if c { self.w_chemo } else { 0.0 },
            if r { self.w_rad } else { 0.0 },
        );
        let tot = (ws + wc + wr).max(1e-6);
        let base = if s && stage < 3 { 2 } else { 1 };
        let cycles = if stage >= 3 { self.pall_months } else { site.cycles } as u32;
        let radm = if stage >= 3 { 1 } else { self.rad_months.max(1) as u32 };
        let mut pm = PlanMonth::default();
        if s && stage < 3 && m == 1 {
            pm.surg = ws / tot;
        }
        if c && cycles > 0 && m >= base && m < base + cycles {
            pm.chemo = wc / tot / cycles as f32;
        }
        if r && m >= base && m < base + radm {
            pm.rad = wr / tot / radm as f32;
        }
        pm
    }

    /// Cumulative plan weight due through month `m`.
    fn plan_due(&self, site: &Site, stage: u8, flags: u8, m: u32) -> f32 {
        (1..=m.min(PLAN_MAX as u32)).map(|k| {
            let p = self.plan_month(site, stage, flags, k);
            p.surg + p.chemo + p.rad
        })
        .sum::<f32>()
        .min(1.0)
    }

    /// Fraction of the care due so far that was received in time (late care counts at `eta`).
    /// Returns `(e, share_forgone)` where `share_forgone` is the part of the shortfall due to care never received.
    fn treated_fraction(&self, site: &Site, s: &CondState, eta: f32) -> (f32, f32) {
        let due = self.plan_due(site, s.stage, s.flags, s.months as u32);
        if due <= 1e-4 {
            return (1.0, 1.0);
        }
        let f = s.a as f32 / 255.0;
        let d = s.b as f32 / 255.0 * (1.0 - eta);
        let e = (1.0 - (f + d) / due).clamp(0.0, 1.0);
        let share = if f + d > 1e-6 { f / (f + d) } else { 1.0 };
        (e, share)
    }

    /// Death hazard of a cancer.
    pub fn hazard(&self, c: Cond, s: &CondState, ph: &PersonHealth, eta: f32, q_ref: f32) -> Haz {
        let Some(i) = c.cancer_idx() else { return Haz::default() };
        let site = &self.site[i];
        if !s.has() || s.flag(fl::AUX) {
            return Haz::default(); // absent or indolent
        }
        let st = (s.stage as usize).clamp(1, 3) - 1;
        if !s.dx() {
            // Undiagnosed: deadly only once symptomatic and not localized.
            if s.flag(fl::SYMPT) && st >= 1 {
                return Haz { cf: site.h_t[st], forgone: site.h_u[st] - site.h_t[st], delayed: 0.0, quality: 0.0 };
            }
            return Haz::default();
        }
        if s.stage < 3 && s.months >= self.cure_months {
            return Haz::default(); // cured
        }
        let (e, share_f) = self.treated_fraction(site, s, eta);
        let (ht, hu) = (site.h_t[st], site.h_u[st]);
        let actual = hu.powf(1.0 - e) * ht.powf(e);
        let excess = actual - ht;
        let quality = actual * site.kq * (q_ref - ph.quality) * e;
        Haz { cf: ht, forgone: excess * share_f, delayed: excess * (1.0 - share_f), quality }
    }

    /// Disability weight.
    pub fn disability(&self, s: &CondState) -> f32 {
        if !s.has() || s.flag(fl::AUX) {
            return 0.0;
        }
        if !s.dx() {
            return if s.flag(fl::SYMPT) && s.stage >= 2 { 0.2 } else { 0.0 };
        }
        if s.stage >= 3 {
            self.dis_meta
        } else if s.months < 12 {
            self.dis_treat
        } else {
            self.dis_surv
        }
    }

    /// Expected annual cost (USD).
    pub fn cost(&self, c: Cond, s: &CondState) -> f32 {
        let Some(i) = c.cancer_idx() else { return 0.0 };
        if !s.dx() {
            return 0.0;
        }
        let site = &self.site[i];
        let st = (s.stage as usize).clamp(1, 3) - 1;
        if s.months < 12 || s.stage >= 3 { site.cost_first[st] } else { site.cost_after }
    }
}

impl Params {
    /// Cancer onset, progression, symptomatic presentation and the treatment plan's monthly needs.
    pub(crate) fn step_cancer(&self, a: &mut Args) {
        if a.who.age < 1 {
            return;
        }
        let mut d = Draws::new(a.clk, a.who.id, salt::CANCER);
        let now = a.clk.month;
        let cp = &self.cancer;
        for i in 0..5 {
            let c = Cond::cancer(i);
            let site = &cp.site[i];
            if site.only.is_some_and(|f| f != a.who.female) {
                continue;
            }
            let ci = c.idx();
            let base_u = (i * 8) as u32;
            let mut s = a.ph.c[ci];
            if s.stage == 0 {
                let h0 = site.inc.at(a.who.age, if site.only.is_some() { true } else { a.who.female });
                if h0 <= 0.0 {
                    continue;
                }
                let mut m = self.risk.mult(Out::of_cond(c).expect("cancer outcome"), a.who, a.ph);
                if c == Cond::Colorectal && a.ph.since_colo < 120 {
                    m *= 1.0 - cp.colo_reduction;
                }
                if d.u(base_u) < prob(h0 * m) as f64 {
                    let ind = d.u(base_u + 1) < site.indolent as f64;
                    a.ph.c[ci] = CondState { stage: 1, flags: if ind { fl::AUX } else { 0 }, months: 0, a: 0, b: 0 };
                    a.e.onset(a.who, c.code().0);
                }
                continue;
            }
            s.months = s.months.saturating_add(1);
            let indolent = s.flag(fl::AUX);
            let accel = if a.ph.accel_left > 0 { 1.0 + a.ph.accel } else { 1.0 };
            if !s.dx() {
                // Preclinical: progression and symptomatic presentation.
                if !indolent && s.stage < 3 && d.u(base_u + 2) < prob(site.prog[s.stage as usize - 1] * accel) as f64 {
                    s.stage += 1;
                }
                if !indolent {
                    let st = s.stage as usize - 1;
                    let h = if s.flag(fl::SYMPT) { site.present[st].max(cp.represent) } else { site.present[st] };
                    let h = h * (0.4 + 1.2 * a.who.care_seeking);
                    if d.u(base_u + 3) < prob(h) as f64 {
                        s.set_flag(fl::SYMPT, true);
                        let ep = a.ph.new_episode(a.who.id);
                        let cs = self.cancer_workup_consequence(site, st);
                        for (svc, u) in [(ServiceLine::SpecialistVisit, 1.0), (ServiceLine::Imaging, 1.5), (ServiceLine::Lab, 2.0), (ServiceLine::OutpatientSurgery, 0.5)] {
                            a.e.need(a.who, now, ep, c.code(), svc, Urgency::Urgent, u, false, 1, cs);
                        }
                    }
                }
            } else {
                // Diagnosed: untreated disease keeps progressing.
                let (e, _) = cp.treated_fraction(site, &s, self.gp.delay_efficacy);
                if !indolent && s.stage < 3 {
                    let h = site.prog[s.stage as usize - 1] * (1.0 - e) * cp.prog_untreated * accel;
                    if h > 0.0 && d.u(base_u + 2) < prob(h) as f64 {
                        s.stage += 1;
                    }
                }
                self.cancer_needs(a, c, site, &s);
            }
            a.ph.c[ci] = s;
        }
    }

    fn cancer_workup_consequence(&self, site: &Site, st: usize) -> Consequence {
        let ann = ((site.h_u[st] - site.h_t[st]) * 12.0).clamp(0.0, 1.0);
        cons(ann * 0.5, 0.0, 1.0, self.cancer.cost_late)
    }

    fn cancer_needs(&self, a: &mut Args, c: Cond, site: &Site, s: &CondState) {
        let cp = &self.cancer;
        let now = a.clk.month;
        let m = s.months as u32;
        let st = s.stage as usize - 1;
        let pm = cp.plan_month(site, s.stage, s.flags, m);
        let annual = ((site.h_u[st] - site.h_t[st]) * 12.0).clamp(0.0, 1.0);
        let mk = |w: f32| cons(annual * w, 0.02 * w, 1.0 * w, 1.0 + (cp.cost_late - 1.0) * w);
        let ep = if pm.surg + pm.chemo + pm.rad > 0.0 { Some(a.ph.new_episode(a.who.id)) } else { None };
        if let Some(ep) = ep {
            if pm.surg > 0.0 {
                let svc = if c == Cond::Breast { ServiceLine::OutpatientSurgery } else { ServiceLine::InpatientSurgical };
                a.e.need(a.who, now, ep, c.code(), svc, Urgency::Urgent, site.surg_units, false, 1, mk(pm.surg));
            }
            if pm.chemo > 0.0 {
                a.e.need(a.who, now, ep, c.code(), ServiceLine::OncologyChemo, Urgency::Urgent, 1.0, false, 1, mk(pm.chemo * 0.6));
                a.e.need(a.who, now, ep, c.code(), ServiceLine::PharmacySpecialty, Urgency::Urgent, site.chemo_rx, false, 1, mk(pm.chemo * 0.4));
            }
            if pm.rad > 0.0 {
                let radm = if s.stage >= 3 { 1.0 } else { cp.rad_months.max(1) as f32 };
                a.e.need(a.who, now, ep, c.code(), ServiceLine::OncologyRadiation, Urgency::Urgent, site.rad_sessions / radm, false, 1, mk(pm.rad));
            }
        }
        // Surveillance and adjuvant drugs after the plan.
        let plan_end = if s.stage >= 3 { cp.pall_months as u32 + 2 } else { 2 + site.cycles.max(cp.rad_months) as u32 };
        let nonplan = cons(0.0, 0.0, 0.0, 1.0 + (cp.cost_late - 1.0) * 0.1);
        if m > plan_end && s.stage < 3 && m < cp.cure_months as u32 + 12 {
            let iv = cp.survey_interval.max(1) as u32;
            if m.is_multiple_of(iv) {
                let ep = a.ph.new_episode(a.who.id);
                a.e.need(a.who, now, ep, c.code(), ServiceLine::SpecialistVisit, Urgency::Maintenance, 1.0, true, 3, nonplan);
                if m.is_multiple_of(12) {
                    a.e.need(a.who, now, ep, c.code(), ServiceLine::Imaging, Urgency::Maintenance, 1.0, true, 3, nonplan);
                }
            }
            if (m as u16) <= site.adjuvant_months + plan_end as u16 && m.is_multiple_of(3) {
                let ep = a.ph.new_episode(a.who.id);
                a.e.need(a.who, now, ep, c.code(), ServiceLine::PharmacyGeneric, Urgency::Maintenance, 3.0, true, 1, nonplan);
            }
        }
        if s.stage >= 3 && m > 1 {
            // Palliative support visits for everyone with distant disease.
            let ep = a.ph.new_episode(a.who.id);
            a.e.need(a.who, now, ep, c.code(), ServiceLine::SpecialistVisit, Urgency::Maintenance, 1.0, false, 1, nonplan);
        }
    }

    /// Make a diagnosis of cancer `c` (from a work-up or a screening test): draw the treatment plan.
    pub(crate) fn diagnose_cancer(&self, a: &mut ApplyArgs, c: Cond) {
        let i = c.cancer_idx().expect("cancer");
        let site = &self.cancer.site[i];
        let mut d = Draws::new(a.clk, a.who_id, salt::DX);
        let s = &mut a.ph.c[c.idx()];
        let st = s.stage as usize - 1;
        s.set_flag(fl::DX, true);
        s.set_flag(fl::SYMPT, false);
        s.months = 0;
        s.a = 0;
        s.b = 0;
        s.set_flag(fl::SURG, d.u(40 + i as u32 * 3) < site.p_surg[st] as f64);
        s.set_flag(fl::CHEMO, d.u(41 + i as u32 * 3) < site.p_chemo[st] as f64);
        s.set_flag(fl::RAD, d.u(42 + i as u32 * 3) < site.p_rad[st] as f64);
        a.diagnosed(c);
    }

    /// Apply the result of a cancer need (work-up, treatment, surveillance).
    pub(crate) fn apply_cancer(&self, a: &mut ApplyArgs, c: Cond) {
        let i = c.cancer_idx().expect("cancer");
        let site = &self.cancer.site[i];
        let s = a.ph.c[c.idx()];
        if !s.has() {
            return;
        }
        let res = a.res;
        let need = a.need;
        if !s.dx() {
            // Work-up of symptoms.
            if res.received && need.service == ServiceLine::Imaging {
                let mut d = Draws::new(a.clk, a.who_id, salt::DX);
                let sens = (site.sens[s.stage as usize - 1] * 0.5 + 0.5).min(0.98);
                if d.hit(60 + i as u32, sens) {
                    self.diagnose_cancer(a, c);
                }
            } else if !res.received {
                a.care_failure(&need.consequence_if_forgone, 0.3);
            }
            return;
        }
        if need.urgency != Urgency::Urgent {
            return;
        }
        let pm = self.cancer.plan_month(site, s.stage, s.flags, s.months as u32);
        let w = match need.service {
            ServiceLine::OutpatientSurgery | ServiceLine::InpatientSurgical => pm.surg,
            ServiceLine::OncologyChemo => pm.chemo * 0.6,
            ServiceLine::PharmacySpecialty => pm.chemo * 0.4,
            ServiceLine::OncologyRadiation => pm.rad,
            _ => 0.0,
        };
        let units = (w * 255.0).round() as u32;
        let st = &mut a.ph.c[c.idx()];
        if !res.received {
            st.a = (st.a as u32 + units).min(255) as u8;
            a.care_failure(&need.consequence_if_forgone, 1.0);
        } else if res.is_delayed(need) {
            st.b = (st.b as u32 + units).min(255) as u8;
            let f = crate::acute::delay_fraction(a.gp, need, res);
            a.care_failure(&need.consequence_if_forgone, f * 0.5);
        }
    }

    /// Screening detection of preclinical cancer: `test` is the cancer the test looks for.
    pub(crate) fn screen_detect(&self, a: &mut ApplyArgs, c: Cond) {
        let i = c.cancer_idx().expect("cancer");
        let site = &self.cancer.site[i];
        let s = a.ph.c[c.idx()];
        if s.has() && !s.dx() {
            let mut d = Draws::new(a.clk, a.who_id, salt::DX);
            if d.hit(50 + i as u32, site.sens[s.stage as usize - 1]) {
                self.diagnose_cancer(a, c);
            }
        }
    }
}

/// Unused marker so the module's public surface mentions the need type it consumes.
#[allow(dead_code)]
type _N = CareNeed;
