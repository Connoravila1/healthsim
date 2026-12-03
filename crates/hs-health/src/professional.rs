//! Professional fees of hospital care and the work done in the office around a visit.
//!
//! **Office work.** A primary care or specialist visit is priced as one typical encounter; the tests, injections,
//! minor procedures and supplies of the same visit (EKG, spirometry, joint injections, skin biopsies, vaccines
//! given in the office) are a companion of `fixed` units on top, so that a visit's revenue matches the MEPS
//! expense per office-based event (about $200 against a $100 to $150 encounter).
//!
//! **Hospital fees.** The hospital lines are priced for the facility. The surgeon, anesthesiologist, hospitalist and consultant, the
//! emergency physician, the obstetrician and the neonatologist bill separately (in the NHE they are physician and
//! clinical services, not hospital care). A completed hospital encounter can require
//! physician time in the same episode, priced as specialist-visit units: `fixed` units per need plus `per_unit`
//! units per booked bed-day or session. A declined encounter incurs no associated professional charges.
//!
//! # Simplifications
//! The companion is a specialist-visit need that goes through the same seeking and capacity rules as any other
//! need (it can be refused on its own); facility prices keep their own physician labour, so a small part of
//! physician time is counted in both.

use crate::curves::Loader;
use hs_core::care::{CareNeed, ConditionCode, Consequence, ServiceLine as S, Urgency as U};

/// Service lines whose needs carry professional fees or office work.
const LINES: [S; 8] = [S::Emergency, S::InpatientMedical, S::InpatientSurgical, S::OutpatientSurgery, S::Maternity, S::Neonatal, S::PrimaryCare, S::SpecialistVisit];

/// Specialist-visit units of professional care per hospital need.
#[derive(Clone, Debug)]
pub struct ProfessionalFees {
    /// `(fixed, per_unit)` by the order of [`LINES`].
    units: [(f32, f32); 8],
}

impl ProfessionalFees {
    /// Load.
    pub fn load(ld: &Loader) -> Self {
        let units = std::array::from_fn(|i| {
            let s = LINES[i].slug();
            (ld.f(&format!("health.professional.{s}.fixed_units")), ld.f(&format!("health.professional.{s}.units_per_unit")))
        });
        ProfessionalFees { units }
    }

    /// Professional units for a need of this line and size (zero for lines without professional fees).
    pub fn units(&self, service: S, base_units: f32) -> f32 {
        match LINES.iter().position(|l| *l == service) {
            Some(i) => self.units[i].0 + self.units[i].1 * base_units,
            None => 0.0,
        }
    }

    /// Estimate professional work if this encounter is delivered as requested.
    pub fn companion(&self, n: &CareNeed) -> Option<CareNeed> {
        self.companion_for_delivery(n, n.service)
    }

    /// Professional work associated with the service actually delivered to this patient.
    pub fn companion_for_delivery(&self, n: &CareNeed, delivered: S) -> Option<CareNeed> {
        let units = self.units(delivered, n.base_units);
        if units <= 0.0 {
            return None;
        }
        Some(CareNeed {
            person: n.person,
            month: n.month,
            condition: ConditionCode::NONE,
            episode_id: n.episode_id,
            service: S::SpecialistVisit,
            urgency: if matches!(n.urgency, U::Emergent | U::Urgent) { U::Urgent } else { U::Scheduled },
            base_units: units,
            shoppable: false,
            deferrable_months: n.deferrable_months,
            consequence_if_forgone: Consequence::NONE,
        })
    }
}

#[cfg(test)]
mod tests {
    use crate::HealthSystem;
    use hs_core::care::{CareNeed, ConditionCode, Consequence, EpisodeId, ServiceLine as S, Urgency as U};
    use hs_core::ids::PersonId;
    use hs_core::units::Month;

    fn need(service: S, units: f32) -> CareNeed {
        CareNeed {
            person: PersonId(3),
            month: Month(5),
            condition: ConditionCode(100),
            episode_id: EpisodeId(9),
            service,
            urgency: U::Emergent,
            base_units: units,
            shoppable: false,
            deferrable_months: 0,
            consequence_if_forgone: Consequence { added_mortality_hazard: 0.1, added_disability: 0.1, progression_acceleration: 1.0, later_cost_multiplier: 1.0 },
        }
    }

    #[test]
    fn hospital_needs_carry_a_harmless_companion_in_the_same_episode() {
        let hs = HealthSystem::from_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../../params/health")).expect("builds");
        let pf = &hs.params().professional;
        let n = need(S::InpatientSurgical, 6.0);
        let c = pf.companion(&n).expect("surgery carries professional fees");
        assert_eq!((c.person, c.episode_id, c.month), (n.person, n.episode_id, n.month));
        assert_eq!(c.service, S::SpecialistVisit);
        assert_eq!(c.consequence_if_forgone.added_mortality_hazard, 0.0);
        assert_eq!(c.base_units, pf.units(S::InpatientSurgical, n.base_units));
        let office = pf.companion_for_delivery(&n, S::PrimaryCare).expect("substituted office service");
        assert_eq!(office.base_units, pf.units(S::PrimaryCare, n.base_units));
        // A longer stay carries at least as much physician time, and a pharmacy fill carries none.
        assert!(pf.units(S::InpatientMedical, 10.0) >= pf.units(S::InpatientMedical, 2.0));
        assert!(pf.companion_for_delivery(&n, S::PharmacyBrand).is_none());
    }
}
