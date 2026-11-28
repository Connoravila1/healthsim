//! Acute episodes: events that need care now and whose outcome (death or
//! survival, sequelae) depends on the care received.
//!
//! # Counterfactual logic
//!
//! When an episode occurs, `step_month` computes `p_t`, the probability of
//! death **if timely care of reference quality is received**, and `p_u`, the
//! probability **if no care is received**. It raises the episode's needs; each
//! need carries a share of `p_u - p_t` as its `consequence_if_forgone`.
//! In `apply_results` the death probability is
//!
//! `p = p_t + sum(forgone needs' shares) + min(sum(late needs' shares x delay fraction), p_t x delayed_max_rise) + p_t x kq x (q_ref - q)`
//!
//! and the outcome is decided by comparing `p` with the uniform drawn from
//! the `Health` stream keyed by (person, month, outcome salt), which is the same
//! uniform in every scenario. A death with `p > p_t` is attributable to care
//! failure in proportion `(p - p_t) / p` (split into forgone, delayed and
//! quality parts): in expectation this equals the extra deaths caused by the
//! care failure.

use crate::common::*;
use crate::curves::Loader;
use crate::draws::Draws;
use crate::params::{Args, Params};
use crate::state::{AcuteRec, PersonHealth};
use hs_core::care::{CareNeed, CareResult, ConditionCode, ServiceLine, Urgency};
use hs_core::ids::PersonId;

/// One need of an episode.
#[derive(Clone, Copy, Debug)]
pub struct Line {
    /// Service.
    pub svc: ServiceLine,
    /// Units.
    pub units: f32,
    /// Urgency.
    pub urg: Urgency,
    /// Share of the episode's mortality consequence carried by this need.
    pub w: f32,
    /// Months the need can wait.
    pub defer: u8,
}

impl Line {
    /// A line that matters for survival (weight `w`).
    pub const fn new(svc: ServiceLine, units: f32, urg: Urgency, w: f32, defer: u8) -> Line {
        Line { svc, units, urg, w, defer }
    }
    /// An emergent line.
    pub const fn emergent(svc: ServiceLine, units: f32, w: f32) -> Line {
        Line { svc, units, urg: Urgency::Emergent, w, defer: 0 }
    }
}

/// Outcome of an episode's care.
#[derive(Clone, Copy, Debug)]
pub struct Outcome {
    /// Dies.
    pub died: bool,
    /// Death probability given the care actually received.
    pub p: f32,
    /// Part of `p` due to forgone care.
    pub forgone: f32,
    /// Part due to late care.
    pub delayed: f32,
    /// Part due to quality below the reference.
    pub quality: f32,
    /// Weighted share of the episode's care that failed (forgone, or late scaled by delay), `0..=1`.
    pub failed_share: f32,
    /// Some care was received.
    pub any_received: bool,
}

/// How far a late result has taken a need towards "never".
pub fn delay_fraction(gp: &crate::params::GenParams, need: &CareNeed, res: &CareResult) -> f32 {
    if !res.received {
        return 1.0;
    }
    let over = res.delay_months.saturating_sub(need.deferrable_months) as f32;
    if over <= 0.0 {
        0.0
    } else {
        (over / gp.delay_horizon[need.urgency.index()].max(0.5)).min(1.0)
    }
}

/// Update the running quality average.
pub fn update_quality(ph: &mut PersonHealth, q: f32, alpha: f32) {
    ph.quality += alpha * (q.clamp(0.0, 1.0) - ph.quality);
}

impl Params {
    /// Raise an episode's needs and record its pending outcome. Returns the episode id.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn emit_episode(
        &self,
        a: &mut Args,
        code: ConditionCode,
        lines: &[Line],
        p_t: f32,
        p_u: f32,
        sev: u8,
        dis: f32,
        cost_mult: f32,
        work: (u8, f32),
    ) -> u32 {
        let now = a.clk.month;
        let ep = a.ph.new_episode(a.who.id);
        let wsum: f32 = lines.iter().map(|l| l.w).sum::<f32>().max(1e-6);
        let added = (p_u - p_t).max(0.0);
        for l in lines {
            let c = cons(added * l.w / wsum, dis * l.w / wsum, 0.0, cost_mult);
            let shop = matches!(l.urg, Urgency::Scheduled | Urgency::Preventive) && l.svc != ServiceLine::Emergency;
            a.e.need(a.who, now, ep, code, l.svc, l.urg, l.units, shop, l.defer, c);
        }
        let epn = (ep.0 & 0xFFFF_FFFF) as u32;
        a.ph.push_acute(AcuteRec { code: code.0, sev, aux: 0, p_t, episode: epn });
        if work.0 > a.ph.acute_left || work.1 > a.ph.acute_loss {
            a.ph.acute_left = a.ph.acute_left.max(work.0);
            a.ph.acute_loss = a.ph.acute_loss.max(work.1);
        }
        a.e.event(a.who, EvKind::Acute, code.0);
        a.e.onset(a.who, code.0);
        epn
    }

    /// Decide the outcome of an episode from the results of its needs.
    pub(crate) fn resolve_episode(
        &self,
        clk: &Clock,
        id: PersonId,
        needs: &[CareNeed],
        results: &[CareResult],
        rec: &AcuteRec,
        kq: f32,
    ) -> Outcome {
        let (mut forgone, mut delayed, mut failed_w, mut tot_w) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
        let (mut qsum, mut qw) = (0.0f32, 0.0f32);
        let mut any = false;
        for (n, r) in needs.iter().zip(results) {
            let add = n.consequence_if_forgone.added_mortality_hazard;
            let w = if add > 0.0 { add } else { 1e-4 };
            tot_w += w;
            if !r.received {
                forgone += add;
                failed_w += w;
            } else {
                any = true;
                let f = delay_fraction(&self.gp, n, r);
                delayed += add * f;
                failed_w += w * f;
                qsum += r.quality * w;
                qw += w;
            }
        }
        // Care that arrives late is still care: it cannot take the episode further than `delayed_max_rise` above the timely-care risk (no care at all is the forgone part).
        let delayed = delayed.min(rec.p_t * self.gp.delayed_max_rise);
        let quality_part = if any && qw > 0.0 { rec.p_t * kq * (self.risk.rf.q_ref - qsum / qw) } else { 0.0 };
        let p = (rec.p_t + forgone + delayed + quality_part).clamp(0.0, 0.995);
        let mut d = Draws::new(clk, id, salt::OUTCOME);
        let died = (d.u(rec.code as u32 % 64) as f32) < p;
        Outcome { died, p, forgone, delayed, quality: quality_part, failed_share: failed_w / tot_w.max(1e-6), any_received: any }
    }
}

/// Parameters shared by the episode-based modules.
#[derive(Clone, Debug)]
pub struct EpisodeShapes {
    /// Share of an episode's life-saving consequence carried by the emergency visit.
    pub w_emergency: f32,
    /// ... by the inpatient stay.
    pub w_inpatient: f32,
    /// ... by a procedure.
    pub w_procedure: f32,
    /// ... by diagnostics (imaging, labs).
    pub w_diagnostic: f32,
}

impl EpisodeShapes {
    /// Load.
    pub fn load(ld: &Loader) -> Self {
        EpisodeShapes {
            w_emergency: ld.f("health.general.episode_weight.emergency"),
            w_inpatient: ld.f("health.general.episode_weight.inpatient"),
            w_procedure: ld.f("health.general.episode_weight.procedure"),
            w_diagnostic: ld.f("health.general.episode_weight.diagnostic"),
        }
    }
}
