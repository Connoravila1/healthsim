//! The aggregate of every resolved parameter, plus the argument bundles passed
//! to the condition modules.

use crate::aging::AgingParams;
use crate::general::GeneralCare;
use crate::cancer::CancerParams;
use crate::chronic::{ChronParams, SPECS};
use crate::common::*;
use crate::costs::CostParams;
use crate::disability::DisabilityCare;
use crate::postacute::PostAcute;
use crate::professional::ProfessionalFees;
use crate::curves::Loader;
use crate::cvd::CvdParams;
use crate::infect::InfectParams;
use crate::injury::InjuryParams;
use crate::mental::MentalParams;
use crate::meta::MetaParams;
use crate::mortality::MortParams;
use crate::prevention::PrevParams;
use crate::repro::ReproParams;
use crate::resp::RespParams;
use crate::risk::RiskModel;
use crate::state::PersonHealth;
use hs_core::care::{CareNeed, CareResult, Consequence};
use hs_core::ids::PersonId;
use hs_core::sink::Sink;
use hs_core::units::Month;

/// Parameters that do not belong to one condition.
#[derive(Clone, Debug)]
pub struct GenParams {
    /// Probability that a received work-up leads to the diagnosis.
    pub workup_sensitivity: f32,
    /// Months after the deferrable window over which a delay reaches full effect, by urgency
    /// (emergent, urgent, scheduled, preventive, maintenance).
    pub delay_horizon: [f32; 5],
    /// Share of the benefit of care that late care still delivers.
    pub delay_efficacy: f32,
    /// Largest rise of an acute episode's death probability from late (but received) care, as a share of the timely-care probability.
    pub delayed_max_rise: f32,
    /// Months a progression acceleration from a care failure lasts.
    pub accel_months: u8,
    /// Months a care-gap hazard lasts.
    pub gap_months: u8,
    /// Multiplier on the death probability that a forgone or delayed need adds as a care-gap hazard.
    pub gap_scale: f32,
    /// Upper bound of the cost multiplier from accumulated care failures.
    pub cost_mult_cap: f32,
    /// Months over which the care failure adds permanent disability, as a share (damage per failure).
    pub perm_dis_share: f32,
    /// Months of work capacity lost per unit of acute severity.
    pub acute_months: f32,
    /// Share of the population mean cost used to rescale risk scores.
    pub risk_floor: f32,
    /// Strength of the shared morbidity factor in the initial prevalence (log-normal sd).
    pub comorbidity_loading: f32,
    /// Share of eligible people up to date on cancer screening at the start.
    pub screening_up_to_date: f32,
    /// Share vaccinated against influenza at the start.
    pub flu_uptake: f32,
    /// Share of people 65 and over vaccinated against pneumococcus at the start.
    pub pneumococcal_uptake: f32,
    /// Share of children over two with the childhood series at the start.
    pub childhood_vaccine_coverage: f32,
    /// Work-capacity loss per unit of disability weight.
    pub work_per_disability: f32,
    /// Weights of the parts of an acute episode.
    pub shapes: crate::acute::EpisodeShapes,
}

impl GenParams {
    fn load(ld: &Loader) -> Self {
        GenParams {
            workup_sensitivity: ld.f("health.general.workup_sensitivity"),
            delay_horizon: [
                ld.f("health.general.delay_horizon_months.emergent"),
                ld.f("health.general.delay_horizon_months.urgent"),
                ld.f("health.general.delay_horizon_months.scheduled"),
                ld.f("health.general.delay_horizon_months.preventive"),
                ld.f("health.general.delay_horizon_months.maintenance"),
            ],
            delay_efficacy: ld.f("health.general.delay_efficacy"),
            delayed_max_rise: ld.f("health.general.delayed_care_max_relative_rise"),
            accel_months: ld.f("health.general.acceleration_months") as u8,
            gap_months: ld.f("health.general.gap_hazard_months") as u8,
            gap_scale: ld.f("health.general.gap_hazard_scale"),
            cost_mult_cap: ld.f("health.general.cost_multiplier_cap"),
            perm_dis_share: ld.f("health.general.permanent_disability_share"),
            acute_months: ld.f("health.general.acute_work_loss_months"),
            risk_floor: ld.f("health.general.risk_score_floor"),
            comorbidity_loading: ld.f("health.general.comorbidity_loading"),
            screening_up_to_date: ld.f("health.screening.initial_up_to_date_share"),
            flu_uptake: ld.f("health.prevention.initial_flu_vaccination_share"),
            pneumococcal_uptake: ld.f("health.prevention.initial_pneumococcal_share"),
            childhood_vaccine_coverage: ld.f("health.prevention.initial_childhood_series_share"),
            work_per_disability: ld.f("health.general.work_capacity_loss_per_disability"),
            shapes: crate::acute::EpisodeShapes::load(ld),
        }
    }
}

/// Every resolved parameter of the health model.
#[derive(Clone, Debug)]
pub struct Params {
    /// General parameters.
    pub gp: GenParams,
    /// Mortality and life tables.
    pub mort: MortParams,
    /// Relative risks and risk-factor dynamics.
    pub risk: RiskModel,
    /// Generic chronic conditions, parallel to [`SPECS`].
    pub chron: Vec<ChronParams>,
    /// Index into `chron` by [`Cond::idx`].
    pub chron_of: [Option<usize>; NC],
    /// Cancers.
    pub cancer: CancerParams,
    /// Cardiovascular events.
    pub cvd: CvdParams,
    /// Diabetes and kidney.
    pub meta: MetaParams,
    /// COPD and asthma.
    pub resp: RespParams,
    /// Mental illness and substance use.
    pub mental: MentalParams,
    /// Injuries.
    pub injury: InjuryParams,
    /// Infections and the pandemic.
    pub infect: InfectParams,
    /// Pregnancy, birth, newborns.
    pub repro: ReproParams,
    /// Dementia, frailty, long-term care, musculoskeletal.
    pub aging: AgingParams,
    /// Undifferentiated care (emergency visits, work-ups, surgery, admissions).
    pub general_care: GeneralCare,
    /// The work-limiting disability state's burden.
    pub disability: DisabilityCare,
    /// Post-acute care, hospice and dental care.
    pub post_acute: PostAcute,
    /// Professional fees of hospital care.
    pub professional: ProfessionalFees,
    /// Preventive care.
    pub prev: PrevParams,
    /// Cost proxies for risk scores.
    pub costs: CostParams,
}

impl Params {
    /// Resolve every parameter. Returns the list of undefined keys on failure.
    pub fn load(ld: &Loader) -> Params {
        let fill = ld.f("health.general.maintenance_fill_months");
        let chron: Vec<ChronParams> = (0..SPECS.len()).map(|i| ChronParams::load(ld, i, fill)).collect();
        let mut chron_of = [None; NC];
        for (i, s) in SPECS.iter().enumerate() {
            chron_of[s.cond.idx()] = Some(i);
        }
        Params {
            gp: GenParams::load(ld),
            mort: MortParams::load(ld),
            risk: RiskModel::load(ld),
            chron,
            chron_of,
            cancer: CancerParams::load(ld),
            cvd: CvdParams::load(ld),
            meta: MetaParams::load(ld),
            resp: RespParams::load(ld),
            mental: MentalParams::load(ld),
            injury: InjuryParams::load(ld),
            infect: InfectParams::load(ld),
            repro: ReproParams::load(ld),
            aging: AgingParams::load(ld),
            general_care: GeneralCare::load(ld),
            disability: DisabilityCare::load(ld),
            post_acute: PostAcute::load(ld),
            professional: ProfessionalFees::load(ld),
            prev: PrevParams::load(ld),
            costs: CostParams::load(ld),
        }
    }

    /// Cause of death and quality sensitivity of an acute episode code.
    pub fn acute_meta(&self, code: u16) -> (Cause, f32) {
        self.cvd_acute(code)
            .or_else(|| self.meta_acute(code))
            .or_else(|| self.resp_acute(code))
            .or_else(|| self.mental_acute(code))
            .or_else(|| self.injury_acute(code))
            .or_else(|| self.infect_acute(code))
            .or_else(|| self.repro_acute(code))
            .unwrap_or((Cause::Background, 0.0))
    }

    /// Parameters of a generic condition.
    #[inline]
    pub fn cp(&self, c: Cond) -> Option<&ChronParams> {
        self.chron_of[c.idx()].map(|i| &self.chron[i])
    }
}

/// What a condition module may touch while stepping one person-month.
pub struct Args<'a> {
    /// Month and seeds.
    pub clk: &'a Clock,
    /// The person.
    pub who: &'a Who,
    /// Their health state.
    pub ph: &'a mut PersonHealth,
    /// Output buffers.
    pub e: &'a mut Emit,
    /// Elective and preventive care suspended (pandemic).
    pub suspended: bool,
}

/// What a condition module may touch while applying the result of one need.
pub struct ApplyArgs<'a> {
    /// Month and seeds.
    pub clk: &'a Clock,
    /// The person.
    pub who_id: PersonId,
    /// Age in whole years.
    pub age: u32,
    /// `true` for female.
    pub female: bool,
    /// Their health state.
    pub ph: &'a mut PersonHealth,
    /// The need.
    pub need: &'a CareNeed,
    /// The market's answer.
    pub res: &'a CareResult,
    /// Event sink.
    pub sink: &'a mut Sink,
    /// Month.
    pub now: Month,
    /// General parameters.
    pub gp: &'a GenParams,
    /// Reference quality.
    pub q_ref: f32,
    /// Life-history events and diagnosis counter.
    pub n_diagnoses: &'a mut u32,
}

impl ApplyArgs<'_> {
    /// How far a delay has taken the care towards "never received", `0..=1`.
    pub fn delay_fraction(&self) -> f32 {
        if !self.res.received {
            return 1.0;
        }
        let over = self.res.delay_months.saturating_sub(self.need.deferrable_months) as f32;
        if over <= 0.0 {
            return 0.0;
        }
        (over / self.gp.delay_horizon[self.need.urgency.index()].max(0.5)).min(1.0)
    }

    /// Record the long-run effects of a care failure of `scale` (1 = care never received).
    pub fn care_failure(&mut self, c: &Consequence, scale: f32) {
        let c = c.scaled(scale);
        let ph = &mut *self.ph;
        if c.progression_acceleration > ph.accel || ph.accel_left == 0 {
            ph.accel = c.progression_acceleration.max(if ph.accel_left == 0 { 0.0 } else { ph.accel });
        }
        if c.progression_acceleration > 0.0 {
            ph.accel_left = self.gp.accel_months;
        }
        ph.dis_perm = (ph.dis_perm + c.added_disability * self.gp.perm_dis_share).min(0.9);
        let up = (c.later_cost_multiplier - 1.0) * 0.1;
        ph.cost_mult = (ph.cost_mult * (1.0 + up)).min(self.gp.cost_mult_cap);
    }

    /// Add a care-gap hazard from a consequence: its 12-month death probability scaled by `scale`
    /// becomes a monthly hazard that stays in force for `gap_months`. `forgone_share` splits the
    /// hazard between forgone and delayed care for attribution.
    pub fn gap(&mut self, c: &Consequence, scale: f32, forgone_share: f32) {
        let p = (c.added_mortality_hazard * scale * self.gp.gap_scale).clamp(0.0, 0.99);
        if p <= 0.0 {
            return;
        }
        let h = crate::curves::monthly_from_annual_prob(p);
        if h > self.ph.gap_haz || self.ph.gap_left == 0 {
            self.ph.gap_haz = h;
            self.ph.gap_forgone_share = forgone_share;
        }
        self.ph.gap_left = self.gp.gap_months;
    }

    /// Record a diagnosis in the life history and the counter.
    pub fn diagnosed(&mut self, c: Cond) {
        *self.n_diagnoses += 1;
        let (id, now) = (self.who_id, self.now);
        self.sink.life_event_with(id, now, hs_core::metrics::LifeEventKind::Diagnosis, None, || {
            format!("diagnosed with {}", c.name())
        });
    }
}
