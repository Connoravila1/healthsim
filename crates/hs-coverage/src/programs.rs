//! Public programs: eligibility, fee schedules, enrollment and the state budget squeeze.
//!
//! Programs are products with `Owner::Program`, created once at start. Which of them are *active* depends on
//! the policy in force this month (so a timeline switching from the current system to single payer changes who
//! is enrolled in the transition month). Enrollment is a holding that is renewed monthly while the person
//! stays eligible, which is what makes Medicaid churn a visible mechanism.

use crate::Coverage;
use crate::actuarial::Terms;
use crate::state::{RenewalNotice, Source, UnwindCase};
use crate::util::{interp, money, salt, u01};
use hs_core::care::ServiceLine;
use hs_core::ctx::Ctx;
use hs_core::ids::{HouseholdId, PersonId, ProductId};
use hs_core::macroecon::Regime;
use hs_core::people::{HolderRole, Holding, People, PersonFlags};
use hs_core::policy::{PublicCoverage, RateSetting, SafetyNet};
use hs_core::rng::StreamKind;
use hs_core::units::{Money, Month};
use hs_market_api::PublicProgram;

#[derive(Clone, Copy, PartialEq, Eq)]
enum MedicaidBasis {
    Income,
    CountyDemonstration,
    AgedDisabledOrLongTermCare,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum MedicaidDecision { Enrollment, Renewal, NoDetermination }

#[derive(Default)]
struct MedicaidReview {
    waiting: bool,
    due: bool,
    // Effective loss lags for adverse eligibility and unresolved paperwork on the initial review.
    notice_months: Option<(u32, u32)>,
}

impl Coverage {
    /// Is a public program running under the policy in force?
    pub fn program_active(&self, program: PublicProgram) -> bool {
        match program {
            PublicProgram::Medicare => matches!(self.pol.coverage, PublicCoverage::CurrentUs { medicare: true, .. }),
            PublicProgram::Medicaid => self.medicaid_on(),
            PublicProgram::SinglePayer => matches!(self.pol.coverage, PublicCoverage::SinglePayer),
            // Under the mandate the universal basic plan is the insurer of last resort, used only where no private basic plan is on sale.
            PublicProgram::UniversalBasic => matches!(self.pol.coverage, PublicCoverage::UniversalBasic | PublicCoverage::MandateSubsidy),
            PublicProgram::UniversalCatastrophic => matches!(self.pol.coverage, PublicCoverage::UniversalCatastrophic { .. }),
            PublicProgram::Backstop => matches!(self.pol.safety_net, SafetyNet::BornSickBackstop),
            PublicProgram::OtherDirect => true,
        }
    }

    /// Medicaid (or the Medicaid-like safety net) is running.
    pub(crate) fn medicaid_on(&self) -> bool {
        matches!(self.pol.coverage, PublicCoverage::CurrentUs { medicaid: true, .. }) || self.medicaid_like_only()
    }

    /// The Medicaid-like safety net runs without a Medicaid program of its own (so it is expanded everywhere).
    pub(crate) fn medicaid_like_only(&self) -> bool {
        matches!(self.pol.safety_net, SafetyNet::MedicaidLike) && !matches!(self.pol.coverage, PublicCoverage::CurrentUs { medicaid: true, .. } | PublicCoverage::SinglePayer)
    }

    /// ACA credits and cost-sharing reductions are on.
    pub(crate) fn aca_on(&self) -> bool {
        matches!(self.pol.coverage, PublicCoverage::CurrentUs { aca_subsidies: true, .. })
    }

    /// Whether the current policy operates a subsidised individual exchange.
    pub fn exchange_open(&self) -> bool {
        self.aca_on() || matches!(self.pol.coverage, PublicCoverage::MandateSubsidy)
    }

    /// How accessible coverage is to a person without a job, `0..=1`, for the population crate's retirement
    /// hook (job lock before 65). Universal regimes give 1 (0.9 for a catastrophic-only tier); Medicaid-eligible
    /// people get 1; otherwise it is the affordability of the regional benchmark individual premium after any
    /// premium tax credit: `1 - premium / (unaffordable_share x household income)`, clamped, and halved
    /// where insurers need not issue to everyone.
    pub fn pre65_access(&self, people: &People, person: PersonId, now: Month, unaffordable_share: f64) -> f32 {
        match self.pol.coverage {
            PublicCoverage::SinglePayer | PublicCoverage::UniversalBasic | PublicCoverage::MandateSubsidy => return 1.0,
            PublicCoverage::UniversalCatastrophic { .. } => return 0.9,
            _ => {}
        }
        if self.medicaid_on() && self.medicaid_eligible(people, person, now) {
            return 1.0;
        }
        let family = crate::family::resources(people, person, now, false);
        let income = family.income.dollars();
        if income <= 1.0 {
            return 0.0;
        }
        let bench = self.benchmark.get(self.region_of(people, person)).copied().unwrap_or(0.0);
        let net = match self.ptc_contribution(income / self.exchange_cutoff(people, person, now, family.size)) {
            Some(share) => (share * income).min(bench),
            None => bench,
        };
        let mut a = (1.0 - net / (unaffordable_share.max(0.01) * income)).clamp(0.0, 1.0);
        if !self.pol.insurance.guaranteed_issue {
            a *= 0.5;
        }
        a as f32
    }

    /// Federal poverty level for a household of `size` (dollars), indexed with consumer prices.
    pub fn fpl(&self, size: usize) -> f64 {
        (self.p.fpl_single_dollars + self.p.fpl_per_additional_dollars * (size.max(1) - 1) as f64) * self.cpi_level
    }

    /// Household income relative to the poverty level of the household.
    pub(crate) fn fpl_ratio(&self, people: &People, person: PersonId) -> f64 {
        let h = people.household[person.idx()];
        let size = people.living_members(h).count().max(1);
        people.household_income(h).dollars().max(0.0) / self.fpl(size)
    }

    pub(crate) fn exchange_cutoff(&self, people: &People, person: PersonId, now: Month, size: usize) -> f64 {
        let h = people.household[person.idx()];
        self.history.and_then(|history| history.exchange_guideline(people.households.residence(h), now, size))
            .unwrap_or_else(|| self.fpl(size))
    }

    /// The Medicare price of one resource unit (dollars) in a region.
    pub(crate) fn medicare_unit(&self, service: ServiceLine, region: usize) -> f64 {
        self.p.sched_medicare[service.index()] * self.geo.get(region).copied().unwrap_or(1.0) * self.public_price_level()
    }

    /// Price level of administered schedules: market inflation less the update drag.
    pub(crate) fn public_price_level(&self) -> f64 {
        self.price_level * self.drag_level
    }

    /// Fee schedule multiple of a program relative to Medicare, or `None` if the program is not running.
    pub(crate) fn schedule_multiple(&self, program: PublicProgram) -> Option<f64> {
        if !self.program_active(program) {
            return None;
        }
        let rate_multiple = match self.pol.prices.all_payer_rate_setting {
            RateSetting::MedicareMultiple { multiple } => Some(multiple as f64),
            RateSetting::Off => None,
        };
        Some(match program {
            PublicProgram::Medicare => 1.0,
            PublicProgram::Medicaid => self.p.sched_medicaid_to_medicare * (1.0 - self.squeeze),
            PublicProgram::SinglePayer => rate_multiple.unwrap_or(self.p.sched_single_payer_multiple),
            PublicProgram::UniversalBasic => self.p.sched_universal_basic_to_medicare,
            PublicProgram::UniversalCatastrophic => self.p.sched_catastrophic_to_medicare,
            PublicProgram::Backstop => self.p.sched_backstop_to_medicare,
            PublicProgram::OtherDirect => self.p.sched_direct_to_medicare,
        })
    }

    /// Administered unit price (dollars) of a program's fee schedule.
    pub(crate) fn admin_price(&self, program: PublicProgram, service: ServiceLine, region: usize) -> Option<f64> {
        // Medicaid pays hospitals more than its fee schedule: supplemental payments (disproportionate share, upper
        // payment limit programs) bring its payment to about the Medicare level.
        let uplift = match service {
            ServiceLine::Emergency | ServiceLine::InpatientMedical | ServiceLine::InpatientSurgical | ServiceLine::OutpatientSurgery | ServiceLine::Maternity | ServiceLine::Neonatal if program == PublicProgram::Medicaid => {
                self.p.sched_medicaid_hospital_uplift
            }
            _ => 1.0,
        };
        self.schedule_multiple(program).map(|m| self.medicare_unit(service, region) * m * uplift)
    }

    /// Administrative cost ratio of a program (share of benefits).
    pub(crate) fn program_admin_ratio(&self, program: PublicProgram) -> f64 {
        match program {
            PublicProgram::Medicare => self.p.medicare_admin_ratio,
            PublicProgram::Medicaid => self.p.public_admin_ratio_medicaid,
            PublicProgram::SinglePayer => self.p.public_admin_ratio_single_payer,
            _ => self.p.public_admin_ratio_other,
        }
    }

    /// Nominal cost sharing of a public program, with the primary-care copay in dollars.
    pub(crate) fn program_terms(&self, program: PublicProgram, fpl_ratio: f64, household_income: Money) -> (Terms, f64) {
        match program {
            PublicProgram::Medicare => (Terms { ded: self.p.medicare_part_b_deductible * self.cpi_level, coins: self.p.medicare_coinsurance, oop_max: f64::INFINITY }, 0.0),
            PublicProgram::Medicaid => (Terms::FULL, if fpl_ratio > 1.0 { self.p.medicaid_copay } else { 0.0 }),
            PublicProgram::SinglePayer => (Terms::FULL, self.p.public_single_payer_copay),
            PublicProgram::UniversalBasic => (Terms { ded: self.p.public_basic_deductible, coins: self.p.public_basic_coinsurance, oop_max: self.p.public_basic_oop_max }, 0.0),
            PublicProgram::UniversalCatastrophic => {
                let d = match &self.pol.coverage {
                    PublicCoverage::UniversalCatastrophic { deductible } => deductible.amount_for(household_income).dollars(),
                    _ => 0.0,
                };
                (Terms { ded: d, coins: self.p.public_catastrophic_coinsurance, oop_max: f64::INFINITY }, 0.0)
            }
            PublicProgram::Backstop | PublicProgram::OtherDirect => (Terms::FULL, 0.0),
        }
    }

    // ------------------------------------------------------------------ eligibility

    /// Medicare: age, disability after the waiting period, or end-stage renal disease after its waiting period.
    pub(crate) fn medicare_eligible(&self, people: &People, person: PersonId, now: Month) -> bool {
        if !self.program_active(PublicProgram::Medicare) {
            return false;
        }
        let i = person.idx();
        if people.age_years(person, now) >= hs_core_age(&self.medicare_age) {
            return true;
        }
        let wait = |since: Option<Month>, months: f64| since.is_some_and(|s| now.since(s) as f64 >= months);
        // Disability: SSDI entitlement five months after onset, Medicare 24 months after entitlement.
        let dis_wait = self.p.medicare_disability_wait_months + self.p.ssdi_entitlement_lag_months;
        (people.age_years(person, now) >= 18
            && ((self.pc.disability_long[i] && people.flags[i].contains(PersonFlags::WORK_LIMITED)) || wait(self.pc.disability_since[i], dis_wait)))
            || wait(self.pc.esrd_since[i], self.p.medicare_esrd_wait_months)
    }

    /// Medicaid or CHIP by age group, household income, region expansion and (for the aged and disabled) assets.
    pub(crate) fn medicaid_eligible(&self, people: &People, person: PersonId, now: Month) -> bool {
        self.medicaid_basis(people, person, now).is_some()
    }

    /// Whether the county adult demonstration is the resident's only current Medicaid eligibility route.
    pub fn eligible_only_under_county_waiver(&self, people: &People, person: PersonId, now: Month) -> bool {
        self.medicaid_basis(people, person, now) == Some(MedicaidBasis::CountyDemonstration)
    }

    fn medicaid_basis(&self, people: &People, person: PersonId, now: Month) -> Option<MedicaidBasis> {
        if !self.medicaid_on() {
            return None;
        }
        let i = person.idx();
        let age = people.age_years(person, now);
        let ratio = self.fpl_ratio(people, person);
        let cut = 1.0 - self.squeeze;
        if age >= 18 && self.medicaid_ltc_eligible(people, person, now) {
            return Some(MedicaidBasis::AgedDisabledOrLongTermCare);
        }
        // People in the disability state: SSI recipients categorically, others by the disability pathways (children
        // regardless of parental income up to the home-care option's limit, adults by income and assets).
        let limited = people.flags[i].contains(PersonFlags::WORK_LIMITED);
        if limited && age < 65 {
            if self.pc.ssi.get(i).copied().unwrap_or(false) {
                return Some(MedicaidBasis::AgedDisabledOrLongTermCare);
            }
            let disability_path = if age < 19 {
                ratio <= self.p.medicaid_disabled_child_fpl * cut
            } else {
                ratio <= self.p.medicaid_aged_disabled_fpl * cut && people.assets[i].dollars() <= self.p.medicaid_disabled_asset_limit
            };
            if disability_path { return Some(MedicaidBasis::AgedDisabledOrLongTermCare); }
        }
        let h = people.household[i];
        let historical = self.history.filter(|_| !self.medicaid_like_only()).map(|history| history.limits(people.households.residence(h), now));
        let non_magi_ratio = ratio;
        let use_magi = self.history.is_none_or(|history| history.magi_in_force(now));
        let ratio = if use_magi { self.magi_income_ratio(people, person, now) } else { ratio };
        if age < 19 {
            return (ratio <= historical.map_or(self.p.medicaid_child_fpl * cut, |(rules, _)| rules.child)).then_some(MedicaidBasis::Income);
        }
        let asset_path = age >= 65 || people.disability[i] as f64 >= self.p.medicare_disability_threshold;
        if asset_path && non_magi_ratio <= self.p.medicaid_aged_disabled_fpl && people.assets[i].dollars() <= self.p.medicaid_aged_disabled_asset_limit {
            return Some(MedicaidBasis::AgedDisabledOrLongTermCare);
        }
        if age >= 65 || self.medicare_eligible(people, person, now) {
            return None;
        }
        let parent = self.has_child_in_household(people, person, now);
        let limit = if let Some((rules, expanded)) = historical {
            let categorical = if parent { rules.parent } else { rules.childless };
            let ordinary = if expanded { categorical.max(self.p.medicaid_adult_fpl_expansion) } else { categorical };
            let waiver = if parent { rules.demonstration_parent } else { rules.demonstration_childless };
            if (ordinary <= 0.0 || ratio > ordinary) && !people.flags[i].contains(PersonFlags::PREGNANT)
                && waiver > 0.0 && ratio <= waiver {
                return Some(MedicaidBasis::CountyDemonstration);
            }
            ordinary
        } else if self.medicaid_like_only() || self.household_in_expansion_state(people.households.residence(h)) {
            self.p.medicaid_adult_fpl_expansion * cut
        } else if parent {
            self.p.medicaid_parent_fpl_non_expansion * cut
        } else {
            0.0
        };
        // Zero in the eligibility tables means the pathway is closed.
        (limit > 0.0 && ratio <= limit).then_some(MedicaidBasis::Income)
    }

    pub(crate) fn has_child_in_household(&self, people: &People, person: PersonId, now: Month) -> bool {
        people.living_members(people.household[person.idx()]).any(|m| m != person && people.age_years(m, now) < 19
            && (!people.has_family_roster() || crate::family::parent_of(people, person, m)))
    }

    /// Medicaid take-up draw for a person in a given period: eligible people enroll with the group's participation rate.
    pub(crate) fn medicaid_takes_up(&self, ctx: &Ctx, people: &People, person: PersonId, period: u32) -> bool {
        let child = people.age_years(person, ctx.month) < 19;
        let rate = if child { self.p.medicaid_takeup_child } else { self.p.medicaid_takeup_adult };
        u01(&ctx.seeds, StreamKind::Decision, person.raw(), period, salt::MEDICAID_TAKEUP) < rate
    }

    /// A deterministic person-level flag for a direct-care program (veterans, IHS, military).
    pub(crate) fn has_direct_care(&self, ctx: &Ctx, people: &People, person: PersonId, now: Month) -> bool {
        people.age_years(person, now) >= 18 && u01(&ctx.seeds, StreamKind::Population, person.raw(), 0, salt::AFFINITY) < self.p.public_other_direct_share
    }

    // ------------------------------------------------------------------ disability: SSDI timing, SSI

    /// Follow the work-limiting disability state set by the population crate: the month it began starts the SSDI and
    /// Medicare waiting periods, and leaving it ends the entitlement.
    pub(crate) fn track_disability(&mut self, people: &People, person: PersonId, now: Month) {
        let i = person.idx();
        // Children are not entitled to SSDI: the clocks start at 18.
        let limited = people.flags[i].contains(PersonFlags::WORK_LIMITED) && people.age_years(person, now) >= 18;
        match (limited, self.pc.disability_since[i]) {
            (true, None) => self.pc.disability_since[i] = Some(now),
            (false, Some(_)) => self.pc.disability_since[i] = None,
            _ => {}
        }
        if !limited {
            self.pc.disability_long[i] = false;
        }
    }

    /// Supplemental Security Income: a federal cash benefit for the aged and for disabled people (and children) with
    /// little income and few assets. Eligibility is a means test (benefit rate less countable income, a resource
    /// limit); who applies is a stable draw. The cash is recorded as a government transfer. It is not added to the
    /// household's income or assets, which assumes it is spent as it arrives (a simplification), but a recipient
    /// is categorically eligible for Medicaid.
    pub(crate) fn ssi_step(&mut self, ctx: &Ctx, people: &People, person: PersonId, annual: bool) {
        let i = person.idx();
        let now = ctx.month;
        let age = people.age_years(person, now);
        let limited = people.flags[i].contains(PersonFlags::WORK_LIMITED) && age < 65;
        let mut amount = Money::ZERO;
        if self.ssi_on() && (limited || age >= 65) {
            let takeup = if limited { self.p.ssi_takeup_disabled } else { self.p.ssi_takeup_aged };
            if u01(&ctx.seeds, StreamKind::Decision, person.raw(), 0, salt::SSI) < takeup {
                let fbr = self.p.ssi_federal_benefit_monthly * self.cpi_level;
                if age < 18 {
                    if self.fpl_ratio(people, person) <= self.p.ssi_child_fpl {
                        amount = money(fbr);
                    }
                } else if people.assets[i].dollars() <= self.p.ssi_asset_limit {
                    let wage = people.wage_annual[i].dollars().max(0.0) / 12.0;
                    let unearned = (people.income[i].dollars() / 12.0 - wage - self.p.ssi_general_exclusion_monthly * self.cpi_level).max(0.0);
                    let earned = ((wage - self.p.ssi_earned_exclusion_monthly * self.cpi_level) * self.p.ssi_earned_countable_share).max(0.0);
                    amount = money((fbr - unearned - earned).max(0.0));
                }
            }
        }
        self.pc.ssi[i] = amount > Money::ZERO;
        if !annual {
            self.gov.ssi_month += amount;
        }
    }

    /// SSI runs with the federal programs (it does not exist in the no-government scenario).
    pub(crate) fn ssi_on(&self) -> bool {
        !matches!(self.pol.coverage, PublicCoverage::None)
    }

    // ------------------------------------------------------------------ ACA

    /// Expected contribution as a share of income for a household at `ratio` of the poverty level, or `None`
    /// if no premium tax credit is available.
    pub(crate) fn ptc_contribution(&self, ratio: f64) -> Option<f64> {
        if !self.aca_on() || ratio < 1.0 {
            return None;
        }
        let enhanced = self.p.aca_enhanced_subsidies >= 0.5;
        let (xs, ys) = if enhanced { (&self.p.aca_fpl_enh, &self.p.aca_pct_enh) } else { (&self.p.aca_fpl_orig, &self.p.aca_pct_orig) };
        if !enhanced && ratio > xs[xs.len() - 1] {
            return None;
        }
        Some(interp(xs, ys, ratio))
    }

    /// Cost-sharing reduction actuarial-value target (percent) for the household, if any.
    pub(crate) fn csr_target(&self, ratio: f64) -> u8 {
        if !self.aca_on() || ratio < 1.0 {
            return 0;
        }
        if ratio <= 1.5 {
            (self.p.aca_csr_av_150 * 100.0).round() as u8
        } else if ratio <= 2.0 {
            (self.p.aca_csr_av_200 * 100.0).round() as u8
        } else if ratio <= 2.5 {
            (self.p.aca_csr_av_250 * 100.0).round() as u8
        } else {
            0
        }
    }

    // ------------------------------------------------------------------ holdings

    /// The product id of a program.
    pub fn program_product(&self, program: PublicProgram) -> ProductId {
        self.prog_product[crate::program_index(program)]
    }

    /// Give a person (or extend) coverage by `product` through month `through` (exclusive).
    pub(crate) fn grant(&self, people: &mut People, person: PersonId, product: ProductId, role: HolderRole, now: Month, through: Month) {
        let i = person.idx();
        if let Some(h) = people.coverage[i].iter_mut().find(|h| h.product == product && h.holder_role == role && h.paid_through >= now) {
            if through > h.paid_through {
                h.paid_through = through;
            }
            return;
        }
        people.add_holding(person, Holding { product, holder_role: role, start: now, paid_through: through });
    }

    /// End the person's coverage by `product` effective `now` (the person is no longer covered this month).
    pub(crate) fn revoke(&self, people: &mut People, person: PersonId, product: ProductId, now: Month) {
        for h in people.coverage[person.idx()].iter_mut().filter(|h| h.product == product) {
            if h.paid_through > now {
                h.paid_through = now.max(h.start);
            }
        }
    }

    /// Is there a holding of `product` that is current or ran out exactly now (the renewal case)?
    pub(crate) fn renewable(&self, people: &People, person: PersonId, product: ProductId, now: Month) -> bool {
        people.coverage[person.idx()].iter().any(|h| h.product == product && h.start <= now && h.paid_through >= now && h.paid_through > h.start)
    }

    // ------------------------------------------------------------------ monthly program maintenance

    /// Assign Oregon's published review phases using facts available when the case is scheduled.
    /// The household draw is shared. Adult caretakers and their children usually share a phase.
    fn oregon_unwind_wave(&self, people: &People, id: PersonId, now: Month, bridge: bool) -> (u32, u32) {
        let age = people.age_years(id, now);
        let nineteenth_birthday = people.birth_month[id.idx()] + 19 * 12;
        let aged_out = (now.0 as i32 - 37..=now.0 as i32).contains(&nineteenth_birthday);
        if age == 0 || aged_out || bridge || people.flags[id.idx()].contains(PersonFlags::PREGNANT) {
            (5, 5)
        } else if self.medicaid_ltc_eligible(people, id, now) || self.medicare_eligible(people, id, now) {
            (0, 10)
        } else if age < 19 || self.pc.ssi[id.idx()] || people.living_members(people.household[id.idx()])
            .any(|m| people.age_years(m, now) < 19 && crate::family::parent_of(people, id, m)) {
            (0, 5)
        } else {
            (0, 10)
        }
    }

    fn medicaid_review(&mut self, ctx: &Ctx, people: &People, id: PersonId, enrolled: Month, eligible: bool, bridge: bool) -> MedicaidReview {
        let now = ctx.month;
        let household = people.household[id.idx()];
        let residence = people.households.residence(household);
        let unwind = self.medicaid_unwind_start.filter(|&start| enrolled < start && start <= now);
        let mut notice_months = None;
        let first = if let Some(start) = unwind {
            let draw = u01(&ctx.seeds, StreamKind::Decision, household.raw(), start.0, salt::MEDICAID_CHURN + 2);
            let paperwork = self.history.map_or(0, |h| h.procedural_delay(residence, start));
            if let Some((state, adverse)) = self.history.and_then(|h|
                h.unwind_notice_months(residence, start).map(|months| (h.postal(residence), months))) {
                let case = self.pc.unwind_case[id.idx()].filter(|c| c.state == state).unwrap_or_else(|| {
                    let (offset, span) = if state == "OR" { self.oregon_unwind_wave(people, id, now, bridge) } else { (0, 12) };
                    let review = start + offset + (f64::from(span) * draw) as u32;
                    UnwindCase { state, review: review.max(now), notice: None }
                });
                self.pc.unwind_case[id.idx()] = Some(case);
                if now == case.review { notice_months = Some((adverse, paperwork)); }
                case.review
            } else {
                self.pc.unwind_case[id.idx()] = None;
                let delay = if eligible { paperwork } else { 0 };
                start + delay + (12.0 * draw) as u32
            }
        } else if enrolled == Month::ZERO {
            // Dates before the simulation are unknown. Spread the opening stock's first reviews over a year.
            let offset = (12.0 * u01(&ctx.seeds, StreamKind::Decision, household.raw(), 0, salt::MEDICAID_INITIAL_REVIEW)) as u32;
            Month(1 + offset)
        } else {
            enrolled + 12
        };
        MedicaidReview { waiting: unwind.is_some() && now < first, due: now >= first && now.since(first).is_multiple_of(12), notice_months }
    }

    fn magi_income_ratio(&self, people: &People, id: PersonId, now: Month) -> f64 {
        let family = crate::family::resources(people, id, now, true);
        let address = people.households.residence(people.household[id.idx()]);
        let guideline = self.history.filter(|_| !self.medicaid_like_only()).and_then(|h| h.magi_guideline(address, now, family.size))
            .unwrap_or_else(|| self.fpl(family.size));
        family.income.dollars().max(0.0) / guideline
    }

    fn bridge_eligible(&self, people: &People, id: PersonId, now: Month, start: Month) -> bool {
        let address = people.households.residence(people.household[id.idx()]);
        if !self.history.is_some_and(|h| h.bridge_incumbent(address, start, now)) { return false; }
        if !(19..65).contains(&people.age_years(id, now)) || self.pc.ssi[id.idx()] || self.medicare_eligible(people, id, now) {
            return false;
        }
        let ratio = self.magi_income_ratio(people, id, now);
        if ratio <= 1.38 || ratio > 2.0 { return false; }
        people.living_members(people.household[id.idx()]).filter(|&m|
            people.age_years(m, now) < 19 && crate::family::parent_of(people, id, m)).all(|child|
                people.coverage[child.idx()].iter().any(|h| {
                    let p = &self.products[h.product.idx()];
                    let comprehensive = p.program().is_some() || crate::product::exchange_medical(p.kind)
                        || matches!(p.kind, crate::product::ProductKind::Catastrophic | crate::product::ProductKind::MedicareAdvantage);
                    comprehensive && self.renewable(people, child, h.product, now)
                }))
    }

    /// Start a protection only after an eligible determination. Washington also
    /// moved already enrolled young children in its free program onto continuous coverage.
    fn set_waiver_protection(&mut self, people: &People, id: PersonId, now: Month, decision: MedicaidDecision) {
        use crate::medicaid_history::RenewalWaiver;
        let residence = people.households.residence(people.household[id.idx()]);
        let Some(history) = self.history else { return };
        let Some(waiver) = history.renewal_waiver(residence, now) else {
            if decision != MedicaidDecision::NoDetermination
                && history.oregon_waiver_rollout(residence).is_some_and(|july| now < july && now + 3 >= july)
                && (decision == MedicaidDecision::Enrollment || self.medicaid_unwind_start.is_some_and(|start| start <= now))
                && !self.medicaid_ltc_eligible(people, id, now) {
                self.pc.oregon_spring_approval[id.idx()] = Some(now);
            }
            return;
        };
        let age = people.age_years(id, now);
        let through = match waiver {
            RenewalWaiver::Oregon if decision != MedicaidDecision::NoDetermination && !self.medicaid_ltc_eligible(people, id, now) => {
                Self::oregon_waiver_end(people, id, now)
            }
            RenewalWaiver::Washington if age < 6 && self.magi_income_ratio(people, id, now) <= 2.15 =>
                Month((people.birth_month[id.idx()] + 73) as u32),
            _ => return,
        };
        self.pc.waiver_protection[id.idx()] = Some((through, history.postal(residence)));
    }

    fn oregon_waiver_end(people: &People, id: PersonId, approved: Month) -> Month {
        if people.age_years(id, approved) < 6 { Month((people.birth_month[id.idx()] + 73) as u32) }
        else { approved + 24 }
    }

    /// Enroll, renew or drop one person's public coverage for this month. Returns `true` if the person ends
    /// the step with public coverage that pays as primary or secondary.
    pub(crate) fn program_step(&mut self, ctx: &Ctx, people: &mut People, person: PersonId, annual: bool) -> bool {
        let now = ctx.month;
        let i = person.idx();
        let next = now + 1;
        let mut covered = false;
        self.track_disability(people, person, now);
        self.ssi_step(ctx, people, person, annual);
        // Universal programs: automatic enrollment of every resident while the program runs.
        for (prog, on) in [
            (PublicProgram::SinglePayer, matches!(self.pol.coverage, PublicCoverage::SinglePayer)),
            (
                PublicProgram::UniversalBasic,
                matches!(self.pol.coverage, PublicCoverage::UniversalBasic)
                    || matches!(self.pol.coverage, PublicCoverage::MandateSubsidy) && self.no_basic_plan.get(self.region_of(people, person)).copied().unwrap_or(false),
            ),
            (PublicProgram::UniversalCatastrophic, matches!(self.pol.coverage, PublicCoverage::UniversalCatastrophic { .. })),
        ] {
            let pid = self.program_product(prog);
            if on {
                self.grant(people, person, pid, HolderRole::Primary, now, next);
                covered = true;
            } else if self.renewable(people, person, pid, now) {
                self.revoke(people, person, pid, now);
            }
        }
        // Medicare.
        let mcp = self.program_product(PublicProgram::Medicare);
        let entitled = self.medicare_eligible(people, person, now);
        if entitled {
            self.grant(people, person, mcp, HolderRole::Primary, now, next);
            covered = true;
        } else if self.renewable(people, person, mcp, now) {
            self.revoke(people, person, mcp, now);
        }
        self.renew_senior_holdings(people, person, now, entitled);
        // Medicaid: renewal needs an income check; new enrollment needs eligibility, take-up and no private primary coverage.
        let mdp = self.program_product(PublicProgram::Medicaid);
        // The disability pathways of Medicaid apply on top of other coverage (Medicaid wraps Medicare and private plans).
        let limited_u65 = people.flags[i].contains(PersonFlags::WORK_LIMITED) && people.age_years(person, now) < 65;
        let enrollment_start = people.coverage[i].iter().filter(|h| h.product == mdp && h.start <= now
            && h.paid_through >= now && h.paid_through > h.start).map(|h| h.start).max();
        if let Some(start) = enrollment_start.filter(|_| self.medicaid_on()) {
            let basis = self.medicaid_basis(people, person, now);
            let bridge = basis.is_none() && self.bridge_eligible(people, person, now, start);
            let eligible_now = basis.is_some() || bridge;
            let review = self.medicaid_review(ctx, people, person, start, eligible_now, bridge);
            let magi_annual = self.pol.benefits.medicaid_magi_annual_renewal && (bridge || matches!(basis, Some(MedicaidBasis::Income | MedicaidBasis::CountyDemonstration)));
            let residence = people.households.residence(people.household[i]);
            if let Some(approved) = self.pc.oregon_spring_approval[i] {
                let rollout = self.history.and_then(|h| h.oregon_waiver_rollout(residence));
                if rollout == Some(now) && eligible_now && !self.medicaid_ltc_eligible(people, person, now) {
                    self.pc.waiver_protection[i] = Some((Self::oregon_waiver_end(people, person, approved), "OR"));
                }
                if rollout.is_none_or(|july| now >= july) { self.pc.oregon_spring_approval[i] = None; }
            }
            let protection = self.pc.waiver_protection[i].filter(|(_, postal)|
                self.history.is_some_and(|h| h.postal(residence) == *postal));
            let waiver_protected = protection.is_some_and(|(end, _)| now < end);
            let annual_review_due = protection.map_or(review.due, |(end, _)| now >= end);
            if protection.is_some_and(|(end, _)| now >= end) { self.pc.waiver_protection[i] = None; }
            let monthly_loss = self.p.medicaid_procedural_loss_monthly;
            let procedural = start < now && (!magi_annual || annual_review_due) && {
                let probability = if magi_annual { 1.0 - (1.0 - monthly_loss).powi(12) } else { monthly_loss };
                u01(&ctx.seeds, StreamKind::Decision, person.raw(), now.0, salt::MEDICAID_CHURN) < probability
            };
            // Continuous eligibility for children also protects against changes in income between reviews.
            let child_review_due = if self.pol.benefits.medicaid_magi_annual_renewal { annual_review_due }
                else { now.since(start).is_multiple_of(12) };
            let continuous = people.age_years(person, now) < 19 && !child_review_due
                && u01(&ctx.seeds, StreamKind::Decision, people.household[i].raw(), 0, salt::MEDICAID_CHURN + 1) < self.p.medicaid_child_continuous_share;
            if people.flags[i].contains(PersonFlags::PREGNANT) {
                self.pc.medicaid_pregnant_month[i] = Some(now);
            }
            let maternity_protected = self.pc.medicaid_pregnant_month[i].is_some_and(|last| {
                let months = self.history.map_or(2, |h| h.limits(people.households.residence(people.household[i]), now).0.postpartum_months);
                now.since(last) <= months
            });
            // A Washington child already in free coverage can enter the new certification
            // period during implementation even when the annual review falls later.
            if self.history.and_then(|h| h.renewal_waiver(residence, now)) == Some(crate::medicaid_history::RenewalWaiver::Washington)
                && !waiver_protected && eligible_now {
                self.set_waiver_protection(people, person, now, MedicaidDecision::NoDetermination);
            }
            let protected = self.pc.waiver_protection[i].is_some_and(|(end, state)| now < end
                && self.history.is_some_and(|h| h.postal(residence) == state));
            let exempt = self.pol.benefits.medicaid_continuous_enrollment || maternity_protected || protected;
            let mut renewed = eligible_now && !procedural;
            let mut retain = review.waiting || continuous || renewed;
            if let Some(case) = &mut self.pc.unwind_case[i] {
                if exempt {
                    case.notice = None;
                } else if let Some((adverse, paperwork)) = review.notice_months {
                    case.notice = if !eligible_now { Some(RenewalNotice::Ineligible(now + adverse)) }
                        else if procedural { Some(RenewalNotice::Paperwork(now + paperwork)) } else { None };
                }
                match case.notice {
                    Some(RenewalNotice::Ineligible(_)) if eligible_now => {
                        case.notice = None;
                        renewed = true;
                        retain = true;
                        self.set_waiver_protection(people, person, now, MedicaidDecision::Renewal);
                    }
                    Some(RenewalNotice::Ineligible(end) | RenewalNotice::Paperwork(end)) => {
                        retain = now < end;
                        renewed = false;
                    }
                    None => {}
                }
            }
            if exempt || retain {
                if !protected && renewed && annual_review_due && !review.waiting {
                    self.set_waiver_protection(people, person, now, MedicaidDecision::Renewal);
                }
                self.grant(people, person, mdp, HolderRole::Primary, now, next);
                covered = true;
            } else {
                self.revoke(people, person, mdp, now);
            }
        } else if self.medicaid_on() {
            // Medicare supplements do not count as other coverage: Medicaid is their wraparound.
            // Redetermination precedes premium collection. Include last month's renewable
            // primary plan, including when the premium belongs to the household's policyholder.
            let holder = match self.pc.source[i] { Source::Dependent(h) => h, _ => person };
            let has_private = people.is_alive(holder) && self.pc.prem[holder.idx()].product.is_some_and(|pid| {
                let p = &self.products[pid.idx()];
                p.active && crate::product::pays_bills(p.kind)
                    && !matches!(p.kind, crate::product::ProductKind::Wraparound | crate::product::ProductKind::Sharing | crate::product::ProductKind::RetireeSupplement)
                    && self.renewable(people, person, pid, now)
            });
            // Nursing-home route: a person with long-term-care needs who has spent down enrolls without the usual prior-coverage test.
            if self.medicaid_ltc_eligible(people, person, now) && u01(&ctx.seeds, StreamKind::Decision, person.raw(), now.0, salt::LTC_TAKEUP) < self.p.seniors_ltc_takeup {
                self.grant(people, person, mdp, HolderRole::Primary, now, next);
                covered = true;
            } else if !has_private || limited_u65 {
                let eligible = self.medicaid_eligible(people, person, now);
                let prior_covered = self.pc.uninsured_months[i] > 0 || annual || limited_u65;
                if eligible && prior_covered {
                    // SSI recipients are enrolled by the Social Security Administration's data match in most states.
                    // Participation is a share of eligible residents, not a fresh
                    // chance at every monthly visit. Applications can complete in any
                    // month. January's annual and monthly passes share the same draw.
                    let participates = self.medicaid_takes_up(ctx, people, person, 0);
                    let completes = now == Month::ZERO || u01(&ctx.seeds, StreamKind::Decision, person.raw(),
                        now.0, salt::MEDICAID_REENROLL) < self.p.medicaid_reenroll_monthly;
                    let draw = self.pc.ssi[i] || (participates && completes);
                    if draw {
                        self.grant(people, person, mdp, HolderRole::Primary, now, next);
                        covered = true;
                    }
                }
            }
        } else if self.renewable(people, person, mdp, now) {
            self.revoke(people, person, mdp, now);
        }
        if enrollment_start.is_none() {
            self.pc.unwind_case[i] = None;
            self.pc.oregon_spring_approval[i] = None;
            self.pc.waiver_protection[i] = None;
            if people.active_holdings(person, now).any(|h| h.product == mdp) {
                self.set_waiver_protection(people, person, now, MedicaidDecision::Enrollment);
            }
        }
        // Involuntary loss of Medicaid or CHIP opens an individual enrollment window.
        // People keeping full coverage do not need to shop. A window never guarantees enrollment.
        if enrollment_start.is_some() && self.aca_on() && !people.active_holdings(person, now).any(|h| h.product == mdp) {
            self.pc.sep_until[i] = self.pc.sep_until[i].max(now + 2);
        }
        // Direct-care programs.
        if people.flags[i].contains(PersonFlags::PREGNANT) && people.active_holdings(person, now).any(|h| h.product == mdp) {
            self.pc.medicaid_pregnant_month[i] = Some(now);
        }
        let odp = self.program_product(PublicProgram::OtherDirect);
        if self.has_direct_care(ctx, people, person, now) {
            self.grant(people, person, odp, HolderRole::Primary, now, next);
            covered = true;
        }
        // Backstop account.
        let bsp = self.program_product(PublicProgram::Backstop);
        if self.renewable(people, person, bsp, now) && !self.program_active(PublicProgram::Backstop) {
            self.revoke(people, person, bsp, now);
        } else if self.program_active(PublicProgram::Backstop)
            && self.backstop_funded.get(i).copied().unwrap_or(false)
            && self.pc.status_acct[i].0 > 0
        {
            self.grant(people, person, bsp, HolderRole::Primary, now, next);
            covered = true;
        }
        if covered {
            self.pc.source[i] = match self.pc.source[i] {
                Source::None => Source::Public,
                s => s,
            };
        }
        covered
    }

    /// Fund backstop accounts for children born with a congenital condition. Returns how many were funded.
    pub(crate) fn fund_backstop(&mut self, ctx: &mut Ctx, people: &People) -> usize {
        if !self.program_active(PublicProgram::Backstop) {
            return 0;
        }
        if self.backstop_funded.len() < people.len() {
            self.backstop_funded.resize(people.len(), false);
        }
        let deposit = money(self.p.public_backstop_deposit * self.cpi_level);
        let mut n = 0;
        for id in people.alive_ids() {
            let i = id.idx();
            if self.backstop_funded[i] || !people.flags[i].contains(PersonFlags::CONGENITAL) || people.age_years(id, ctx.month) >= 18 {
                continue;
            }
            self.backstop_funded[i] = true;
            self.pc.status_acct[i] += deposit;
            self.gov.deposit_month += deposit;
            ctx.sink.life_event(id, ctx.month, hs_core::metrics::LifeEventKind::CoverageChange, "backstop account funded at birth", Some(deposit));
            n += 1;
        }
        n
    }

    // ------------------------------------------------------------------ state budget squeeze

    /// Update the state-budget squeeze from the macro regime: states must balance budgets, so recessions cut
    /// optional eligibility and provider rates, partly offset by federal aid.
    pub(crate) fn update_squeeze(&mut self, ctx: &Ctx) {
        let raw = match ctx.macro_state().regime {
            Regime::Expansion => 0.0,
            Regime::Recession => self.p.medicaid_squeeze_recession,
            Regime::Crisis => self.p.medicaid_squeeze_crisis,
            Regime::Recovery => 0.5 * self.p.medicaid_squeeze_recession,
        };
        let target = raw * (1.0 - self.p.medicaid_federal_backstop);
        // Budgets adjust gradually, faster on the way down than back up.
        let speed = if target > self.squeeze { 0.25 } else { 0.08 };
        self.squeeze += (target - self.squeeze) * speed;
    }

    /// Region of a person as a checked index.
    pub(crate) fn region_of(&self, people: &People, person: PersonId) -> usize {
        people.region[person.idx()].idx().min(self.n_regions - 1)
    }

}

fn hs_core_age(a: &f64) -> u32 {
    *a as u32
}
