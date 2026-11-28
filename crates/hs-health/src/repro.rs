//! Pregnancy, birth and newborns.
//!
//! # Mechanism
//!
//! * **Conception** at age-specific fertility (NCHS births per 1000 women by
//!   age band, raised to account for pregnancy losses). Births therefore
//!   follow observed fertility; abortion is not modelled separately (the
//!   rates are *net* of it).
//! * **Pregnancy** runs month by month. Complication risks (gestational
//!   diabetes, hypertensive disorders, twins) are drawn at conception from
//!   weight, age and hypertension. **Prenatal care** (a monthly maternity
//!   visit, ultrasound and labs) is raised as care needs; the number received
//!   lowers the chance of preterm birth and of stillbirth.
//! * **Delivery** at nine months (eight or seven if preterm). Cesarean
//!   delivery probability depends on complications and age. Delivery needs
//!   maternity care at once. The mother's death risk with timely care is
//!   resolved in `apply_results` with the delivery care outcome: with no
//!   skilled delivery care it is many times higher.
//! * **Births create new people** (after the parallel step) in the mother's
//!   household, with a congenital condition (heart defect or other) set with
//!   `PersonFlags::CONGENITAL`. Preterm and sick newborns need **neonatal
//!   intensive care**; whether it is received decides survival, resolved in
//!   `apply_results`.
//! * **Postpartum** visit the month after, and postpartum depression.

use crate::acute::Line;
use crate::common::*;
use crate::curves::{Loader, prob};
use crate::draws::Draws;
use crate::params::{ApplyArgs, Args, Params};
use crate::state::{AcuteRec, CondState, PersonHealth, fl, pf};
use hs_core::care::{ServiceLine as S, Urgency as U};
use hs_core::ids::PersonId;

/// Pregnancy and newborn parameters.
#[derive(Clone, Debug)]
pub struct ReproParams {
    /// Births per 1000 women per year in age bands 15-19, 20-24, 25-29, 30-34, 35-39, 40-44, 45-49.
    pub fertility: [f32; 7],
    /// Share of conceptions lost to miscarriage.
    pub miscarriage: f32,
    /// Gestational diabetes risk.
    pub gdm: f32,
    /// ... multiplier if obese.
    pub gdm_obese: f32,
    /// Hypertensive disorder of pregnancy risk.
    pub preeclampsia: f32,
    /// ... multiplier with chronic hypertension.
    pub preeclampsia_htn: f32,
    /// Twin share of pregnancies.
    pub twins: f32,
    /// Preterm birth risk with adequate prenatal care.
    pub preterm: f32,
    /// Multiplier on the preterm risk with inadequate prenatal care.
    pub preterm_no_prenatal: f32,
    /// Share of preterm births that are very preterm.
    pub very_preterm: f32,
    /// Months of prenatal care that count as adequate.
    pub adequate_prenatal: u8,
    /// Cesarean share without risk factors.
    pub cs_base: f32,
    /// ... added with complications.
    pub cs_complication: f32,
    /// ... added at 35 and over.
    pub cs_age: f32,
    /// Stillbirth risk with adequate care.
    pub stillbirth: f32,
    /// Multiplier with inadequate prenatal care.
    pub stillbirth_no_prenatal: f32,
    /// Maternal death risk per delivery with timely care.
    pub maternal_t: f32,
    /// Multiplier at 35 and over.
    pub maternal_age: f32,
    /// Multiplier with complications.
    pub maternal_complication: f32,
    /// Maternal death risk per delivery with no care.
    pub maternal_u: f32,
    /// Quality sensitivity.
    pub maternal_kq: f32,
    /// Delivery bed-days, vaginal.
    pub days_vaginal: f32,
    /// ... cesarean.
    pub days_cs: f32,
    /// Postpartum depression risk.
    pub ppd: f32,
    /// Months after delivery with no new conception.
    pub birth_gap: u8,
    /// Male share of births.
    pub male_share: f32,
    /// Congenital heart defect share of births.
    pub chd: f32,
    /// Other major congenital anomaly share of births.
    pub anomaly: f32,
    /// Share of term, otherwise healthy newborns needing neonatal care.
    pub nicu_term: f32,
    /// Share of late preterm babies (34 to 36 weeks) admitted to neonatal care.
    pub nicu_late: f32,
    /// Share of babies with a heart defect admitted to neonatal care.
    pub nicu_heart: f32,
    /// Share of babies with another major anomaly admitted to neonatal care.
    pub nicu_other: f32,
    /// Neonatal-care days by category (very preterm, late preterm, heart defect, other anomaly, term).
    pub nicu_days: [f32; 5],
    /// Neonatal death with care by category.
    pub nicu_p_t: [f32; 5],
    /// Neonatal death without care by category.
    pub nicu_p_u: [f32; 5],
    /// Neonatal quality sensitivity.
    pub nicu_kq: f32,
    /// Surgery units for a newborn heart defect.
    pub chd_surgery_units: f32,
    /// Prenatal-care need consequence: added stillbirth-related mortality per missed visit.
    pub prenatal_miss_mort: f32,
}

impl ReproParams {
    /// Load.
    pub fn load(ld: &Loader) -> Self {
        let bands = ["15_19", "20_24", "25_29", "30_34", "35_39", "40_44", "45_49"];
        let cat = |k: &str| -> [f32; 5] {
            ["very_preterm", "late_preterm", "heart_defect", "other_anomaly", "term"]
                .map(|c| ld.f(&format!("health.newborn.{k}.{c}")))
        };
        ReproParams {
            fertility: bands.map(|b| ld.f(&format!("health.pregnancy.births_per1000_women.{b}"))),
            miscarriage: ld.f("health.pregnancy.miscarriage_share"),
            gdm: ld.f("health.pregnancy.gestational_diabetes"),
            gdm_obese: ld.f("health.pregnancy.gestational_diabetes_obese_mult"),
            preeclampsia: ld.f("health.pregnancy.hypertensive_disorder"),
            preeclampsia_htn: ld.f("health.pregnancy.hypertensive_disorder_chronic_htn_mult"),
            twins: ld.f("health.pregnancy.twin_share"),
            preterm: ld.f("health.pregnancy.preterm_birth"),
            preterm_no_prenatal: ld.f("health.pregnancy.preterm_no_prenatal_mult"),
            very_preterm: ld.f("health.pregnancy.very_preterm_share_of_preterm"),
            adequate_prenatal: ld.f("health.pregnancy.adequate_prenatal_months") as u8,
            cs_base: ld.f("health.pregnancy.cesarean_base"),
            cs_complication: ld.f("health.pregnancy.cesarean_complication_add"),
            cs_age: ld.f("health.pregnancy.cesarean_age35_add"),
            stillbirth: ld.f("health.pregnancy.stillbirth"),
            stillbirth_no_prenatal: ld.f("health.pregnancy.stillbirth_no_prenatal_mult"),
            maternal_t: ld.f("health.pregnancy.maternal_death_per_delivery"),
            maternal_age: ld.f("health.pregnancy.maternal_death_age35_mult"),
            maternal_complication: ld.f("health.pregnancy.maternal_death_complication_mult"),
            maternal_u: ld.f("health.pregnancy.maternal_death_per_delivery_no_care"),
            maternal_kq: ld.f("health.pregnancy.maternal_quality_sensitivity"),
            days_vaginal: ld.f("health.pregnancy.delivery_days_vaginal"),
            days_cs: ld.f("health.pregnancy.delivery_days_cesarean"),
            ppd: ld.f("health.pregnancy.postpartum_depression"),
            birth_gap: ld.f("health.pregnancy.birth_gap_months") as u8,
            male_share: ld.f("health.newborn.male_share"),
            chd: ld.f("health.newborn.congenital_heart_defect"),
            anomaly: ld.f("health.newborn.other_major_anomaly"),
            nicu_term: ld.f("health.newborn.term_neonatal_care_share"),
            nicu_late: ld.f("health.newborn.late_preterm_neonatal_care_share"),
            nicu_heart: ld.f("health.newborn.heart_defect_neonatal_care_share"),
            nicu_other: ld.f("health.newborn.other_anomaly_neonatal_care_share"),
            nicu_days: cat("neonatal_care_days"),
            nicu_p_t: cat("neonatal_death_with_care"),
            nicu_p_u: cat("neonatal_death_without_care"),
            nicu_kq: ld.f("health.newborn.quality_sensitivity"),
            chd_surgery_units: ld.f("health.newborn.heart_defect_surgery_units"),
            prenatal_miss_mort: ld.f("health.pregnancy.prenatal_missed_visit_mortality"),
        }
    }

    /// Births per woman-year at `age` (zero outside 15-49).
    pub fn births_per_year(&self, age: u32) -> f32 {
        if !(15..=49).contains(&age) {
            return 0.0;
        }
        self.fertility[((age - 15) / 5) as usize] / 1000.0
    }

    /// Monthly conception hazard of a woman who is not pregnant or in the postpartum gap (zero outside 15-49).
    /// The age-specific birth rate is per woman-year of all women, but conceptions only happen while not
    /// pregnant and not in the gap after a delivery, so the hazard is raised by the share of time blocked.
    pub fn conception_hazard(&self, age: u32) -> f32 {
        if !(15..=49).contains(&age) {
            return 0.0;
        }
        let b = ((age - 15) / 5) as usize;
        let per_year = self.fertility[b] / 1000.0 / (1.0 - self.miscarriage).max(0.3);
        // Months blocked per conception: nine of pregnancy and the gap after a birth, three of a pregnancy that ends in a loss.
        let blocked = ((1.0 - self.miscarriage) * (9.0 + self.birth_gap as f32) + self.miscarriage * 3.0) / 12.0;
        per_year / (1.0 - per_year * blocked).max(0.5) / 12.0
    }
}

impl Params {
    /// Pregnancy, delivery and postpartum.
    pub(crate) fn step_repro(&self, a: &mut Args) {
        if !a.who.female || !(12..=55).contains(&a.who.age) {
            return;
        }
        let r = &self.repro;
        let now = a.clk.month;
        let ph = &mut *a.ph;
        if ph.postpartum > 0 {
            ph.postpartum -= 1;
            if ph.postpartum + 1 == r.birth_gap {
                // Postpartum visit the month after delivery.
                let ep = ph.new_episode(a.who.id);
                // An office visit, not a hospital maternity day (the delivery bed-days are priced with the delivery).
                a.e.need(a.who, now, ep, code::POSTPARTUM, S::SpecialistVisit, U::Scheduled, 1.0, false, 1, cons(0.0003, 0.01, 0.0, 1.5));
            }
        }
        if ph.preg_month == 0 {
            let h = r.conception_hazard(a.who.age);
            if h <= 0.0 || ph.postpartum > 0 {
                return;
            }
            let mut d = Draws::new(a.clk, a.who.id, salt::PREG);
            if d.u(0) < prob(h) as f64 {
                ph.preg_month = 1;
                ph.gest_months = 9;
                ph.prenatal = 0;
                ph.preg_flags = 0;
                let obese = if ph.bmi == 2 { r.gdm_obese } else { 1.0 };
                if d.u(4) < (r.gdm * obese) as f64 {
                    ph.preg_flags |= pf::GDM;
                }
                let htn = if ph.cond(Cond::Hypertension).has() { r.preeclampsia_htn } else { 1.0 };
                if d.u(5) < (r.preeclampsia * htn) as f64 {
                    ph.preg_flags |= pf::PREECLAMPSIA;
                }
                if d.u(3) < r.twins as f64 {
                    ph.preg_flags |= pf::MULTIPLE;
                }
                a.e.ctr.conceptions += 1;
                a.e.event(a.who, EvKind::Pregnancy, 0);
                a.e.onset(a.who, 150);
            }
            return;
        }
        // Pregnant.
        ph.preg_month += 1;
        let pm = ph.preg_month;
        let mut d = Draws::new(a.clk, a.who.id, salt::PREG ^ 0x40);
        if pm == 3 && d.u(6) < r.miscarriage as f64 {
            a.e.ctr.miscarriages += 1;
            let ep = ph.new_episode(a.who.id);
            let c = cons(0.0005, 0.0, 0.0, 1.5);
            a.e.need(a.who, now, ep, code::MISCARRIAGE, S::Emergency, U::Urgent, 1.0, false, 0, c);
            a.e.need(a.who, now, ep, code::MISCARRIAGE, S::Imaging, U::Urgent, 1.0, false, 0, c);
            ph.preg_month = 0;
            ph.preg_flags = 0;
            ph.prenatal = 0;
            return;
        }
        if pm == 6 {
            let adequate = ph.prenatal >= r.adequate_prenatal.saturating_sub(3);
            let p = r.preterm * if adequate { 1.0 } else { r.preterm_no_prenatal } * if ph.preg_flags & pf::MULTIPLE != 0 { 3.0 } else { 1.0 };
            if d.u(2) < p.min(0.9) as f64 {
                ph.gest_months = if d.u(7) < r.very_preterm as f64 { 7 } else { 8 };
            }
        }
        if pm < ph.gest_months {
            // Prenatal care this month.
            if pm >= 2 {
                let ep = ph.new_episode(a.who.id);
                let c = cons(r.prenatal_miss_mort, 0.0, 0.0, 1.2);
                a.e.need(a.who, now, ep, code::PRENATAL, S::SpecialistVisit, U::Maintenance, 1.0, true, 1, c);
                if pm == 3 || pm == 6 {
                    a.e.need(a.who, now, ep, code::PRENATAL, S::Imaging, U::Maintenance, 1.0, true, 1, c);
                }
                if pm == 2 || pm == 5 || pm == 7 {
                    a.e.need(a.who, now, ep, code::PRENATAL, S::Lab, U::Maintenance, 1.0, true, 1, c);
                }
            }
            return;
        }
        // Delivery.
        let flags = ph.preg_flags;
        let complicated = flags & (pf::GDM | pf::PREECLAMPSIA | pf::MULTIPLE) != 0;
        let adequate = ph.prenatal >= r.adequate_prenatal;
        let p_cs = r.cs_base + if complicated { r.cs_complication } else { 0.0 } + if a.who.age >= 35 { r.cs_age } else { 0.0 };
        let cs = d.u(8) < p_cs as f64;
        let p_sb = r.stillbirth
            * if adequate { 1.0 } else { r.stillbirth_no_prenatal }
            * if flags & pf::PREECLAMPSIA != 0 { 1.8 } else { 1.0 }
            * if ph.gest_months < 9 { 4.0 } else { 1.0 };
        let still = d.u(9) < p_sb.min(0.5) as f64;
        let ep_flags = flags | if cs { pf::PLANNED_CS } else { 0 };
        let sh = &self.gp.shapes;
        let p_t = (r.maternal_t * if a.who.age >= 35 { r.maternal_age } else { 1.0 } * if complicated { r.maternal_complication } else { 1.0 }).min(0.5);
        let p_u = r.maternal_u.max(p_t);
        let days = if cs { r.days_cs } else { r.days_vaginal };
        let mut lines = vec![
            Line::emergent(S::Maternity, days, sh.w_emergency + sh.w_inpatient),
            Line::emergent(S::Lab, 1.0, sh.w_diagnostic),
        ];
        if complicated {
            lines.push(Line::emergent(S::InpatientMedical, 2.0, sh.w_procedure));
        }
        self.emit_episode(a, code::DELIVERY, &lines, p_t, p_u, cs as u8, 0.02, 1.5, (2, 0.9));
        let ph = &mut *a.ph;
        if still {
            a.e.ctr.stillbirths += 1;
        } else {
            a.e.births.push(BirthReq { mother: a.who.id, gest_months: ph.gest_months, csection: cs, preg_flags: ep_flags, prenatal: ph.prenatal });
        }
        if d.u(10) < r.ppd as f64 && !ph.cond(Cond::Depression).has() {
            ph.c[Cond::Depression.idx()] = CondState { stage: 1, flags: 0, months: 0, a: 0, b: 0 };
            a.e.onset(a.who, Cond::Depression.code().0);
        }
        ph.preg_month = 0;
        ph.preg_flags = 0;
        ph.prenatal = 0;
        ph.postpartum = r.birth_gap;
        if !still {
            ph.parity = ph.parity.saturating_add(1);
        }
    }

    /// Sex and congenital condition of the baby of a delivery (`0` none, `1` heart defect, `2` other).
    /// Drawn from the mother's stream so they do not depend on care.
    pub(crate) fn newborn_traits(&self, clk: &Clock, mother: PersonId) -> (bool, u8) {
        let r = &self.repro;
        let mut d = Draws::new(clk, mother, salt::PREG ^ 0x80);
        let male = d.u(0) < r.male_share as f64;
        let heart = d.u(1) < r.chd as f64;
        let other = !heart && d.u(2) < r.anomaly as f64;
        (male, if heart { 1 } else if other { 2 } else { 0 })
    }

    /// Prepare the state and neonatal care of a newborn. Returns the needs.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn init_newborn(&self, clk: &Clock, mother: PersonId, req: &BirthReq, congenital: u8, ph: &mut PersonHealth, who: &Who) -> Vec<hs_core::care::CareNeed> {
        let r = &self.repro;
        let mut d = Draws::new(clk, mother, salt::PREG ^ 0x80);
        *ph = PersonHealth::default();
        ph.quality = self.risk.rf.q_ref;
        ph.adherence = 0.7;
        ph.stagger = (who.id.0 % 12) as u8;
        let heart = congenital == 1;
        let other = congenital == 2;
        if heart {
            ph.c[Cond::Congenital.idx()] = CondState { stage: 1, flags: fl::DX, months: 0, a: 255, b: 0 };
        } else if other {
            ph.c[Cond::Congenital.idx()] = CondState { stage: 2, flags: fl::DX, months: 0, a: 255, b: 0 };
        }
        let complicated = req.preg_flags & (pf::GDM | pf::PREECLAMPSIA | pf::MULTIPLE) != 0;
        // Only some babies of each risk group go to neonatal care; each admission draw has its own position.
        let heart_adm = heart && d.u(5) < r.nicu_heart as f64;
        let other_adm = other && d.u(6) < r.nicu_other as f64;
        let late_adm = d.u(7) < r.nicu_late as f64;
        let cat = if req.gest_months <= 7 {
            Some(0)
        } else if req.gest_months == 8 {
            if heart_adm {
                Some(2)
            } else if late_adm || other_adm {
                Some(1)
            } else {
                None
            }
        } else if heart_adm {
            Some(2)
        } else if other_adm {
            Some(3)
        } else if d.u(3) < r.nicu_term as f64 || (complicated && d.u(4) < r.nicu_term as f64 * 3.0) {
            Some(4)
        } else {
            None
        };
        let mut e = Emit::default();
        if let Some(c) = cat {
            let p_t = r.nicu_p_t[c];
            let p_u = r.nicu_p_u[c].max(p_t);
            let sh = &self.gp.shapes;
            let mut lines = vec![
                Line::emergent(S::Neonatal, r.nicu_days[c], sh.w_inpatient + sh.w_emergency),
                Line::emergent(S::Lab, 3.0, sh.w_diagnostic),
            ];
            if heart {
                lines.push(Line::emergent(S::InpatientSurgical, r.chd_surgery_units, sh.w_procedure));
            }
            let mut a = Args { clk, who, ph, e: &mut e, suspended: false };
            self.emit_episode(&mut a, code::NEONATAL, &lines, p_t, p_u, c as u8, 0.1, 2.0, (0, 0.0));
        }
        e.needs
    }

    /// Mother's delivery outcome: survival and the postpartum state.
    pub(crate) fn done_delivery(&self, a: &mut ApplyArgs, o: &crate::acute::Outcome) {
        a.ph.frailty = (a.ph.frailty + 0.0).min(1.0);
        if o.failed_share > 0.0 {
            a.ph.dis_perm = (a.ph.dis_perm + 0.03 * o.failed_share).min(0.9);
        }
    }

    /// Apply a prenatal-care result.
    pub(crate) fn apply_prenatal(&self, a: &mut ApplyArgs) {
        if a.res.received {
            a.ph.prenatal = a.ph.prenatal.saturating_add(1);
        }
    }

    /// Cause and quality sensitivity of the acute codes of this module.
    pub(crate) fn repro_acute(&self, code: u16) -> Option<(Cause, f32)> {
        match code {
            116 => Some((Cause::Maternal, self.repro.maternal_kq)),
            118 => Some((Cause::Neonatal, self.repro.nicu_kq)),
            _ => None,
        }
    }
}

#[allow(dead_code)]
type _R = AcuteRec;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::HealthSystem;
    use hs_core::rng::RunSeeds;
    use hs_core::units::Month;

    fn params() -> HealthSystem {
        HealthSystem::from_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../../params/health")).expect("builds")
    }

    #[test]
    fn conception_hazard_gives_the_birth_rate_of_all_women() {
        let hs = params();
        let r = &hs.params().repro;
        let blocked = ((1.0 - r.miscarriage) * (9.0 + r.birth_gap as f32) + r.miscarriage * 3.0) / 12.0;
        for age in [17, 22, 27, 32, 37, 42, 47] {
            // A woman who is free conceives at `lambda` a year; the share of her time that is free is 1 / (1 + lambda x blocked).
            let lambda = r.conception_hazard(age) * 12.0;
            let births = lambda / (1.0 + lambda * blocked) * (1.0 - r.miscarriage);
            let want = r.births_per_year(age);
            assert!((births / want - 1.0).abs() < 0.08, "age {age}: {births} against {want}");
        }
        assert_eq!(r.conception_hazard(14), 0.0);
        assert_eq!(r.conception_hazard(50), 0.0);
        // About 1.7 births per woman over the reproductive years (2019: 1.71).
        let tfr: f32 = (15..50).map(|a| r.births_per_year(a)).sum();
        assert!((1.6..1.8).contains(&tfr), "total fertility {tfr}");
    }

    #[test]
    fn about_nine_percent_of_births_go_to_neonatal_care() {
        let hs = params();
        let prm = hs.params();
        let who = Who { id: PersonId(0), idx: 0, age_m: 0, age: 0, female: true, care_seeking: 0.5, literacy: 0.5, limited: false };
        let (mut births, mut admitted, mut days) = (0u32, 0u32, 0.0f32);
        for i in 0..40_000u32 {
            let clk = Clock { seeds: RunSeeds::new(11, "nicu"), month: Month(3) };
            let mother = PersonId(i);
            let mut d = Draws::new(&clk, mother, 77);
            // The gestation and complication mix of the pregnancy model.
            let preterm = d.u(0) < prm.repro.preterm as f64;
            let gest = if !preterm { 9 } else if d.u(1) < prm.repro.very_preterm as f64 { 7 } else { 8 };
            let flags = if d.u(2) < 0.16 { pf::GDM } else { 0 };
            let req = BirthReq { mother, gest_months: gest, csection: false, preg_flags: flags, prenatal: 6 };
            let (_, congenital) = prm.newborn_traits(&clk, mother);
            let mut ph = PersonHealth::default();
            let needs = prm.init_newborn(&clk, mother, &req, congenital, &mut ph, &who);
            births += 1;
            if !needs.is_empty() {
                admitted += 1;
                days += needs.iter().filter(|n| n.service == S::Neonatal).map(|n| n.base_units).sum::<f32>();
            }
        }
        let share = admitted as f32 / births as f32;
        assert!((0.075..0.105).contains(&share), "neonatal care admission share {share}");
        // Mean stay of an admitted baby: a few days for most, weeks for the very preterm.
        let mean = days / admitted as f32;
        assert!((8.0..25.0).contains(&mean), "mean neonatal care days {mean}");
    }
}
