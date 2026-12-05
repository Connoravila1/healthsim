//! Vocabulary of the delivery side: provider types, ownership, clinician
//! categories, region inputs and entry specifications.

use hs_core::care::ServiceLine;
use hs_core::ids::{EnterpriseId, RegionId};
use hs_core::units::Money;
use hs_market_api::PublicProgram;
use serde::{Deserialize, Serialize};

macro_rules! provider_types {
    ($( $v:ident => $slug:literal, $label:literal ),* $(,)?) => {
        /// What kind of facility or practice a provider is.
        ///
        /// A *health system* is not a type: it is an owner (see [`SystemId`]) that
        /// owns hospitals and practices of these types and negotiates for them together.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
        #[serde(rename_all = "snake_case")]
        pub enum ProviderType { $( #[doc = $label] $v, )* }
        impl ProviderType {
            /// Number of types.
            pub const COUNT: usize = [$(stringify!($v)),*].len();
            /// Every type in declaration order (the order of per-type arrays).
            pub const ALL: [ProviderType; [$(stringify!($v)),*].len()] = [ $( ProviderType::$v, )* ];
            /// Parameter-key name (`community_hospital`).
            pub const fn slug(self) -> &'static str { match self { $( ProviderType::$v => $slug, )* } }
            /// Human-readable name.
            pub const fn label(self) -> &'static str { match self { $( ProviderType::$v => $label, )* } }
        }
    };
}

provider_types! {
    IndependentPractice => "independent_practice", "independent physician practice",
    GroupPractice => "group_practice", "group practice",
    CommunityHospital => "community_hospital", "community hospital",
    AcademicHospital => "academic_hospital", "academic hospital",
    CriticalAccessHospital => "critical_access_hospital", "critical-access rural hospital",
    AmbulatorySurgeryCenter => "ambulatory_surgery_center", "ambulatory surgery center",
    UrgentCare => "urgent_care", "urgent care",
    RetailClinic => "retail_clinic", "retail clinic and pharmacy",
    Telehealth => "telehealth", "telehealth provider",
    AiClinic => "ai_clinic", "AI clinic",
    DialysisCenter => "dialysis_center", "dialysis center",
    LongTermCareFacility => "long_term_care_facility", "nursing home / home health",
    ImagingLabCenter => "imaging_lab_center", "imaging and lab center",
    CashSurgicalCenter => "cash_surgical_center", "cash-price surgical center",
}

impl ProviderType {
    /// Position in [`ProviderType::ALL`].
    #[inline]
    pub const fn index(self) -> usize {
        self as usize
    }
    /// Any of the three hospital types.
    #[inline]
    pub const fn is_hospital(self) -> bool {
        matches!(self, ProviderType::CommunityHospital | ProviderType::AcademicHospital | ProviderType::CriticalAccessHospital)
    }
    /// Cost-based Medicare facility payment for the acute inpatient, emergency and outpatient surgery lines.
    pub(crate) fn medicare_cost_based(self, service: ServiceLine) -> bool {
        self == Self::CriticalAccessHospital
            && (service.is_inpatient() || matches!(service, ServiceLine::Emergency | ServiceLine::OutpatientSurgery))
    }
    /// Serves patients of every region remotely (telehealth, AI clinics).
    #[inline]
    pub const fn is_virtual(self) -> bool {
        matches!(self, ProviderType::Telehealth | ProviderType::AiClinic)
    }
    /// Facility types that need a certificate of need where a region requires one.
    #[inline]
    pub const fn needs_con(self) -> bool {
        matches!(
            self,
            ProviderType::CommunityHospital
                | ProviderType::AcademicHospital
                | ProviderType::CriticalAccessHospital
                | ProviderType::AmbulatorySurgeryCenter
                | ProviderType::LongTermCareFacility
                | ProviderType::CashSurgicalCenter
        )
    }
    /// Hospital-based or hospital-affiliated outpatient site (subject to site-neutral payment).
    #[inline]
    pub const fn is_hospital_outpatient_site(self) -> bool {
        self.is_hospital()
    }
    /// Types a private-equity platform buys in a roll-up.
    #[inline]
    pub const fn pe_target(self) -> bool {
        matches!(
            self,
            ProviderType::IndependentPractice
                | ProviderType::GroupPractice
                | ProviderType::UrgentCare
                | ProviderType::AmbulatorySurgeryCenter
                | ProviderType::ImagingLabCenter
                | ProviderType::LongTermCareFacility
        )
    }
}

/// Who owns a provider.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ownership {
    /// Nonprofit (must provide charity care).
    Nonprofit,
    /// Investor-owned.
    ForProfit,
    /// Private-equity owned (leveraged).
    PrivateEquity,
    /// Owned by its physicians.
    PhysicianOwned,
    /// State or local government.
    Public,
}

impl Ownership {
    /// All ownership forms in declaration order.
    pub const ALL: [Ownership; 5] =
        [Ownership::Nonprofit, Ownership::ForProfit, Ownership::PrivateEquity, Ownership::PhysicianOwned, Ownership::Public];
    /// Parameter-key name.
    pub const fn slug(self) -> &'static str {
        match self {
            Ownership::Nonprofit => "nonprofit",
            Ownership::ForProfit => "for_profit",
            Ownership::PrivateEquity => "private_equity",
            Ownership::PhysicianOwned => "physician_owned",
            Ownership::Public => "public",
        }
    }
    /// Position in [`Ownership::ALL`].
    #[inline]
    pub const fn index(self) -> usize {
        self as usize
    }
    /// Pays out profits to owners.
    #[inline]
    pub const fn distributes(self) -> bool {
        matches!(self, Ownership::ForProfit | Ownership::PrivateEquity | Ownership::PhysicianOwned)
    }
    /// Has a charity-care obligation of the nonprofit kind.
    #[inline]
    pub const fn charitable(self) -> bool {
        matches!(self, Ownership::Nonprofit | Ownership::Public)
    }
}

/// Clinician categories with their own labour pools, wages and training pipelines.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Clinician {
    /// Primary-care physicians (family medicine, internal medicine, paediatrics).
    Pcp,
    /// Non-surgical specialists (including emergency physicians and hospitalists).
    Specialist,
    /// Surgeons.
    Surgeon,
    /// Nurse practitioners and physician assistants.
    NpPa,
    /// Nurses and allied staff (therapists, technicians, pharmacists).
    Nurse,
}

impl Clinician {
    /// All categories.
    pub const ALL: [Clinician; 5] = [Clinician::Pcp, Clinician::Specialist, Clinician::Surgeon, Clinician::NpPa, Clinician::Nurse];
    /// Number of categories.
    pub const COUNT: usize = 5;
    /// Parameter-key name.
    pub const fn slug(self) -> &'static str {
        match self {
            Clinician::Pcp => "pcp",
            Clinician::Specialist => "specialist",
            Clinician::Surgeon => "surgeon",
            Clinician::NpPa => "nppa",
            Clinician::Nurse => "nurse",
        }
    }
    /// Position in [`Clinician::ALL`].
    #[inline]
    pub const fn index(self) -> usize {
        self as usize
    }
    /// A physician category with residency training and a slot cap.
    #[inline]
    pub const fn is_physician(self) -> bool {
        matches!(self, Clinician::Pcp | Clinician::Specialist | Clinician::Surgeon)
    }
}

/// The physician category a service line mainly draws on.
pub const fn physician_category(s: ServiceLine) -> Clinician {
    use ServiceLine::*;
    match s {
        PrimaryCare | UrgentCare | Telehealth => Clinician::Pcp,
        InpatientSurgical | OutpatientSurgery => Clinician::Surgeon,
        _ => Clinician::Specialist,
    }
}

/// Services that can be postponed in a pandemic (elective suspension).
pub const fn is_elective_service(s: ServiceLine) -> bool {
    use ServiceLine::*;
    matches!(s, OutpatientSurgery | InpatientSurgical | Imaging | Rehab | SpecialistVisit | PrimaryCare)
}

/// Services a patient can compare before buying (reference pricing, site-neutral comparisons, tourism).
pub const fn is_shoppable_service(s: ServiceLine) -> bool {
    use ServiceLine::*;
    matches!(s, Imaging | Lab | OutpatientSurgery | SpecialistVisit | PrimaryCare | PharmacyGeneric | Rehab)
}

/// Services whose price is capped to the independent-office level under site-neutral payment.
pub const fn is_site_neutral_service(s: ServiceLine) -> bool {
    use ServiceLine::*;
    matches!(s, Imaging | Lab | OutpatientSurgery | SpecialistVisit | PrimaryCare | OncologyChemo)
}

/// Position of a public program in per-program arrays.
pub const fn program_index(p: PublicProgram) -> usize {
    match p {
        PublicProgram::Medicare => 0,
        PublicProgram::Medicaid => 1,
        PublicProgram::SinglePayer => 2,
        PublicProgram::UniversalBasic => 3,
        PublicProgram::UniversalCatastrophic => 4,
        PublicProgram::Backstop => 5,
        PublicProgram::OtherDirect => 6,
    }
}

/// Number of public programs.
pub const PROGRAM_COUNT: usize = 7;

/// All public programs in [`program_index`] order.
pub const PROGRAMS: [PublicProgram; PROGRAM_COUNT] = [
    PublicProgram::Medicare,
    PublicProgram::Medicaid,
    PublicProgram::SinglePayer,
    PublicProgram::UniversalBasic,
    PublicProgram::UniversalCatastrophic,
    PublicProgram::Backstop,
    PublicProgram::OtherDirect,
];

/// A health system: a common owner of providers that bargains for them together.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SystemId(pub u32);

/// What a region looks like, as input from the population crate (all optional in effect:
/// regions without an entry are derived from the people and the parameters).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct RegionSupply {
    /// The region.
    pub region: RegionId,
    /// `0` fully rural, `1` fully urban.
    pub urbanicity: f32,
    /// How strongly one hospital system dominates the region's hospitals, `0..=1`.
    pub hospital_dominance: f32,
}

/// A request to add a provider (used by internal entry and by the composer's entrepreneurs).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProviderSpec {
    /// Type of provider.
    pub ptype: ProviderType,
    /// Ownership.
    pub ownership: Ownership,
    /// Home region.
    pub region: RegionId,
    /// Capacity as a multiple of the average incumbent of the type in the region (`None` = the entry-size parameter).
    pub size: Option<f32>,
    /// Capital the founders put in; `None` = the working capital implied by the size.
    pub capital: Option<Money>,
    /// System that owns it, if any.
    pub system: Option<SystemId>,
    /// Latent quality; `None` = drawn from the type's distribution.
    pub quality: Option<f32>,
    /// Extra capabilities the enterprise should carry (for example `BearRisk` for an integrated plan).
    pub extra_capabilities: Vec<hs_core::enterprise::Capability>,
}

impl ProviderSpec {
    /// A default entry of this type and ownership in a region.
    pub fn new(ptype: ProviderType, ownership: Ownership, region: RegionId) -> Self {
        ProviderSpec { ptype, ownership, region, size: None, capital: None, system: None, quality: None, extra_capabilities: vec![] }
    }
}

/// Why `add_provider` did not add a provider.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EntryError {
    /// The policy forbids it.
    Illegal(String),
    /// A certificate-of-need application was denied this year.
    CertificateDenied,
    /// The region is unknown to the delivery side.
    UnknownRegion(RegionId),
}

/// Handle to a provider returned by queries.
pub type ProviderId = EnterpriseId;
