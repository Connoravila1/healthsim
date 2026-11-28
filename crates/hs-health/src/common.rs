//! Types shared by every condition module: condition and cause tables,
//! hazard buckets, the per-person context, and the output buffers filled
//! during the (parallel) monthly step.

use hs_core::care::{CareNeed, ConditionCode, Consequence, EpisodeId, ServiceLine, Urgency};
use hs_core::ids::PersonId;
use hs_core::rng::{RunSeeds, StreamKind, StreamRng, sample};
use hs_core::units::Month;

/// Number of persistent conditions (length of per-person condition arrays).
pub const NC: usize = 24;

macro_rules! conds {
    ($( $v:ident => $key:literal, $name:literal ),* $(,)?) => {
        /// A persistent condition: something a person *has* for months or years.
        /// (Acute events such as a heart attack are episodes, see [`code`].)
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        #[repr(u8)]
        pub enum Cond { $( $v, )* }
        impl Cond {
            /// Every condition in index order.
            pub const ALL: [Cond; NC] = [ $( Cond::$v, )* ];
            /// Parameter-key segment.
            pub const fn key(self) -> &'static str { match self { $( Cond::$v => $key, )* } }
            /// Display name.
            pub const fn name(self) -> &'static str { match self { $( Cond::$v => $name, )* } }
        }
    };
}

conds! {
    Hypertension => "hypertension", "hypertension",
    Cad => "cad", "coronary artery disease",
    StrokeHx => "stroke_survivor", "stroke survivor",
    HeartFailure => "heart_failure", "heart failure",
    Diabetes2 => "diabetes2", "type 2 diabetes",
    Diabetes1 => "diabetes1", "type 1 diabetes",
    Ckd => "ckd", "chronic kidney disease",
    Esrd => "esrd", "end-stage renal disease",
    DiabeticFoot => "amputation", "diabetic amputation",
    Copd => "copd", "COPD",
    Asthma => "asthma", "asthma",
    Depression => "depression", "depression/anxiety",
    Smi => "smi", "serious mental illness",
    SubstanceUse => "substance_use", "substance use disorder",
    Dementia => "dementia", "dementia",
    Osteoarthritis => "osteoarthritis", "osteoarthritis",
    JointReplacement => "joint_replacement", "joint replacement",
    BackPain => "back_pain", "chronic back pain",
    Breast => "breast_cancer", "breast cancer",
    Colorectal => "colorectal_cancer", "colorectal cancer",
    Lung => "lung_cancer", "lung cancer",
    Prostate => "prostate_cancer", "prostate cancer",
    OtherCancer => "other_cancer", "other cancer",
    Congenital => "congenital", "congenital condition",
}

impl Cond {
    /// Position in per-person arrays.
    #[inline]
    pub const fn idx(self) -> usize {
        self as usize
    }
    /// The [`ConditionCode`] used in care needs (`idx + 1`).
    #[inline]
    pub const fn code(self) -> ConditionCode {
        ConditionCode(self as u16 + 1)
    }
    /// Inverse of [`Cond::code`].
    pub fn from_code(c: ConditionCode) -> Option<Cond> {
        let i = c.0 as usize;
        (1..=NC).contains(&i).then(|| Cond::ALL[i - 1])
    }
    /// `true` for the five cancer entries.
    #[inline]
    pub const fn is_cancer(self) -> bool {
        matches!(self, Cond::Breast | Cond::Colorectal | Cond::Lung | Cond::Prostate | Cond::OtherCancer)
    }
    /// Cancer index 0..5 (breast, colorectal, lung, prostate, other).
    pub const fn cancer_idx(self) -> Option<usize> {
        match self {
            Cond::Breast => Some(0),
            Cond::Colorectal => Some(1),
            Cond::Lung => Some(2),
            Cond::Prostate => Some(3),
            Cond::OtherCancer => Some(4),
            _ => None,
        }
    }
    /// The cancer with index `i`.
    pub const fn cancer(i: usize) -> Cond {
        match i {
            0 => Cond::Breast,
            1 => Cond::Colorectal,
            2 => Cond::Lung,
            3 => Cond::Prostate,
            _ => Cond::OtherCancer,
        }
    }
    /// Death cause credited to this condition's own excess mortality.
    pub const fn cause(self) -> Cause {
        match self {
            Cond::Hypertension | Cond::Cad | Cond::HeartFailure => Cause::HeartDisease,
            Cond::StrokeHx => Cause::Stroke,
            Cond::Diabetes2 | Cond::Diabetes1 | Cond::DiabeticFoot => Cause::Diabetes,
            Cond::Ckd | Cond::Esrd => Cause::Kidney,
            Cond::Copd => Cause::Copd,
            Cond::Asthma => Cause::Asthma,
            Cond::SubstanceUse => Cause::SubstanceUse,
            Cond::Dementia => Cause::Dementia,
            Cond::Depression | Cond::Smi | Cond::Osteoarthritis | Cond::JointReplacement | Cond::BackPain => Cause::Background,
            Cond::Breast => Cause::Breast,
            Cond::Colorectal => Cause::Colorectal,
            Cond::Lung => Cause::Lung,
            Cond::Prostate => Cause::Prostate,
            Cond::OtherCancer => Cause::OtherCancer,
            Cond::Congenital => Cause::Neonatal,
        }
    }
}

macro_rules! causes {
    ($( $v:ident => $key:literal ),* $(,)?) => {
        /// Cause of death, for the death-by-cause counters.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        #[repr(u8)]
        pub enum Cause { $( $v, )* }
        impl Cause {
            /// Every cause in index order.
            pub const ALL: [Cause; N_CAUSE] = [ $( Cause::$v, )* ];
            /// Sink counter name for deaths from this cause.
            pub const fn counter(self) -> &'static str { match self { $( Cause::$v => concat!("health.deaths.cause.", $key), )* } }
            /// Short name.
            pub const fn label(self) -> &'static str { match self { $( Cause::$v => $key, )* } }
        }
    };
}

/// Number of death causes.
pub const N_CAUSE: usize = 22;

causes! {
    Background => "background",
    Breast => "breast_cancer",
    Colorectal => "colorectal_cancer",
    Lung => "lung_cancer",
    Prostate => "prostate_cancer",
    OtherCancer => "other_cancer",
    AcuteMi => "acute_mi",
    Stroke => "stroke",
    HeartDisease => "heart_disease",
    Diabetes => "diabetes",
    Kidney => "kidney_disease",
    Copd => "copd",
    Asthma => "asthma",
    Suicide => "suicide",
    SubstanceUse => "substance_use",
    Injury => "injury",
    Infection => "infection",
    Pandemic => "pandemic",
    Dementia => "dementia",
    Maternal => "maternal",
    Neonatal => "neonatal_congenital",
    CareGap => "care_gap",
}

impl Cause {
    /// Position in per-cause arrays.
    #[inline]
    pub const fn idx(self) -> usize {
        self as usize
    }
}

/// Episode (acute event) condition codes. Persistent conditions use
/// [`Cond::code`] (1..=24); `0` is routine care; 200+ are prevention programmes.
pub mod code {
    use hs_core::care::ConditionCode;
    /// Acute myocardial infarction.
    pub const MI: ConditionCode = ConditionCode(100);
    /// Acute stroke.
    pub const STROKE: ConditionCode = ConditionCode(101);
    /// Heart-failure decompensation.
    pub const HF_DECOMP: ConditionCode = ConditionCode(102);
    /// Pneumonia or sepsis needing hospital care.
    pub const SEVERE_INFECTION: ConditionCode = ConditionCode(103);
    /// Routine acute illness (cold, gastroenteritis, urinary infection).
    pub const MINOR_ILLNESS: ConditionCode = ConditionCode(104);
    /// Minor injury.
    pub const INJURY_MINOR: ConditionCode = ConditionCode(105);
    /// Moderate injury (fracture, laceration needing the emergency department).
    pub const INJURY_MODERATE: ConditionCode = ConditionCode(106);
    /// Major trauma or hip fracture.
    pub const INJURY_MAJOR: ConditionCode = ConditionCode(107);
    /// Diabetic ketoacidosis or hyperglycaemic crisis.
    pub const DKA: ConditionCode = ConditionCode(108);
    /// Overdose.
    pub const OVERDOSE: ConditionCode = ConditionCode(109);
    /// COPD exacerbation.
    pub const COPD_EXAC: ConditionCode = ConditionCode(110);
    /// Asthma exacerbation.
    pub const ASTHMA_EXAC: ConditionCode = ConditionCode(111);
    /// Psychiatric crisis.
    pub const PSYCH_CRISIS: ConditionCode = ConditionCode(112);
    /// Pandemic infection managed as an outpatient.
    pub const PANDEMIC_OUTPATIENT: ConditionCode = ConditionCode(113);
    /// Pandemic infection needing hospital (ward or ICU).
    pub const PANDEMIC_HOSP: ConditionCode = ConditionCode(114);
    /// Prenatal care visit.
    pub const PRENATAL: ConditionCode = ConditionCode(115);
    /// Delivery.
    pub const DELIVERY: ConditionCode = ConditionCode(116);
    /// Postpartum visit.
    pub const POSTPARTUM: ConditionCode = ConditionCode(117);
    /// Neonatal intensive or special care.
    pub const NEONATAL: ConditionCode = ConditionCode(118);
    /// Well-child visit and childhood vaccinations.
    pub const WELL_CHILD: ConditionCode = ConditionCode(119);
    /// Mammography screening.
    pub const SCREEN_MAMMO: ConditionCode = ConditionCode(120);
    /// Colonoscopy screening.
    pub const SCREEN_COLO: ConditionCode = ConditionCode(121);
    /// PSA screening.
    pub const SCREEN_PSA: ConditionCode = ConditionCode(122);
    /// Low-dose CT lung screening.
    pub const SCREEN_LDCT: ConditionCode = ConditionCode(123);
    /// Influenza vaccination.
    pub const VACC_FLU: ConditionCode = ConditionCode(124);
    /// Pneumococcal vaccination.
    pub const VACC_PNEUMO: ConditionCode = ConditionCode(125);
    /// Long-term care support (dependency from frailty or dementia).
    pub const LTC: ConditionCode = ConditionCode(126);
    /// Acute back-pain episode.
    pub const BACK_EPISODE: ConditionCode = ConditionCode(127);
    /// Miscarriage care.
    pub const MISCARRIAGE: ConditionCode = ConditionCode(128);
    /// Joint replacement surgery.
    pub const JOINT_SURGERY: ConditionCode = ConditionCode(129);
    /// Kidney transplant.
    pub const TRANSPLANT: ConditionCode = ConditionCode(130);
    /// Post-acute rehabilitation after an acute event.
    pub const REHAB: ConditionCode = ConditionCode(131);
    /// Diabetic foot ulcer.
    pub const DIABETIC_FOOT: ConditionCode = ConditionCode(132);
    /// First prevention-programme code (see [`crate::prevention::Intervention`]).
    /// Undifferentiated emergency visit.
    pub const GENERAL_ED: ConditionCode = ConditionCode(133);
    /// Symptom work-up (visit, imaging, labs).
    pub const GENERAL_WORKUP: ConditionCode = ConditionCode(134);
    /// Surgery not tied to a modelled condition.
    pub const GENERAL_SURGERY: ConditionCode = ConditionCode(135);
    /// Hospital admission not tied to a modelled condition.
    pub const GENERAL_ADMISSION: ConditionCode = ConditionCode(136);
    /// Specialty drug for a condition not modelled.
    pub const GENERAL_SPECIALTY_RX: ConditionCode = ConditionCode(137);
    /// Acute generic prescription not tied to a modelled condition.
    pub const GENERAL_RX: ConditionCode = ConditionCode(138);
    /// Recurring care of a person in the work-limiting disability state.
    pub const DISABILITY_CARE: ConditionCode = ConditionCode(139);
    /// Dental care, preventive tier (the codes 140 to 142 are reserved in `hs_core::care`).
    pub const DENTAL_PREVENTIVE: ConditionCode = ConditionCode::DENTAL_PREVENTIVE;
    /// Skilled nursing stay after a hospital stay.
    pub const SNF_STAY: ConditionCode = ConditionCode(143);
    /// Home health: a course after a hospital stay or continual visits.
    pub const HOME_HEALTH_COURSE: ConditionCode = ConditionCode(144);
    /// Hospice care of a dying person.
    pub const HOSPICE_CARE: ConditionCode = ConditionCode(145);
    /// Infusion or injection of a physician-administered drug for a condition not modelled.
    pub const GENERAL_INFUSION: ConditionCode = ConditionCode(146);
    /// Hospital stay in the last months of a terminal illness.
    pub const TERMINAL_STAY: ConditionCode = ConditionCode(147);
    pub const PREVENTION_BASE: u16 = 200;
}

/// Salts of the `Health` random streams, one per purpose. Adding a purpose
/// never shifts the draws of another.
pub mod salt {
    /// Mortality: draw 0 = death, draw 1 = cause.
    pub const DEATH: u32 = 1;
    /// Risk factors (smoking, weight).
    pub const RISK: u32 = 2;
    /// Cancers.
    pub const CANCER: u32 = 3;
    /// Cardiovascular events and onset.
    pub const CVD: u32 = 4;
    /// Diabetes, kidney.
    pub const META: u32 = 5;
    /// COPD, asthma.
    pub const RESP: u32 = 6;
    /// Mental illness and substance use.
    pub const MENTAL: u32 = 7;
    /// Injuries.
    pub const INJURY: u32 = 8;
    /// Infections.
    pub const INFECT: u32 = 9;
    /// Pregnancy and birth.
    pub const PREG: u32 = 10;
    /// Dementia, osteoarthritis, back pain.
    pub const AGING: u32 = 11;
    /// Undifferentiated care.
    pub const GENERAL: u32 = 13;
    /// Recurring care of the work-limiting disability state.
    pub const DISABILITY: u32 = 14;
    /// Post-acute care, hospice and dental care.
    pub const POST_ACUTE: u32 = 15;
    /// Pandemic infection.
    pub const PANDEMIC: u32 = 12;
    /// Outcome of the care for an acute episode (apply step).
    pub const OUTCOME: u32 = 20;
    /// Diagnosis by a received test (apply step).
    pub const DX: u32 = 21;
    /// Control of a chronic condition when treated (apply step).
    pub const CONTROL: u32 = 22;
    /// Sequelae of acute events (apply step).
    pub const SEQUELA: u32 = 23;
    /// Wellness-visit detection (apply step).
    pub const WELLNESS: u32 = 24;
    /// Initial population state (`Population` stream).
    pub const INIT: u32 = 40;
}

/// Months of the year (0 = January) in which seasonal vaccination is offered.
pub const FLU_SEASON_FIRST: u32 = 8;

/// Hazards (events per month) of one cause, split by what drives them.
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Haz {
    /// Counterfactual: hazard if all care had been received timely at reference quality.
    pub cf: f32,
    /// Excess caused by care never received (untreated, undiagnosed).
    pub forgone: f32,
    /// Excess caused by care received late.
    pub delayed: f32,
    /// Excess (or reduction, if negative) caused by quality below (above) the reference.
    pub quality: f32,
}

impl Haz {
    /// Total hazard (never negative).
    #[inline]
    pub fn total(&self) -> f32 {
        (self.cf + self.forgone + self.delayed + self.quality).max(0.0)
    }
    /// Pure counterfactual hazard.
    #[inline]
    pub fn only_cf(h: f32) -> Haz {
        Haz { cf: h, ..Haz::default() }
    }
    fn add(&mut self, o: Haz) {
        self.cf += o.cf;
        self.forgone += o.forgone;
        self.delayed += o.delayed;
        self.quality += o.quality;
    }
}

/// Hazards of one person-month by cause.
#[derive(Clone, Copy, Default, Debug)]
pub struct HazSet {
    /// By [`Cause::idx`].
    pub by: [Haz; N_CAUSE],
}

impl HazSet {
    /// Add hazards to a cause.
    #[inline]
    pub fn add(&mut self, c: Cause, h: Haz) {
        self.by[c.idx()].add(h);
    }
    /// Total hazard over all causes.
    pub fn total(&self) -> f32 {
        self.by.iter().map(Haz::total).sum()
    }
}

/// Fixed facts about the person this month.
#[derive(Clone, Copy, Debug)]
pub struct Who {
    /// Id.
    pub id: PersonId,
    /// Index into the columns.
    pub idx: usize,
    /// Age in months.
    pub age_m: u32,
    /// Age in whole years.
    pub age: u32,
    /// `true` for female.
    pub female: bool,
    /// Care-seeking propensity `0..=1`.
    pub care_seeking: f32,
    /// Health literacy `0..=1`.
    pub literacy: f32,
    /// In the work-limiting disability state (`PersonFlags::WORK_LIMITED`).
    pub limited: bool,
}

/// The month and the seeds: everything needed to derive a random stream.
#[derive(Clone, Copy, Debug)]
pub struct Clock {
    /// Run seeds.
    pub seeds: RunSeeds,
    /// Current month.
    pub month: Month,
}

impl Clock {
    /// Stream for `(person, this month, salt)`.
    #[inline]
    pub fn rng(&self, id: PersonId, salt: u32) -> StreamRng {
        self.seeds.stream(StreamKind::Health, id.raw(), self.month.0, salt)
    }
    /// `N` uniforms from the stream for `(person, this month, salt)`. Always
    /// draws all `N`, whatever the person's state, so draws stay aligned (CRN).
    #[inline]
    pub fn draws<const N: usize>(&self, id: PersonId, salt: u32) -> [f64; N] {
        let mut r = self.rng(id, salt);
        std::array::from_fn(|_| sample::uniform(&mut r))
    }
    /// As [`Clock::draws`] for an explicit period.
    #[inline]
    pub fn draws_at<const N: usize>(&self, id: PersonId, period: u32, salt: u32) -> [f64; N] {
        let mut r = self.seeds.stream(StreamKind::Health, id.raw(), period, salt);
        std::array::from_fn(|_| sample::uniform(&mut r))
    }
}

/// Kind of a recorded event (for life histories).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EvKind {
    /// A condition was diagnosed (`code` = condition code).
    Diagnosis,
    /// A serious acute event (`code` = episode code).
    Acute,
    /// Pregnancy started.
    Pregnancy,
    /// Birth (`code` 1 = live birth by C-section, 0 = vaginal).
    Birth,
    /// A pandemic infection.
    Pandemic,
    /// Care became needed for long-term support.
    Dependency,
}

/// An event recorded during the parallel step; turned into a life event for sampled people afterwards.
#[derive(Clone, Copy, Debug)]
pub struct Ev {
    /// Person.
    pub person: PersonId,
    /// Kind.
    pub kind: EvKind,
    /// Condition or episode code.
    pub code: u16,
}

/// A death decided during the step.
#[derive(Clone, Copy, Debug)]
pub struct DeathRec {
    /// Person.
    pub person: PersonId,
    /// Cause.
    pub cause: Cause,
    /// Fraction of this death attributable to forgone care (counterfactual hazard logic).
    pub forgone: f32,
    /// Fraction attributable to delayed care.
    pub delayed: f32,
    /// Fraction attributable to low-quality care.
    pub quality: f32,
}

/// A delivery that produces a newborn (created after the parallel step).
#[derive(Clone, Copy, Debug)]
pub struct BirthReq {
    /// Mother.
    pub mother: PersonId,
    /// Weeks-equivalent gestation in months (7, 8 or 9).
    pub gest_months: u8,
    /// C-section delivery.
    pub csection: bool,
    /// Complication flags of the pregnancy (see [`crate::repro`]).
    pub preg_flags: u8,
    /// Months of adequate prenatal care received.
    pub prenatal: u8,
}

/// Per-chunk accumulators that are not tied to one person.
#[derive(Clone, Copy, Debug, Default)]
pub struct Ctr {
    /// Years lived with disability this month (sum of disability weights / 12).
    pub yld: f64,
    /// Pregnancies started.
    pub conceptions: u32,
    /// Stillbirths.
    pub stillbirths: u32,
    /// Miscarriages.
    pub miscarriages: u32,
    /// Months of informal (family) care provided.
    pub informal_months: u32,
    /// Pandemic infections.
    pub pandemic_infections: u32,
    /// Expected deaths by modelled-cause bucket (for tests): deaths from modelled causes.
    pub modeled_deaths: u32,
}

impl Ctr {
    fn merge(&mut self, o: &Ctr) {
        self.yld += o.yld;
        self.conceptions += o.conceptions;
        self.stillbirths += o.stillbirths;
        self.miscarriages += o.miscarriages;
        self.informal_months += o.informal_months;
        self.pandemic_infections += o.pandemic_infections;
        self.modeled_deaths += o.modeled_deaths;
    }
}

/// Output buffers of a chunk of persons. Merged in chunk order so results
/// are deterministic whatever the number of threads.
#[derive(Default)]
pub struct Emit {
    /// Care needs in person order.
    pub needs: Vec<CareNeed>,
    /// Deaths.
    pub deaths: Vec<DeathRec>,
    /// Newborns to create.
    pub births: Vec<BirthReq>,
    /// Life-history events.
    pub events: Vec<Ev>,
    /// Onset trace `(person, code)` when tracing is on (tests of common random numbers).
    pub trace: Vec<(u32, u16)>,
    /// Whether to fill `trace`.
    pub trace_on: bool,
    /// Counters.
    pub ctr: Ctr,
}

impl Emit {
    /// Merge another chunk's output after this one.
    pub fn append(&mut self, mut o: Emit) {
        self.needs.append(&mut o.needs);
        self.deaths.append(&mut o.deaths);
        self.births.append(&mut o.births);
        self.events.append(&mut o.events);
        self.trace.append(&mut o.trace);
        self.ctr.merge(&o.ctr);
    }

    /// Record an onset in the trace (cheap no-op when tracing is off).
    #[inline]
    pub fn onset(&mut self, who: &Who, code: u16) {
        if self.trace_on {
            self.trace.push((who.id.0, code));
        }
    }

    /// Record a life-history event.
    #[inline]
    pub fn event(&mut self, who: &Who, kind: EvKind, code: u16) {
        self.events.push(Ev { person: who.id, kind, code });
    }

    /// Add a care need.
    #[allow(clippy::too_many_arguments)]
    #[inline]
    pub fn need(
        &mut self,
        who: &Who,
        now: Month,
        ep: EpisodeId,
        cond: ConditionCode,
        service: ServiceLine,
        urgency: Urgency,
        units: f32,
        shoppable: bool,
        defer: u8,
        cons: Consequence,
    ) {
        self.needs.push(CareNeed {
            person: who.id,
            month: now,
            condition: cond,
            episode_id: ep,
            service,
            urgency,
            base_units: units,
            shoppable,
            deferrable_months: defer,
            consequence_if_forgone: cons,
        });
    }
}

/// A consequence value.
#[inline]
pub fn cons(mortality: f32, disability: f32, accel: f32, cost_mult: f32) -> Consequence {
    Consequence {
        added_mortality_hazard: mortality.clamp(0.0, 1.0),
        added_disability: disability.clamp(0.0, 1.0),
        progression_acceleration: accel.max(0.0),
        later_cost_multiplier: cost_mult.max(1.0),
    }
}

/// Uniform in `[0,1)` mapped to a bucket by cumulative weights.
pub fn pick(u: f64, weights: &[f32]) -> usize {
    let total: f32 = weights.iter().sum();
    let mut x = u as f32 * total;
    for (i, w) in weights.iter().enumerate() {
        if x < *w {
            return i;
        }
        x -= *w;
    }
    weights.len().saturating_sub(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cond_codes_roundtrip() {
        for (i, c) in Cond::ALL.iter().enumerate() {
            assert_eq!(c.idx(), i);
            assert_eq!(Cond::from_code(c.code()), Some(*c));
        }
        assert_eq!(Cond::from_code(ConditionCode(0)), None);
        assert_eq!(Cond::from_code(ConditionCode(100)), None);
        for i in 0..5 {
            assert_eq!(Cond::cancer(i).cancer_idx(), Some(i));
        }
        assert_eq!(Cause::ALL.len(), N_CAUSE);
    }

    #[test]
    fn pick_buckets() {
        assert_eq!(pick(0.0, &[1.0, 1.0]), 0);
        assert_eq!(pick(0.99, &[1.0, 1.0]), 1);
        assert_eq!(pick(0.5, &[0.0, 3.0, 1.0]), 1);
    }
}
