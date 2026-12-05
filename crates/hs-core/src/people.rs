//! Columnar (struct-of-arrays) population store.
//!
//! [`People`] keeps one `Vec` per attribute, all indexed by [`PersonId`]
//! (`people.income[pid.idx()]`). Columns are public so hot loops can borrow
//! several columns at once (and split them for rayon); use the methods for
//! anything that must keep columns consistent ([`People::add_person`],
//! [`People::mark_dead`], [`People::add_holding`]).
//!
//! Persons are never removed: the dead keep their slot with `alive = false`
//! so that ids stay stable and results can refer to them.

use crate::ids::{EmployerId, HouseholdId, PersonId, ProductId, RegionId};
use crate::units::{AgeMonths, Money, Month};
use serde::{Deserialize, Serialize};
use smallvec::SmallVec;

/// Biological sex used by mortality, pregnancy and screening logic.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Sex {
    /// Female.
    Female,
    /// Male.
    Male,
}

/// Labour-market state of a person.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EmploymentStatus {
    /// Working for `employer`.
    Employed {
        /// The employer.
        employer: EmployerId,
    },
    /// Looking for work.
    Unemployed,
    /// Neither working nor looking (caregiving, disability, discouraged).
    NotInLaborForce,
    /// Retired.
    Retired,
    /// Full-time student (adult).
    Student,
    /// Child; not part of the labour force.
    Child,
}

impl EmploymentStatus {
    /// The employer if employed.
    #[inline]
    pub const fn employer(self) -> Option<EmployerId> {
        match self {
            EmploymentStatus::Employed { employer } => Some(employer),
            _ => None,
        }
    }
    /// `true` if employed.
    #[inline]
    pub const fn is_employed(self) -> bool {
        matches!(self, EmploymentStatus::Employed { .. })
    }
}

/// Whether a person holds a product as the primary policyholder or on someone
/// else's policy.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HolderRole {
    /// The policyholder (or the person the public program enrolled directly).
    Primary,
    /// Covered through someone else's policy (spouse, child).
    Dependent,
}

/// One coverage relationship between a person and a product.
///
/// The person is covered in months `start <= m < paid_through`. A holding
/// whose `paid_through` has passed is lapsed; the market crate may remove it
/// ([`People::prune_expired`]) or keep it for history.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Holding {
    /// The product (private, employer or public).
    pub product: ProductId,
    /// Primary or dependent.
    pub holder_role: HolderRole,
    /// First covered month.
    pub start: Month,
    /// First month **not** covered (premium paid for months before this).
    pub paid_through: Month,
}

impl Holding {
    /// `true` if the holding covers month `now`.
    #[inline]
    pub fn covers(&self, now: Month) -> bool {
        self.start <= now && now < self.paid_through
    }
}

/// Bit set of baseline facts about a person used for "left behind" analysis.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PersonFlags(pub u8);

impl PersonFlags {
    /// Born with a congenital condition (set by the health crate at birth or synthesis).
    pub const CONGENITAL: PersonFlags = PersonFlags(1);
    /// Had a serious chronic or acute condition at simulation start (set by the health crate).
    pub const SICK_AT_START: PersonFlags = PersonFlags(2);
    /// Has held any coverage at any time (set automatically by [`People::add_holding`]).
    pub const EVER_INSURED: PersonFlags = PersonFlags(4);
    /// Was already alive at simulation start (as opposed to born during the run).
    pub const IN_BASELINE_POPULATION: PersonFlags = PersonFlags(8);
    /// In the work-limiting disability state (SSA-level disability for adults, SSI-qualifying disability for
    /// children), set and cleared monthly by the population crate. Health reads it for chronic burden and care use,
    /// coverage for Medicare, SSI and Medicaid disability eligibility.
    pub const WORK_LIMITED: PersonFlags = PersonFlags(16);

    /// Current pregnancy recorded by the health model.
    pub const PREGNANT: PersonFlags = PersonFlags(32);

    /// No flags.
    pub const NONE: PersonFlags = PersonFlags(0);

    /// Occupied institutional group quarters in the pre-origin Census roster.
    pub const OPENING_INSTITUTION: PersonFlags = PersonFlags(64);
    /// Occupied noninstitutional group quarters in the pre-origin Census roster.
    pub const OPENING_OTHER_GROUP_QUARTERS: PersonFlags = PersonFlags(128);

    /// `true` if every bit of `other` is set.
    #[inline]
    pub const fn contains(self, other: PersonFlags) -> bool {
        self.0 & other.0 == other.0
    }
    /// Set the bits of `other`.
    #[inline]
    pub fn insert(&mut self, other: PersonFlags) {
        self.0 |= other.0;
    }
    /// Clear the bits of `other`.
    #[inline]
    pub fn remove(&mut self, other: PersonFlags) {
        self.0 &= !other.0;
    }
    /// Union of two flag sets.
    #[inline]
    pub const fn union(self, other: PersonFlags) -> PersonFlags {
        PersonFlags(self.0 | other.0)
    }
}

/// Why a worker who was offered employer coverage did not enroll.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeclineReason {
    /// The worker's share of the premium was too high.
    TooExpensive,
    /// Has other coverage (spouse's plan, public program).
    OtherCoverage,
    /// Did not think coverage was needed (healthy, risk-tolerant).
    NotNeeded,
    /// Still inside the employer's waiting period.
    WaitingPeriod,
    /// Inertia or lack of understanding: never completed enrollment.
    NotEnrolled,
}

/// A worker's relationship to employer-sponsored insurance (ESI) this year.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum EsiStatus {
    /// The worker is not offered ESI (no employer plan, or ineligible).
    NotOffered,
    /// Offered and declined.
    Declined {
        /// Why.
        reason: DeclineReason,
    },
    /// Enrolled in employee-only coverage.
    EnrolledSelf,
    /// Enrolled with dependents (family coverage).
    EnrolledFamily,
    /// Not the policyholder: covered through another person's ESI.
    CoveredAsDependent {
        /// The policyholder.
        via: PersonId,
    },
}

/// Job details of a worker, used when adding a person.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct JobInfo {
    /// Annual wage from the main job (cents); `income` also includes other sources.
    pub wage_annual: Money,
    /// Usual weekly hours (0 if not working).
    pub hours_per_week: u8,
    /// Months at the current employer.
    pub tenure_months: u32,
    /// Occupation class (0 = none); the population crate defines the coding.
    pub occupation_class: u8,
    /// Covered by a union contract.
    pub union_member: bool,
    /// Marginal income + payroll tax rate (`0..=1`), which prices the employer tax exclusion.
    pub marginal_tax_rate: f32,
}

impl Default for JobInfo {
    fn default() -> Self {
        JobInfo {
            wage_annual: Money::ZERO,
            hours_per_week: 0,
            tenure_months: 0,
            occupation_class: 0,
            union_member: false,
            marginal_tax_rate: 0.0,
        }
    }
}

/// Behavioural traits (fixed per person; used by every decider).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Traits {
    /// CRRA-style coefficient of relative risk aversion, `>= 0` (typical 1 to 4).
    pub risk_aversion: f32,
    /// Quasi-hyperbolic present bias beta in `(0, 1]`; 1 means none.
    pub present_bias: f32,
    /// Health literacy / ability to compare plans and navigate care, `0..=1`.
    pub health_literacy: f32,
    /// Inertia: probability-like tendency to keep the current choice, `0..=1`.
    pub inertia: f32,
    /// Social network size: expected number of acquaintances who might donate, `>= 0`.
    /// Drives crowdfunding success.
    pub network_size: f32,
    /// Trust in medicine / care-seeking propensity, `0..=1`; scales the
    /// chance of seeking care for a given symptom burden.
    pub care_seeking: f32,
}

impl Default for Traits {
    fn default() -> Self {
        Traits {
            risk_aversion: 2.0,
            present_bias: 1.0,
            health_literacy: 0.5,
            inertia: 0.5,
            network_size: 50.0,
            care_seeking: 0.5,
        }
    }
}

/// Sentinel for "no health-crate slot assigned".
pub const NO_SLOT: u32 = u32::MAX;

/// Everything needed to add a person. Build with struct-update syntax from
/// [`NewPerson::new`].
#[derive(Clone, Debug)]
pub struct NewPerson {
    /// Birth month relative to simulation start; **negative for people born
    /// before the start** (e.g. `-12 * 40` for a 40-year-old at month 0).
    pub birth_month: i32,
    /// Sex.
    pub sex: Sex,
    /// Region.
    pub region: RegionId,
    /// Existing household to join; `None` creates a new single-person household headed by this person.
    pub household: Option<HouseholdId>,
    /// Annual income.
    pub income: Money,
    /// Employment status.
    pub employment: EmploymentStatus,
    /// Net liquid assets.
    pub assets: Money,
    /// Unsecured (credit card, personal loan) debt.
    pub debt_unsecured: Money,
    /// Medical debt.
    pub debt_medical: Money,
    /// Behavioural traits.
    pub traits: Traits,
    /// Flags (e.g. [`PersonFlags::CONGENITAL`]).
    pub flags: PersonFlags,
    /// Job details (default: none).
    pub job: JobInfo,
}

impl NewPerson {
    /// A person with neutral defaults: no income, no assets, child employment status.
    pub fn new(birth_month: i32, sex: Sex, region: RegionId) -> Self {
        NewPerson {
            birth_month,
            sex,
            region,
            household: None,
            income: Money::ZERO,
            employment: EmploymentStatus::Child,
            assets: Money::ZERO,
            debt_unsecured: Money::ZERO,
            debt_medical: Money::ZERO,
            traits: Traits::default(),
            flags: PersonFlags::NONE,
            job: JobInfo::default(),
        }
    }
}

/// Households: who lives together and shares money and coverage.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Households {
    /// Members of each household (including dead ones; filter with `People::alive`).
    pub members: Vec<SmallVec<[PersonId; 4]>>,
    /// Head of each household (the policyholder by default). Reassigned to the
    /// oldest living member when the head dies; remains the last head if nobody is left.
    pub head: Vec<PersonId>,
    /// New households formed locally inherit the geographic draw of their prior address.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    residence_origins: std::collections::BTreeMap<HouseholdId, HouseholdId>,
}

impl Households {
    /// Key for assigning geographic attributes, independent of household composition.
    pub fn residence(&self, home: HouseholdId) -> HouseholdId {
        self.residence_origins.get(&home).copied().unwrap_or(home)
    }

    /// Number of households ever created.
    pub fn len(&self) -> usize {
        self.members.len()
    }
    /// `true` if none created.
    pub fn is_empty(&self) -> bool {
        self.members.is_empty()
    }
    /// All household ids.
    pub fn ids(&self) -> impl Iterator<Item = HouseholdId> + use<> {
        (0..self.members.len() as u32).map(HouseholdId)
    }
}

/// The columnar population store. See the module docs.
///
/// All `Vec` columns have identical length ([`len`](People::len)).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct People {
    // ---- demographics -------------------------------------------------
    /// Birth month relative to simulation start (negative = before start). Age is derived.
    pub birth_month: Vec<i32>,
    /// Sex.
    pub sex: Vec<Sex>,
    /// Region.
    pub region: Vec<RegionId>,
    /// Household.
    pub household: Vec<HouseholdId>,
    /// Known parent-child relationships persist when addresses change.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    children: std::collections::BTreeMap<PersonId, SmallVec<[PersonId; 3]>>,
    /// Other reported relatives of the address reference person, used for Census family income.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    other_relatives: std::collections::BTreeMap<PersonId, SmallVec<[PersonId; 2]>>,
    /// Resident partnership is distinct from marriage. A missing column denotes an older
    /// population without filing-family information. Values are spouse IDs or u32::MAX.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    spouses: Option<Vec<u32>>,
    /// Alive flag. Write only through [`People::mark_dead`].
    pub alive: Vec<bool>,
    /// Month of death, if dead. Write only through [`People::mark_dead`].
    pub death_month: Vec<Option<Month>>,

    // ---- economics ------------------------------------------------------
    /// Annual income (individual, gross, cents).
    pub income: Vec<Money>,
    /// Labour-market status.
    pub employment: Vec<EmploymentStatus>,
    /// Net liquid assets (may be zero; debts are tracked separately).
    pub assets: Vec<Money>,
    /// Unsecured non-medical debt outstanding.
    pub debt_unsecured: Vec<Money>,
    /// Medical debt outstanding (bills not yet paid, in collection or on payment plans).
    pub debt_medical: Vec<Money>,
    /// Month of the most recent bankruptcy filing.
    pub last_bankruptcy: Vec<Option<Month>>,
    /// Health tax levied on the person last month (cents), a deduction from take-home pay that the life course
    /// applies before saving. Written by the coverage crate; zero outside it.
    pub health_tax: Vec<Money>,

    // ---- job and employer-sponsored insurance (ESI) -----------------------
    /// Annual wage from the main job (cents), distinct from total `income`.
    pub wage_annual: Vec<Money>,
    /// Usual weekly hours.
    pub hours_per_week: Vec<u8>,
    /// Months at the current employer.
    pub job_tenure_months: Vec<u32>,
    /// Occupation class (population crate defines the coding).
    pub occupation_class: Vec<u8>,
    /// Covered by a union contract.
    pub union_member: Vec<bool>,
    /// Offered ESI this year.
    pub offered_esi: Vec<bool>,
    /// ESI offer and take-up state this year.
    pub esi_takeup: Vec<EsiStatus>,
    /// If the person is on COBRA continuation coverage: the first month it no longer applies.
    pub cobra_until: Vec<Option<Month>>,
    /// Months the worker has stayed in a job mainly for its coverage (a counter the
    /// market crate increments and resets: "job lock").
    pub job_lock_months: Vec<u16>,
    /// Marginal tax rate, `0..=1`.
    pub marginal_tax_rate: Vec<f32>,

    // ---- behaviour (see `Traits`) --------------------------------------
    /// Coefficient of relative risk aversion.
    pub risk_aversion: Vec<f32>,
    /// Present bias beta in (0, 1].
    pub present_bias: Vec<f32>,
    /// Health literacy 0..=1.
    pub health_literacy: Vec<f32>,
    /// Inertia 0..=1.
    pub inertia: Vec<f32>,
    /// Social network size (expected potential donors).
    pub network_size: Vec<f32>,
    /// Care-seeking propensity / trust in medicine 0..=1.
    pub care_seeking: Vec<f32>,

    // ---- health summary (written by the health crate) --------------------
    /// Expected annual medical spending relative to the population mean
    /// (1.0 = average). What a risk-rating insurer could observe.
    pub risk_score: Vec<f32>,
    /// Risk decile `1..=10` (10 = highest expected cost), derived from `risk_score`.
    pub risk_class: Vec<u8>,
    /// Disability level `0.0` (none) to `1.0` (maximal), a disability weight.
    pub disability: Vec<f32>,
    /// Opaque index into the health crate's own detailed per-person state
    /// ([`NO_SLOT`] if none). Core never interprets it.
    pub health_slot: Vec<u32>,

    // ---- baseline snapshot and flags -----------------------------------
    /// Risk class at the time of [`People::snapshot_baseline`] (0 = not taken).
    pub baseline_risk_class: Vec<u8>,
    /// Income quintile `1..=5` at snapshot among living people (0 = not taken).
    pub baseline_income_quintile: Vec<u8>,
    /// Baseline facts and "ever insured" flag.
    pub flags: Vec<PersonFlags>,

    // ---- coverage ---------------------------------------------------------
    /// Coverage holdings per person (usually 0 to 3).
    pub coverage: Vec<SmallVec<[Holding; 3]>>,

    /// Household table.
    pub households: Households,

    /// Products that are not health insurance (sharing ministries, cash-indemnity riders), by product index: a
    /// person holding only these is uninsured as the Census surveys count it. Set by the coverage crate; not a
    /// per-person column.
    #[serde(default)]
    pub non_insurance: Vec<bool>,
}

impl People {
    /// Record a known parent without inferring kinship from a shared address.
    pub fn link_parent(&mut self, parent: PersonId, child: PersonId) {
        assert!(parent != child && parent.idx() < self.len() && child.idx() < self.len());
        let children = self.children.entry(parent).or_default();
        if !children.contains(&child) { children.push(child); }
    }

    /// Known children at any address. The caller determines the relevant age and vital status.
    pub fn children_of(&self, parent: PersonId) -> &[PersonId] {
        self.children.get(&parent).map_or(&[], SmallVec::as_slice)
    }

    /// Record a reported kinship with no identified parent-child or spousal role.
    pub fn link_relative(&mut self, reference: PersonId, relative: PersonId) {
        let relatives = self.other_relatives.entry(reference).or_default();
        if !relatives.contains(&relative) { relatives.push(relative); }
    }

    /// Whether two people have a directly recorded family tie. Survey-specific definitions
    /// can follow chains of these ties at the same address.
    pub fn related(&self, a: PersonId, b: PersonId) -> bool {
        let other = |p, q| self.other_relatives.get(&p).is_some_and(|relatives| relatives.contains(&q));
        self.resident_spouse(a) == Some(b) || self.children_of(a).contains(&b)
            || self.children_of(b).contains(&a) || other(a, b) || other(b, a)
    }

    /// Enable explicit family composition for a population with recorded relationships.
    pub fn enable_family_roster(&mut self) {
        let n = self.len();
        self.spouses.get_or_insert_with(|| vec![u32::MAX; n]);
    }

    /// Whether the population distinguishes unrelated residents from members of a family.
    pub fn has_family_roster(&self) -> bool { self.spouses.is_some() }

    /// Spouse at this address. Adult cohabitants with unknown marriage status are separate filers.
    pub fn resident_spouse(&self, person: PersonId) -> Option<PersonId> {
        let spouse = *self.spouses.as_ref()?.get(person.idx())?;
        if spouse == u32::MAX { return None; }
        let spouse = PersonId(spouse);
        (self.is_alive(spouse) && self.household[person.idx()] == self.household[spouse.idx()]).then_some(spouse)
    }

    /// Update reciprocal marriage links in a population with an explicit roster.
    pub fn marry(&mut self, a: PersonId, b: PersonId) {
        assert_ne!(a, b);
        if let Some(spouses) = &mut self.spouses {
            assert_eq!(spouses[a.idx()], u32::MAX);
            assert_eq!(spouses[b.idx()], u32::MAX);
            spouses[a.idx()] = b.0;
            spouses[b.idx()] = a.0;
        }
    }

    /// Dissolve a recorded marriage, including one ending in widowhood.
    pub fn end_marriage(&mut self, person: PersonId) {
        if let Some(spouses) = &mut self.spouses {
            let other = spouses[person.idx()];
            if other != u32::MAX {
                spouses[other as usize] = u32::MAX;
                spouses[person.idx()] = u32::MAX;
            }
        }
    }

    /// An empty store.
    pub fn new() -> Self {
        Self::default()
    }

    /// An empty store with room for `n` people.
    pub fn with_capacity(n: usize) -> Self {
        let mut p = People::default();
        macro_rules! reserve {
            ($($c:ident),*) => { $( p.$c.reserve(n); )* };
        }
        reserve!(
            birth_month, sex, region, household, alive, death_month, income, employment, assets,
            wage_annual, hours_per_week, job_tenure_months, occupation_class, union_member, offered_esi,
            esi_takeup, cobra_until, job_lock_months, marginal_tax_rate,
            debt_unsecured, debt_medical, last_bankruptcy, health_tax, risk_aversion, present_bias, health_literacy,
            inertia, network_size, care_seeking, risk_score, risk_class, disability, health_slot,
            baseline_risk_class, baseline_income_quintile, flags, coverage
        );
        p.households.members.reserve(n / 2);
        p.households.head.reserve(n / 2);
        p
    }

    /// Number of people ever added (alive and dead). Also the next [`PersonId`].
    #[inline]
    pub fn len(&self) -> usize {
        self.birth_month.len()
    }

    /// `true` if nobody was ever added.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.birth_month.is_empty()
    }

    /// Number of people currently alive (O(n)).
    pub fn alive_count(&self) -> usize {
        self.alive.iter().filter(|a| **a).count()
    }

    /// All ids, alive or dead.
    pub fn ids(&self) -> impl Iterator<Item = PersonId> + use<> {
        (0..self.len() as u32).map(PersonId)
    }

    /// Ids of living people, in id order.
    pub fn alive_ids(&self) -> impl Iterator<Item = PersonId> + '_ {
        self.alive.iter().enumerate().filter(|(_, a)| **a).map(|(i, _)| PersonId(i as u32))
    }

    /// Living ids as a `Vec` (convenient for rayon: `ids.par_iter()`).
    pub fn alive_id_vec(&self) -> Vec<PersonId> {
        self.alive_ids().collect()
    }

    /// Add a person (initial synthesis or a birth) and return the new id.
    /// If `np.household` is `None` a new household headed by the person is created.
    /// The person starts alive, with no coverage, `risk_class = 5`,
    /// `risk_score = 1.0`, no disability, [`NO_SLOT`], and `EVER_INSURED` unset.
    pub fn add_person(&mut self, np: NewPerson) -> PersonId {
        let id = PersonId::from_idx(self.len());
        let hh = match np.household {
            Some(h) => {
                assert!(h.idx() < self.households.len(), "add_person: unknown household {h}");
                self.households.members[h.idx()].push(id);
                h
            }
            None => {
                let h = HouseholdId::from_idx(self.households.len());
                self.households.members.push(SmallVec::from_elem(id, 1));
                self.households.head.push(id);
                h
            }
        };
        self.birth_month.push(np.birth_month);
        self.sex.push(np.sex);
        self.region.push(np.region);
        self.household.push(hh);
        if let Some(spouses) = &mut self.spouses { spouses.push(u32::MAX); }
        self.alive.push(true);
        self.death_month.push(None);
        self.income.push(np.income);
        self.employment.push(np.employment);
        self.assets.push(np.assets);
        self.debt_unsecured.push(np.debt_unsecured);
        self.debt_medical.push(np.debt_medical);
        self.last_bankruptcy.push(None);
        self.health_tax.push(Money::ZERO);
        self.wage_annual.push(np.job.wage_annual);
        self.hours_per_week.push(np.job.hours_per_week);
        self.job_tenure_months.push(np.job.tenure_months);
        self.occupation_class.push(np.job.occupation_class);
        self.union_member.push(np.job.union_member);
        self.offered_esi.push(false);
        self.esi_takeup.push(EsiStatus::NotOffered);
        self.cobra_until.push(None);
        self.job_lock_months.push(0);
        self.marginal_tax_rate.push(np.job.marginal_tax_rate);
        self.risk_aversion.push(np.traits.risk_aversion);
        self.present_bias.push(np.traits.present_bias);
        self.health_literacy.push(np.traits.health_literacy);
        self.inertia.push(np.traits.inertia);
        self.network_size.push(np.traits.network_size);
        self.care_seeking.push(np.traits.care_seeking);
        self.risk_score.push(1.0);
        self.risk_class.push(5);
        self.disability.push(0.0);
        self.health_slot.push(crate::people::NO_SLOT);
        self.baseline_risk_class.push(0);
        self.baseline_income_quintile.push(0);
        self.flags.push(np.flags);
        self.coverage.push(SmallVec::new());
        id
    }

    /// Mark a person dead in `month`. Idempotent (the first death month wins).
    /// If they headed their household, the oldest living member becomes head.
    pub fn mark_dead(&mut self, id: PersonId, month: Month) {
        let i = id.idx();
        if !self.alive[i] {
            return;
        }
        self.end_marriage(id);
        self.alive[i] = false;
        self.death_month[i] = Some(month);
        self.coverage[i].clear();
        let h = self.household[i].idx();
        if self.households.head[h] == id {
            let successor = self.households.members[h]
                .iter()
                .copied()
                .filter(|m| self.alive[m.idx()])
                .min_by_key(|m| (self.birth_month[m.idx()], m.0));
            if let Some(s) = successor {
                self.households.head[h] = s;
            }
        }
    }

    /// Age in months at `now` (zero if `now` precedes birth).
    #[inline]
    pub fn age_months(&self, id: PersonId, now: Month) -> AgeMonths {
        let a = now.0 as i64 - self.birth_month[id.idx()] as i64;
        AgeMonths(a.max(0) as u32)
    }

    /// Completed years of age at `now`.
    #[inline]
    pub fn age_years(&self, id: PersonId, now: Month) -> u32 {
        self.age_months(id, now).years()
    }

    /// `true` if alive.
    #[inline]
    pub fn is_alive(&self, id: PersonId) -> bool {
        self.alive[id.idx()]
    }

    /// Current employer, if employed.
    #[inline]
    pub fn employer(&self, id: PersonId) -> Option<EmployerId> {
        self.employment[id.idx()].employer()
    }

    /// Add a coverage holding and set `EVER_INSURED`.
    pub fn add_holding(&mut self, id: PersonId, holding: Holding) {
        self.coverage[id.idx()].push(holding);
        self.flags[id.idx()].insert(PersonFlags::EVER_INSURED);
    }

    /// Holdings that cover month `now`.
    pub fn active_holdings(&self, id: PersonId, now: Month) -> impl Iterator<Item = &Holding> + '_ {
        self.coverage[id.idx()].iter().filter(move |h| h.covers(now))
    }

    /// `true` if any holding covers `now`.
    #[inline]
    pub fn is_insured(&self, id: PersonId, now: Month) -> bool {
        self.coverage[id.idx()].iter().any(|h| h.covers(now))
    }

    /// `true` if the person holds health insurance at `now` as the surveys count it: any covering holding other than
    /// a product in [`People::non_insurance`] (a sharing ministry or cash-indemnity product is not insurance).
    pub fn has_insurance(&self, id: PersonId, now: Month) -> bool {
        self.coverage[id.idx()].iter().any(|h| h.covers(now) && !self.non_insurance.get(h.product.idx()).copied().unwrap_or(false))
    }

    /// Remove holdings whose `paid_through <= now`; returns how many were removed.
    pub fn prune_expired(&mut self, id: PersonId, now: Month) -> usize {
        let c = &mut self.coverage[id.idx()];
        let before = c.len();
        c.retain(|h| h.paid_through > now);
        before - c.len()
    }

    /// Count of living people with no coverage at `now`.
    pub fn uninsured_count(&self, now: Month) -> usize {
        self.alive_ids().filter(|&p| !self.is_insured(p, now)).count()
    }

    /// `true` if the person has COBRA continuation coverage in force at `now`.
    pub fn on_cobra(&self, id: PersonId, now: Month) -> bool {
        self.cobra_until[id.idx()].is_some_and(|m| now < m)
    }

    /// Total debt (unsecured plus medical).
    #[inline]
    pub fn total_debt(&self, id: PersonId) -> Money {
        self.debt_unsecured[id.idx()] + self.debt_medical[id.idx()]
    }

    /// Living members of a household.
    pub fn living_members(&self, h: HouseholdId) -> impl Iterator<Item = PersonId> + '_ {
        self.households.members[h.idx()].iter().copied().filter(|m| self.alive[m.idx()])
    }

    /// Head of a household.
    #[inline]
    pub fn household_head(&self, h: HouseholdId) -> PersonId {
        self.households.head[h.idx()]
    }

    /// Sum of annual income of the living members of a household.
    pub fn household_income(&self, h: HouseholdId) -> Money {
        self.living_members(h).map(|m| self.income[m.idx()]).sum()
    }

    /// Sum of assets of the living members of a household.
    pub fn household_assets(&self, h: HouseholdId) -> Money {
        self.living_members(h).map(|m| self.assets[m.idx()]).sum()
    }

    /// Move a living person to another household (marriage, leaving home). Drops
    /// them from the old household (reassigning its head if needed).
    pub fn move_to_household(&mut self, id: PersonId, new_household: HouseholdId) {
        let i = id.idx();
        let old = self.household[i];
        if old == new_household {
            return;
        }
        self.households.members[old.idx()].retain(|m| *m != id);
        if self.households.head[old.idx()] == id
            && let Some(s) = self.households.members[old.idx()]
                .iter()
                .copied()
                .filter(|m| self.alive[m.idx()])
                .min_by_key(|m| (self.birth_month[m.idx()], m.0))
            {
                self.households.head[old.idx()] = s;
            }
        self.households.members[new_household.idx()].push(id);
        self.household[i] = new_household;
    }

    /// Create a new household and move `head` into it as its head (leaving home,
    /// divorce). Returns the new household id.
    pub fn split_into_new_household(&mut self, head: PersonId) -> HouseholdId {
        let h = HouseholdId::from_idx(self.households.len());
        let origin = self.households.residence(self.household[head.idx()]);
        self.households.residence_origins.insert(h, origin);
        self.households.members.push(SmallVec::new());
        self.households.head.push(head);
        self.move_to_household(head, h);
        h
    }

    /// Record baseline groupings used by "left behind" analysis: copies
    /// `risk_class` into `baseline_risk_class`, assigns income quintiles
    /// among living people (1 = lowest 20% of individual income; ties broken
    /// by id), and sets `IN_BASELINE_POPULATION` for the living. Call once,
    /// after population synthesis and health initialisation, before month 0.
    pub fn snapshot_baseline(&mut self) {
        let mut living: Vec<PersonId> = self.alive_ids().collect();
        living.sort_by_key(|p| (self.income[p.idx()], p.0));
        let n = living.len().max(1);
        for (rank, p) in living.iter().enumerate() {
            let i = p.idx();
            self.baseline_income_quintile[i] = (1 + rank * 5 / n).min(5) as u8;
            self.baseline_risk_class[i] = self.risk_class[i];
            self.flags[i].insert(PersonFlags::IN_BASELINE_POPULATION);
        }
    }

    /// Assign `risk_class` (deciles 1..=10) from `risk_score` among living
    /// people by rank. Convenience for the health crate after it updates scores.
    pub fn recompute_risk_classes(&mut self) {
        let mut living: Vec<PersonId> = self.alive_ids().collect();
        living.sort_by(|a, b| {
            self.risk_score[a.idx()].total_cmp(&self.risk_score[b.idx()]).then(a.0.cmp(&b.0))
        });
        let n = living.len().max(1);
        for (rank, p) in living.iter().enumerate() {
            self.risk_class[p.idx()] = (1 + rank * 10 / n).min(10) as u8;
        }
    }

    /// Check that all columns have equal length (cheap sanity check for tests and debug builds).
    pub fn is_consistent(&self) -> bool {
        let n = self.len();
        [
            self.sex.len(), self.region.len(), self.household.len(), self.alive.len(), self.death_month.len(),
            self.income.len(), self.employment.len(), self.assets.len(), self.debt_unsecured.len(),
            self.debt_medical.len(), self.last_bankruptcy.len(), self.health_tax.len(), self.risk_aversion.len(),
            self.present_bias.len(), self.health_literacy.len(), self.inertia.len(), self.network_size.len(),
            self.care_seeking.len(), self.risk_score.len(), self.risk_class.len(), self.disability.len(),
            self.health_slot.len(), self.baseline_risk_class.len(), self.baseline_income_quintile.len(),
            self.flags.len(), self.coverage.len(), self.wage_annual.len(), self.hours_per_week.len(),
            self.job_tenure_months.len(), self.occupation_class.len(), self.union_member.len(),
            self.offered_esi.len(), self.esi_takeup.len(), self.cobra_until.len(), self.job_lock_months.len(),
            self.marginal_tax_rate.len(),
        ]
        .iter()
        .all(|l| *l == n)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn person(birth: i32, income_dollars: i64) -> NewPerson {
        let mut p = NewPerson::new(birth, Sex::Female, RegionId(3));
        p.income = Money::from_whole_dollars(income_dollars);
        p
    }

    #[test]
    fn add_people_and_households() {
        let mut ppl = People::new();
        let a = ppl.add_person(person(-12 * 40, 50_000));
        let mut kid = person(-12 * 5, 0);
        kid.household = Some(ppl.household[a.idx()]);
        let b = ppl.add_person(kid);
        assert_eq!((a, b), (PersonId(0), PersonId(1)));
        assert!(ppl.is_consistent());
        assert_eq!(ppl.household[0], ppl.household[1]);
        assert_eq!(ppl.households.len(), 1);
        assert_eq!(ppl.household_head(ppl.household[0]), a);
        assert_eq!(ppl.age_years(a, Month(0)), 40);
        assert_eq!(ppl.age_years(b, Month::from_years(2)), 7);
        assert_eq!(ppl.household_income(ppl.household[0]), Money::from_whole_dollars(50_000));
        // Born in the run: birth at month 30.
        let newborn = ppl.add_person(person(30, 0));
        assert_eq!(ppl.age_months(newborn, Month(29)), AgeMonths(0));
        assert_eq!(ppl.age_months(newborn, Month(42)), AgeMonths(12));
    }

    #[test]
    fn death_reassigns_head_and_clears_coverage() {
        let mut ppl = People::new();
        let a = ppl.add_person(person(-12 * 40, 1));
        let h = ppl.household[a.idx()];
        let mut older = person(-12 * 70, 1);
        older.household = Some(h);
        let b = ppl.add_person(older);
        let mut kid = person(-12 * 3, 0);
        kid.household = Some(h);
        let c = ppl.add_person(kid);
        ppl.add_holding(
            a,
            Holding { product: ProductId(1), holder_role: HolderRole::Primary, start: Month(0), paid_through: Month(12) },
        );
        assert!(ppl.is_insured(a, Month(5)));
        assert!(!ppl.is_insured(a, Month(12)));
        ppl.mark_dead(a, Month(7));
        ppl.mark_dead(a, Month(9));
        assert_eq!(ppl.death_month[a.idx()], Some(Month(7)));
        assert!(!ppl.is_alive(a));
        assert!(ppl.coverage[a.idx()].is_empty());
        assert_eq!(ppl.household_head(h), b, "oldest living member takes over");
        assert_eq!(ppl.alive_count(), 2);
        assert_eq!(ppl.living_members(h).collect::<Vec<_>>(), vec![b, c]);
        assert!(ppl.flags[a.idx()].contains(PersonFlags::EVER_INSURED));
        assert!(!ppl.flags[b.idx()].contains(PersonFlags::EVER_INSURED));
    }

    #[test]
    fn job_columns() {
        let mut ppl = People::new();
        let mut np = person(-12 * 30, 60_000);
        np.job = JobInfo { wage_annual: Money::from_whole_dollars(55_000), hours_per_week: 40, marginal_tax_rate: 0.25, ..JobInfo::default() };
        let a = ppl.add_person(np);
        assert!(ppl.is_consistent());
        assert_eq!(ppl.wage_annual[a.idx()], Money::from_whole_dollars(55_000));
        assert_eq!(ppl.esi_takeup[a.idx()], EsiStatus::NotOffered);
        ppl.cobra_until[a.idx()] = Some(Month(18));
        assert!(ppl.on_cobra(a, Month(17)) && !ppl.on_cobra(a, Month(18)));
        let j = serde_json::to_string(&EsiStatus::CoveredAsDependent { via: PersonId(4) }).unwrap();
        assert_eq!(serde_json::from_str::<EsiStatus>(&j).unwrap(), EsiStatus::CoveredAsDependent { via: PersonId(4) });
    }

    #[test]
    fn coverage_helpers() {
        let mut ppl = People::new();
        let a = ppl.add_person(person(0, 1));
        let hold = |s, e| Holding { product: ProductId(2), holder_role: HolderRole::Dependent, start: Month(s), paid_through: Month(e) };
        ppl.add_holding(a, hold(0, 6));
        ppl.add_holding(a, hold(6, 18));
        assert_eq!(ppl.active_holdings(a, Month(6)).count(), 1);
        assert_eq!(ppl.uninsured_count(Month(18)), 1);
        assert_eq!(ppl.prune_expired(a, Month(10)), 1);
        assert_eq!(ppl.coverage[a.idx()].len(), 1);
    }

    #[test]
    fn quintiles_and_risk_classes() {
        let mut ppl = People::new();
        for i in 0..100 {
            let id = ppl.add_person(person(-12 * 30, 1000 + i));
            ppl.risk_score[id.idx()] = (100 - i) as f32;
        }
        ppl.recompute_risk_classes();
        ppl.snapshot_baseline();
        assert_eq!(ppl.baseline_income_quintile[0], 1);
        assert_eq!(ppl.baseline_income_quintile[99], 5);
        let counts: Vec<usize> =
            (1..=5).map(|q| ppl.baseline_income_quintile.iter().filter(|x| **x == q).count()).collect();
        assert_eq!(counts, vec![20; 5]);
        assert_eq!(ppl.risk_class[99], 1, "lowest score is class 1");
        assert_eq!(ppl.risk_class[0], 10);
        assert_eq!(ppl.baseline_risk_class[0], 10);
        assert!(ppl.flags[5].contains(PersonFlags::IN_BASELINE_POPULATION));
    }

    #[test]
    fn move_households() {
        let mut ppl = People::new();
        let a = ppl.add_person(person(-12 * 30, 1));
        let b = ppl.add_person(person(-12 * 28, 1));
        let ha = ppl.household[a.idx()];
        ppl.move_to_household(b, ha);
        assert_eq!(ppl.living_members(ha).count(), 2);
        let hb = ppl.split_into_new_household(b);
        assert_eq!(ppl.households.residence(hb), ha);
        let younger = ppl.add_person(NewPerson { household: Some(hb), ..person(-12 * 19, 1) });
        let hc = ppl.split_into_new_household(younger);
        assert_eq!(ppl.households.residence(hc), ha);
        assert_eq!(ppl.household_head(hb), b);
        assert_eq!(ppl.living_members(ha).count(), 1);
        assert_eq!(ppl.living_members(hb).count(), 1);
    }
}
