//! The per-person detailed health state.
//!
//! One compact `Copy` record per person (no heap allocation), stored in a
//! `Vec` parallel to [`People`](hs_core::people::People) and addressed by
//! `people.health_slot`.

use crate::common::{Cond, NC};
use hs_core::care::EpisodeId;
use hs_core::ids::PersonId;

/// Bits of [`CondState::flags`].
pub mod fl {
    /// The condition has been diagnosed.
    pub const DX: u8 = 1;
    /// Controlled (blood pressure, glucose, symptoms) by treatment.
    pub const CTRL: u8 = 2;
    /// Treatment was received within the grace period.
    pub const TREATED: u8 = 4;
    /// Condition-specific: indolent (cancer), on insulin (diabetes), opioid-type (substance use), dialysis access.
    pub const AUX: u8 = 8;
    /// Cancer: surgery is part of the plan.
    pub const SURG: u8 = 16;
    /// Cancer: chemotherapy is part of the plan.
    pub const CHEMO: u8 = 32;
    /// Cancer: radiation is part of the plan.
    pub const RAD: u8 = 64;
    /// Cancer: the person has presented with symptoms at least once.
    pub const SYMPT: u8 = 128;
}

/// State of one persistent condition for one person.
///
/// `stage` is 0 when the person does not have the condition; the meaning of
/// stages 1.. is condition-specific (see [`stage_label`]).
/// `a` and `b` are counters whose meaning depends on the condition:
/// chronic conditions use `a` = consecutive months without treatment;
/// cancers use `a` = share of the care plan forgone and `b` = share
/// received late (both in 1/255ths of the whole plan).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CondState {
    /// 0 = absent.
    pub stage: u8,
    /// [`fl`] bits.
    pub flags: u8,
    /// Months since diagnosis (or since onset while undiagnosed).
    pub months: u16,
    /// Counter, see the type docs.
    pub a: u8,
    /// Counter, see the type docs.
    pub b: u8,
}

impl CondState {
    /// Has the condition.
    #[inline]
    pub fn has(&self) -> bool {
        self.stage > 0
    }
    /// Has and diagnosed.
    #[inline]
    pub fn dx(&self) -> bool {
        self.stage > 0 && self.flags & fl::DX != 0
    }
    /// Flag test.
    #[inline]
    pub fn flag(&self, f: u8) -> bool {
        self.flags & f != 0
    }
    /// Set or clear a flag.
    #[inline]
    pub fn set_flag(&mut self, f: u8, on: bool) {
        if on {
            self.flags |= f;
        } else {
            self.flags &= !f;
        }
    }
    /// Controlled by treatment.
    #[inline]
    pub fn controlled(&self) -> bool {
        self.stage > 0 && self.flags & fl::CTRL != 0
    }
}

/// A pending acute-episode outcome: the treated-case death probability
/// computed when the event occurred, resolved in `apply_results`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct AcuteRec {
    /// Episode code ([`crate::common::code`]); 0 = empty slot.
    pub code: u16,
    /// Severity class (episode-specific).
    pub sev: u8,
    /// Spare.
    pub aux: u8,
    /// Probability of death with timely care at the reference quality.
    pub p_t: f32,
    /// Episode id the principal need was raised under.
    pub episode: u32,
}

/// Pregnancy complication flags ([`PersonHealth::preg_flags`]).
pub mod pf {
    /// Gestational diabetes.
    pub const GDM: u8 = 1;
    /// Hypertensive disorder (pre-eclampsia).
    pub const PREECLAMPSIA: u8 = 2;
    /// A C-section is planned.
    pub const PLANNED_CS: u8 = 4;
    /// Twin or higher-order pregnancy.
    pub const MULTIPLE: u8 = 8;
}

/// Pandemic status.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum Pandemic {
    /// Never infected.
    #[default]
    Susceptible = 0,
    /// Infected in the current wave.
    Infected = 1,
    /// Recovered (immune for the rest of the run).
    Recovered = 2,
}

/// Everything the health model remembers about one person.
#[derive(Clone, Copy, Debug)]
pub struct PersonHealth {
    /// Persistent conditions by [`Cond::idx`].
    pub c: [CondState; NC],
    /// Pending acute outcomes raised this month.
    pub acute: [AcuteRec; 3],
    /// Frailty `0..=1` (0 robust, 1 maximally frail).
    pub frailty: f32,
    /// Prevention score `0..=1`: effect of recent preventive care and healthy engagement.
    pub prevention: f32,
    /// Running average of the quality of care received (reference quality at start).
    pub quality: f32,
    /// Treatment adherence trait `0..=1`.
    pub adherence: f32,
    /// Work capacity `0..=1` this month.
    pub work_cap: f32,
    /// Permanent disability added by care failures (additive weight).
    pub dis_perm: f32,
    /// Multiplier on future treatment cost from care failures (`>= 1`).
    pub cost_mult: f32,
    /// Extra monthly hazard from a care gap (from a need's consequence), and its source split.
    pub gap_haz: f32,
    /// Share of `gap_haz` due to forgone (rather than delayed) care.
    pub gap_forgone_share: f32,
    /// Progression acceleration while `accel_left > 0`.
    pub accel: f32,
    /// Months `accel` stays in force.
    pub accel_left: u8,
    /// Months `gap_haz` stays in force.
    pub gap_left: u8,
    /// Months an acute illness or injury keeps work capacity reduced.
    pub acute_left: u8,
    /// Work-capacity loss while `acute_left > 0`.
    pub acute_loss: f32,
    /// 0 never, 1 former, 2 current smoker.
    pub smoking: u8,
    /// 0 normal weight, 1 overweight, 2 obese.
    pub bmi: u8,
    /// Vaccination bits ([`vacc`]).
    pub vacc: u8,
    /// Pregnancy month (0 = not pregnant, 1..=gestation).
    pub preg_month: u8,
    /// Planned gestation in months (7..=9).
    pub gest_months: u8,
    /// Pregnancy complication flags ([`pf`]).
    pub preg_flags: u8,
    /// Months of prenatal care received this pregnancy.
    pub prenatal: u8,
    /// Months of postpartum follow-up still due.
    pub postpartum: u8,
    /// Live births so far.
    pub parity: u8,
    /// Months since the last wellness visit.
    pub since_wellness: u16,
    /// Months since the last mammogram.
    pub since_mammo: u16,
    /// Months since the last colonoscopy.
    pub since_colo: u16,
    /// Months since the last PSA test.
    pub since_psa: u16,
    /// Months since the last lung CT.
    pub since_ldct: u16,
    /// Months of long-term-care dependency level at which support is needed (0..=3).
    pub ltc_level: u8,
    /// Pandemic status.
    pub pandemic: Pandemic,
    /// Months of informal (family) care received.
    pub informal_months: u16,
    /// Needs of every kind that were forgone.
    pub n_forgone: u16,
    /// Needs received late.
    pub n_delayed: u16,
    /// Needs received timely.
    pub n_received: u16,
    /// Months since the person's last forgone maintenance need (255 = never).
    pub since_forgone: u8,
    /// Episode counter (per person).
    pub episode: u32,
    /// Staggers scheduled care across the year (0..=11).
    pub stagger: u8,
    /// Months until a post-acute rehabilitation need is raised (0 = none due).
    pub rehab_due: u8,
    /// Units of that rehabilitation.
    pub rehab_units: u8,
    /// Months until a post-acute need (skilled nursing or home health) is raised (0 = none due).
    pub pa_due: u8,
    /// Which: 1 skilled nursing days, 2 home health visits.
    pub pa_kind: u8,
    /// Days or visits of that care.
    pub pa_units: u8,
    /// Enrolled in hospice.
    pub hospice: bool,
    /// Well-child visits received (childhood series progress).
    pub wc_visits: u8,
    /// Personal frailty trait: persistent deviation from the mean frailty for the age.
    pub frail_dev: f32,
    /// Disability weight this month (all sources combined).
    pub dis: f32,
    /// Expected annual cost (USD) this month.
    pub cost_exp: f32,
}

/// Vaccination bits of [`PersonHealth::vacc`].
pub mod vacc {
    /// Influenza vaccine this season.
    pub const FLU: u8 = 1;
    /// Pneumococcal vaccine (lasting).
    pub const PNEUMO: u8 = 2;
    /// Childhood series complete.
    pub const CHILD: u8 = 4;
}

impl Default for PersonHealth {
    fn default() -> Self {
        PersonHealth {
            c: [CondState::default(); NC],
            acute: [AcuteRec::default(); 3],
            frailty: 0.0,
            prevention: 0.0,
            quality: 0.7,
            adherence: 0.7,
            work_cap: 1.0,
            dis_perm: 0.0,
            cost_mult: 1.0,
            gap_haz: 0.0,
            gap_forgone_share: 1.0,
            accel: 0.0,
            accel_left: 0,
            gap_left: 0,
            acute_left: 0,
            acute_loss: 0.0,
            smoking: 0,
            bmi: 0,
            vacc: 0,
            preg_month: 0,
            gest_months: 9,
            preg_flags: 0,
            prenatal: 0,
            postpartum: 0,
            parity: 0,
            since_wellness: 0,
            since_mammo: 0,
            since_colo: 0,
            since_psa: 0,
            since_ldct: 0,
            ltc_level: 0,
            pandemic: Pandemic::Susceptible,
            informal_months: 0,
            n_forgone: 0,
            n_delayed: 0,
            n_received: 0,
            since_forgone: 255,
            episode: 0,
            stagger: 0,
            rehab_due: 0,
            rehab_units: 0,
            pa_due: 0,
            pa_kind: 0,
            pa_units: 0,
            hospice: false,
            wc_visits: 0,
            frail_dev: 0.0,
            dis: 0.0,
            cost_exp: 0.0,
        }
    }
}

impl PersonHealth {
    /// State of a condition.
    #[inline]
    pub fn cond(&self, c: Cond) -> &CondState {
        &self.c[c.idx()]
    }
    /// Mutable state of a condition.
    #[inline]
    pub fn cond_mut(&mut self, c: Cond) -> &mut CondState {
        &mut self.c[c.idx()]
    }
    /// Start a new care episode and return its id.
    #[inline]
    pub fn new_episode(&mut self, id: PersonId) -> EpisodeId {
        self.episode += 1;
        EpisodeId::from_parts(id, self.episode)
    }
    /// Number of active conditions.
    pub fn n_conditions(&self) -> usize {
        self.c.iter().filter(|s| s.has()).count()
    }
    /// Record a pending acute outcome in the first free slot (overwrites the last if full).
    pub fn push_acute(&mut self, rec: AcuteRec) {
        for s in self.acute.iter_mut() {
            if s.code == 0 {
                *s = rec;
                return;
            }
        }
        self.acute[2] = rec;
    }
    /// Pending acute outcome for an episode code, if any.
    pub fn acute_for(&self, code: u16) -> Option<&AcuteRec> {
        self.acute.iter().find(|a| a.code == code)
    }
    /// Count of serious chronic conditions (burden indicator for frailty and infection risk).
    pub fn serious_burden(&self) -> u32 {
        use Cond::*;
        [Cad, StrokeHx, HeartFailure, Diabetes2, Diabetes1, Ckd, Esrd, Copd, Dementia, Smi, Breast, Colorectal, Lung, Prostate, OtherCancer]
            .iter()
            .filter(|c| self.c[c.idx()].has())
            .count() as u32
    }
}

/// Human-readable stage of a condition.
pub fn stage_label(c: Cond, stage: u8) -> &'static str {
    use Cond::*;
    match (c, stage) {
        (_, 0) => "none",
        (Breast | Colorectal | Lung | Prostate | OtherCancer, 1) => "localized",
        (Breast | Colorectal | Lung | Prostate | OtherCancer, 2) => "regional",
        (Breast | Colorectal | Lung | Prostate | OtherCancer, 3) => "distant",
        (StrokeHx, 1) => "mild deficit",
        (StrokeHx, 2) => "moderate deficit",
        (StrokeHx, 3) => "severe deficit",
        (HeartFailure, 1) => "mild (NYHA I-II)",
        (HeartFailure, 2) => "moderate (NYHA III)",
        (HeartFailure, 3) => "severe (NYHA IV)",
        (Ckd, 1) => "stage 3",
        (Ckd, 2) => "stage 4-5",
        (Esrd, 1) => "on dialysis",
        (Esrd, 2) => "transplanted",
        (Copd, 1) => "mild",
        (Copd, 2) => "moderate",
        (Copd, 3) => "severe",
        (Dementia, 1) => "mild",
        (Dementia, 2) => "moderate",
        (Dementia, 3) => "severe",
        (Osteoarthritis, 1) => "mild",
        (Osteoarthritis, 2) => "moderate",
        (Osteoarthritis, 3) => "severe (surgical candidate)",
        (SubstanceUse, 2) => "opioid use disorder",
        (SubstanceUse, _) => "alcohol or other",
        (Diabetes2, 2) => "with complications risk",
        (Congenital, 1) => "heart defect",
        (Congenital, _) => "other major anomaly",
        _ => "present",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn size_is_reasonable() {
        assert!(std::mem::size_of::<PersonHealth>() <= 320, "{}", std::mem::size_of::<PersonHealth>());
        assert_eq!(std::mem::size_of::<CondState>(), 6);
    }

    #[test]
    fn cond_flags() {
        let mut s = CondState { stage: 1, ..Default::default() };
        assert!(s.has() && !s.dx());
        s.set_flag(fl::DX, true);
        s.set_flag(fl::CTRL, true);
        assert!(s.dx() && s.controlled());
        s.set_flag(fl::CTRL, false);
        assert!(!s.controlled());
    }

    #[test]
    fn acute_slots() {
        let mut p = PersonHealth::default();
        p.push_acute(AcuteRec { code: 100, p_t: 0.1, ..Default::default() });
        p.push_acute(AcuteRec { code: 101, p_t: 0.2, ..Default::default() });
        assert_eq!(p.acute_for(101).unwrap().p_t, 0.2);
        assert!(p.acute_for(5).is_none());
        let e1 = p.new_episode(PersonId(3));
        let e2 = p.new_episode(PersonId(3));
        assert_ne!(e1, e2);
    }
}
