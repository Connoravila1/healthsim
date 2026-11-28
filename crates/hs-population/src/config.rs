//! Parameters of the population crate, resolved once from the [`ParamSet`] into plain
//! struct fields (no string lookups in hot loops). Every number comes from
//! `params/population/*.toml`; see those files for sources and evidence grades.

use crate::util::normalised;
use hs_core::employer::{Industry, SizeBand};
use hs_core::params::ParamSet;

/// Five-year age bands of the pyramid (first age of each band; the last is 85+).
pub const AGE_BANDS: usize = 18;
/// Labour-market age bands: 16-19, 20-24, 25-34, 35-44, 45-54, 55-64, 65-74, 75+.
pub const LABOR_BANDS: usize = 8;
/// Age bands for wealth: 18-24, 25-34, 35-44, 45-54, 55-64, 65-74, 75+.
pub const WEALTH_BANDS: usize = 7;
/// Education levels: below high school, high school, some college, bachelor's, graduate.
pub const EDU_LEVELS: usize = 5;
/// Number of occupation profiles.
pub const OCC_PROFILES: usize = 7;
/// Number of household types.
pub const HH_TYPES: usize = 7;
/// Regimes (index order of `hs_core::macroecon::Regime::ALL`).
pub const REGIMES: usize = 4;

/// Household types of the synthesizer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum HouseholdType {
    /// One non-elderly adult living alone.
    Single,
    /// One adult aged 65 or more living alone.
    ElderlyAlone,
    /// A couple, possibly with a co-resident adult child, no children under 18.
    Couple,
    /// A couple with children under 18.
    CoupleChildren,
    /// One parent with children (and possibly an adult child).
    SingleParent,
    /// Three generations under one roof.
    Multigenerational,
    /// Unrelated adults sharing a home.
    Shared,
}

impl HouseholdType {
    /// All types, in parameter order.
    pub const ALL: [HouseholdType; HH_TYPES] = [
        HouseholdType::Single,
        HouseholdType::ElderlyAlone,
        HouseholdType::Couple,
        HouseholdType::CoupleChildren,
        HouseholdType::SingleParent,
        HouseholdType::Multigenerational,
        HouseholdType::Shared,
    ];
    /// Parameter-key name.
    pub const fn key(self) -> &'static str {
        match self {
            HouseholdType::Single => "single",
            HouseholdType::ElderlyAlone => "elderly_alone",
            HouseholdType::Couple => "couple",
            HouseholdType::CoupleChildren => "couple_children",
            HouseholdType::SingleParent => "single_parent",
            HouseholdType::Multigenerational => "multigenerational",
            HouseholdType::Shared => "shared",
        }
    }
}

/// Truncated-normal head-age settings of one household type.
#[derive(Clone, Copy, Debug)]
pub struct HeadAge {
    /// Mean (years).
    pub mean: f64,
    /// Standard deviation.
    pub sd: f64,
    /// Minimum.
    pub min: f64,
    /// Maximum.
    pub max: f64,
}

/// Region-generation parameters per class (urban, suburban, rural).
#[derive(Clone, Copy, Debug)]
pub struct RegionClassParams {
    /// Population share of the class.
    pub share: f64,
    /// Median density.
    pub density_median: f64,
    /// Log sd of density.
    pub density_sigma: f64,
    /// Mean income index.
    pub income_mean: f64,
    /// Sd of income index.
    pub income_sd: f64,
    /// Hospital-market concentration index.
    pub concentration: f64,
}

/// Region generation settings.
#[derive(Clone, Debug)]
pub struct RegionParams {
    /// Urban, suburban, rural.
    pub classes: [RegionClassParams; 3],
    /// Log sd of concentration.
    pub concentration_sd: f64,
    /// Cost-of-living elasticity to income.
    pub cost_income_elasticity: f64,
    /// Cost-of-living slope on ln density.
    pub cost_density_slope: f64,
    /// Uninsured tilt elasticity to income index.
    pub uninsured_income_elasticity: f64,
    /// Uninsured tilt bump for rural regions.
    pub uninsured_rural_bump: f64,
    /// Log sd noise of uninsured tilt.
    pub uninsured_noise_sd: f64,
    /// Sd of age skew (years).
    pub age_skew_sd: f64,
    /// Extra age skew in rural regions.
    pub age_skew_rural_extra: f64,
    /// Log sd of population weights within a class.
    pub share_sigma: f64,
    /// Share of regions without a state income tax.
    pub state_tax_zero_share: f64,
    /// Mean positive state marginal rate.
    pub state_tax_mean: f64,
    /// Sd of the state marginal rate.
    pub state_tax_sd: f64,
}

/// Household composition settings.
#[derive(Clone, Debug)]
pub struct HouseholdParams {
    /// Type shares (normalised).
    pub type_share: [f64; HH_TYPES],
    /// Head-age settings by type (index = `HouseholdType as usize`; elderly-alone unused).
    pub head_age: [HeadAge; HH_TYPES],
    /// Calibration weight on head age by 5-year band (bands 15..85, index 0 = 15).
    pub head_age_weight: [f64; 15],
    /// Female share of elderly people living alone.
    pub elderly_alone_female_share: f64,
    /// Extra weight per band above 65 for living alone.
    pub elderly_alone_age_tilt: f64,
    /// Female share of single parents.
    pub single_parent_female_share: f64,
    /// Share of couples that are same-sex.
    pub same_sex_couple_share: f64,
    /// Mean age gap (male older).
    pub partner_gap_mean: f64,
    /// Sd of the age gap.
    pub partner_gap_sd: f64,
    /// Children weights for couples with children (1..4).
    pub children_couple: [f64; 4],
    /// Children weights for single parents (1..4).
    pub children_single: [f64; 4],
    /// Children weights for the middle generation of three-generation households (0..3).
    pub children_multigen: [f64; 4],
    /// Mean extra spacing between siblings.
    pub sibling_spacing_mean: f64,
    /// Youngest parent age at a birth.
    pub parent_age_min: f64,
    /// Oldest parent age at a birth.
    pub parent_age_max: f64,
    /// Probability of an adult child at home: couple, couple with children, single parent.
    pub adult_child_prob: [f64; 3],
    /// Probability of a second adult child given a first.
    pub adult_child_second: f64,
    /// Mean parent-child age gap for adult children.
    pub adult_child_gap_mean: f64,
    /// Sd of that gap.
    pub adult_child_gap_sd: f64,
    /// Multigenerational: probability the head has a partner.
    pub multigen_partner_prob: f64,
    /// Multigenerational: probability of two grandparents.
    pub multigen_two_gp_prob: f64,
    /// Mean gap between head and grandparent.
    pub multigen_gp_gap_mean: f64,
    /// Sd of that gap.
    pub multigen_gp_gap_sd: f64,
    /// Female share of a lone grandparent.
    pub multigen_gp_female_share: f64,
    /// Weights for 2, 3, 4 unrelated adults sharing.
    pub shared_adults: [f64; 3],
    /// Age spread of sharers.
    pub shared_age_sd: f64,
}

/// Industry table row (resolved).
#[derive(Clone, Debug)]
pub struct IndustryParams {
    /// Employment share (normalised).
    pub emp_share: f64,
    /// Share of workers in government.
    pub public_share: f64,
    /// Share of private workers in nonprofits.
    pub nonprofit_share: f64,
    /// Union rate in private-sector employers.
    pub union_rate_private: f64,
    /// Relative pay level.
    pub wage_index: f64,
    /// Cyclicality multiplier.
    pub cyclicality: f64,
    /// Revenue per worker (dollars).
    pub revenue_per_worker: f64,
    /// Mean margin.
    pub margin_mean: f64,
    /// Large-firm tilt.
    pub large_firm_tilt: f64,
    /// Annual quit rate.
    pub quit_rate: f64,
    /// Vacancy rate.
    pub vacancy_rate: f64,
    /// Occupation profile index.
    pub profile: usize,
    /// Skill intensity (-1..1).
    pub skill: f64,
}

/// Labour-market settings.
#[derive(Clone, Debug)]
pub struct LaborParams {
    /// Participation, male, by labour band.
    pub lfpr_male: [f64; LABOR_BANDS],
    /// Participation, female.
    pub lfpr_female: [f64; LABOR_BANDS],
    /// Relative unemployment by band (unnormalised).
    pub unemp_mult: [f64; LABOR_BANDS],
    /// Student share at 18-19, 20-24, 25-29.
    pub student_share: [f64; 3],
    /// Employment rate of 16-17 year-olds.
    pub employment_16_17: f64,
    /// Retired share of non-participants: 55-61, 62-64, 65+.
    pub retired_share: [f64; 3],
    /// Part-time share by band.
    pub part_time: [f64; LABOR_BANDS],
    /// Part-time multiplier, female and male.
    pub part_time_mult: [f64; 2],
    /// Full-time hours mean and sd.
    pub ft_hours: (f64, f64),
    /// Part-time hours mean and sd.
    pub pt_hours: (f64, f64),
    /// Self-employment share, and for ages 55+.
    pub self_employed: (f64, f64),
    /// Median tenure in years by band.
    pub tenure_median: [f64; LABOR_BANDS],
    /// Industries.
    pub industries: Vec<IndustryParams>,
    /// Occupation profiles: share of classes 1..5.
    pub occupation: [[f64; 5]; OCC_PROFILES],
    /// Education-skill sorting slope.
    pub skill_slope: f64,
    /// Union rate of public employers.
    pub public_union_rate: f64,
}

/// Income, wealth and debt settings.
#[derive(Clone, Debug)]
pub struct MoneyParams {
    /// Education shares by cohort (18-34, 35-64, 65+).
    pub education: [[f64; EDU_LEVELS]; 3],
    /// Parent-child education tilt.
    pub parent_tilt: f64,
    /// Median FT earnings by education at age 35 (dollars).
    pub median_ft: [f64; EDU_LEVELS],
    /// Age profile coefficients.
    pub age_b1: f64,
    /// Age profile quadratic.
    pub age_b2: f64,
    /// Residual log sd of earnings.
    pub wage_sigma: f64,
    /// Pareto tail start quantile.
    pub tail_start: f64,
    /// Pareto tail index.
    pub tail_alpha: f64,
    /// Wage elasticity to region income.
    pub region_elasticity: f64,
    /// Exponent on industry pay index.
    pub industry_elasticity: f64,
    /// Part-time hourly penalty.
    pub pt_penalty: f64,
    /// Social Security: receipt probability at 67+, and at 62-66 if retired.
    pub ss_prob: (f64, f64),
    /// Social Security median, log sd, education elasticity.
    pub ss_median: f64,
    /// Log sd of benefits.
    pub ss_sigma: f64,
    /// Education elasticity.
    pub ss_edu_elasticity: f64,
    /// Pension probability, median, log sd.
    pub pension: (f64, f64, f64),
    /// SSDI probability among non-participants 25-64, median.
    pub ssdi: (f64, f64),
    /// Initial disability state outside the SSDI draw: children, and non-participants aged 18-64 who get SSI
    /// but not SSDI.
    pub dis_init: (f64, f64),
    /// UI probability, median, log sd.
    pub ui: (f64, f64, f64),
    /// Student earnings probability, median.
    pub student: (f64, f64),
    /// Transfers per child, phase-out income, max children.
    pub transfer: (f64, f64, f64),
    /// Liquid ratio by wealth band.
    pub liquid_ratio: [f64; WEALTH_BANDS],
    /// Log sd of liquid savings.
    pub liquid_sigma: f64,
    /// Extra income elasticity of savings.
    pub wealth_income_elasticity: f64,
    /// Tail start and index of liquid assets.
    pub wealth_tail: (f64, f64),
    /// Near-zero logistic: c0, c1, age slope, cap (dollars).
    pub near_zero: (f64, f64, f64, f64),
    /// Reference unit income (dollars).
    pub ref_income: f64,
    /// Ownership by band.
    pub home_own: [f64; WEALTH_BANDS],
    /// Ownership income elasticity.
    pub home_own_income_elasticity: f64,
    /// Equity median by band.
    pub home_equity: [f64; WEALTH_BANDS],
    /// Log sd of equity.
    pub home_equity_sigma: f64,
    /// Unsecured-debt probability by band.
    pub unsecured_prob: [f64; WEALTH_BANDS],
    /// Unsecured median, log sd, income elasticity.
    pub unsecured: (f64, f64, f64),
    /// Medical debt: probability, income elasticity, median, log sd, uninsured exponent.
    pub medical: (f64, f64, f64, f64, f64),
    /// Savings rates at 0.3x, 1x, 3x reference income.
    pub save_rate: [f64; 3],
    /// Expense shock probability per month, median, log sd.
    pub expense_shock: (f64, f64, f64),
    /// Spending rate while unemployed.
    pub unemployed_spend: f64,
    /// Average tax rate as a fraction of the marginal rate.
    pub avg_tax_ratio: f64,
    /// Floor on the after-tax income share used in flows.
    pub net_floor: f64,
    /// Annual share of liquid assets retirees spend down.
    pub retiree_drawdown: f64,
    /// Taxable share of retirees' non-wage income.
    pub retiree_taxable: f64,
    /// Equity share by wealth class.
    pub equity_share: [f64; 4],
    /// Wealth class thresholds (dollars).
    pub class_threshold: [f64; 3],
    /// Cash return spread to the policy rate.
    pub cash_spread: f64,
    /// Blended interest rate on unsecured debt.
    pub card_apr: f64,
    /// Monthly minimum payment fraction.
    pub min_payment: f64,
}

/// Behavioural-trait settings (loadings on age, education, income, sex).
#[derive(Clone, Debug)]
pub struct TraitParams {
    /// Risk aversion: median, sigma, age, ses, female loadings.
    pub risk: (f64, f64, f64, f64, f64),
    /// Present bias: mean, sd, ses loading.
    pub bias: (f64, f64, f64),
    /// Health literacy: intercept, education, ses, age loadings, noise.
    pub literacy: (f64, f64, f64, f64, f64),
    /// Inertia: base, age, literacy, noise.
    pub inertia: (f64, f64, f64, f64),
    /// Network: median, sigma, ses, age.
    pub network: (f64, f64, f64, f64),
    /// Care seeking: base, female, literacy, ses, age, noise.
    pub care: (f64, f64, f64, f64, f64, f64),
}

/// Employer-population settings.
#[derive(Clone, Debug)]
pub struct FirmParams {
    /// Private employment share by size band (normalised).
    pub emp_share_private: [f64; SizeBand::COUNT],
    /// Government employment share by size band (normalised).
    pub emp_share_public: [f64; SizeBand::COUNT],
    /// Multiplicative correction per band (fitted at load time) so that the industry tilts redistribute
    /// large-firm employment between industries without changing the national private-sector shares.
    pub band_correction: [f64; SizeBand::COUNT],
    /// Density exponent by band.
    pub size_exponent: [f64; SizeBand::COUNT],
    /// Cap on jumbo firm size.
    pub jumbo_max: f64,
    /// Union probability multiplier by band.
    pub union_size_mult: [f64; SizeBand::COUNT],
    /// Coverage when unionised.
    pub union_coverage: f64,
    /// Margin sd.
    pub margin_sd: f64,
    /// Log sd of revenue per worker.
    pub revenue_sigma: f64,
    /// Mean months of cash.
    pub cash_months: f64,
    /// Wage premium by band.
    pub wage_premium_size: [f64; SizeBand::COUNT],
    /// Sd of firm wage premium.
    pub wage_premium_sd: f64,
    /// Noise sd of quit rate.
    pub quit_noise: f64,
    /// Benefits recruiting weight mean and sd.
    pub benefits_weight: (f64, f64),
    /// Objective weights: private, public, nonprofit (cost, retention, productivity, welfare, compliance).
    pub objectives: [[f64; 5]; 3],
    /// Log sd noise of objectives.
    pub objectives_noise: f64,
    /// Full-time hours threshold.
    pub ft_threshold: u8,
    /// Dormant slot share.
    pub dormant_share: f64,
    /// Most sampled workers one employer agent of a large or jumbo firm group holds.
    pub max_sampled_per_agent: f64,
}

/// Life-course settings.
#[derive(Clone, Debug)]
pub struct LifeParams {
    /// Reference unemployment rate.
    pub u_ref: f64,
    /// Monthly layoff rate at reference.
    pub layoff: f64,
    /// Monthly quit rate at reference.
    pub quit: f64,
    /// Layoff elasticity to u/u_ref.
    pub layoff_elasticity: f64,
    /// Quit elasticity.
    pub quit_elasticity: f64,
    /// Job-finding elasticity.
    pub find_elasticity: f64,
    /// Tracking correction strength.
    pub kappa: f64,
    /// Layoff multiplier by regime.
    pub layoff_regime: [f64; REGIMES],
    /// New-hire layoff multiplier.
    pub new_hire_layoff: f64,
    /// Quit multipliers: under 25, 25-34, 35-54, 55+.
    pub quit_age: [f64; 4],
    /// Share of quits that go straight to another employer.
    pub quit_to_job: f64,
    /// Job finding probability at reference.
    pub find: f64,
    /// Duration scale (months).
    pub find_duration: f64,
    /// Unemployed to non-participation.
    pub unemp_to_nilf: f64,
    /// Employed to non-participation: under 25, 25-54, 55+.
    pub emp_to_nilf: [f64; 3],
    /// Female multiplier.
    pub emp_to_nilf_female: f64,
    /// Wage loss after layoff.
    pub displacement_loss: f64,
    /// Annual retirement probabilities by band (55, 58, 62, 65, 66, 70).
    pub retire: [f64; 6],
    /// Reference access signal.
    pub retire_access_ref: f64,
    /// Access elasticity.
    pub retire_access_elasticity: f64,
    /// Student exit hazards (monthly): 18-21, 22-24, 25+.
    pub student_exit: [f64; 3],
    /// Annual partnership probabilities by band (18, 25, 35, 45, 55, 65).
    pub marriage: [f64; 6],
    /// Largest partner age gap.
    pub marriage_gap: f64,
    /// Annual divorce probability: under 35, 35-54, 55+.
    pub divorce: [f64; 3],
    /// Share of children staying with the mother.
    pub children_with_mother: f64,
    /// Monthly leave-home hazards: 18-21, 22-25, 26+.
    pub leave_home: [f64; 3],
    /// Months of unemployment insurance.
    pub ui_months: f64,
    /// Log sd of the re-employment wage noise.
    pub rehire_noise: f64,
    /// Real experience growth: under 30, 30-44, 45+.
    pub experience_growth: [f64; 3],
    /// Macro wage pass-through.
    pub wage_pass_through: f64,
    /// Monthly offer probability.
    pub offer: f64,
    /// Offer tightness elasticity.
    pub offer_tightness: f64,
    /// Offer multipliers: young, old.
    pub offer_age: (f64, f64),
    /// Offer wage uplift mean and sd.
    pub offer_uplift: (f64, f64),
    /// Annual firm exit by band.
    pub firm_exit: [f64; SizeBand::COUNT],
    /// Firm exit multiplier by regime.
    pub firm_exit_regime: [f64; REGIMES],
    /// Annual firm birth rate.
    pub firm_birth: f64,
    /// Birth multiplier by regime.
    pub firm_birth_regime: [f64; REGIMES],
    /// Firm growth sd by band.
    pub firm_growth_sd: [f64; SizeBand::COUNT],
    /// Employment beta.
    pub employment_beta: f64,
    /// Trend GDP growth.
    pub trend_gdp: f64,
    /// Trend target growth.
    pub trend_target: f64,
    /// Quit-rate smoothing months.
    pub quit_ema_months: f64,
    /// Capacity thresholds: hours cut, exit, return.
    pub capacity: (f64, f64, f64),
    /// Monthly exit and return probabilities.
    pub capacity_monthly: (f64, f64),
    /// Disability: wait months, replacement, cap.
    pub ssdi: (f64, f64, f64),
    /// Work-limiting disability state (see `population.disability.*`).
    pub disability: DisabilityParams,
}

/// Number of age bands of the disability hazards (under 18, 18-24, 25-34, 35-44, 45-54, 55-61, 62-64).
pub const DIS_BANDS: usize = 7;

/// Band of the disability hazards for an age in years (callers pass ages under 65).
#[inline]
pub fn dis_band(age: u32) -> usize {
    match age {
        0..=17 => 0,
        18..=24 => 1,
        25..=34 => 2,
        35..=44 => 3,
        45..=54 => 4,
        55..=61 => 5,
        _ => 6,
    }
}

/// The work-limiting disability state: onset and exit hazards by age and the capacity it leaves.
#[derive(Clone, Debug)]
pub struct DisabilityParams {
    /// Annual onset probability by band, for causes the health crate does not model (health-driven exits from
    /// work enter the state on top of this).
    pub onset: [f64; DIS_BANDS],
    /// Annual probability of leaving the state (medical recovery, loss of the award) by band.
    pub exit: [f64; DIS_BANDS],
    /// Work capacity of a person in the state (`0..=1`), applied on top of the health crate's own capacity.
    pub work_cap: f64,
}

/// All resolved parameters of the crate.
#[derive(Clone, Debug)]
pub struct PopParams {
    /// Age shares by 5-year band (normalised).
    pub age_share: [f64; AGE_BANDS],
    /// Male share by band.
    pub male_share: [f64; AGE_BANDS],
    /// Log acceptance tilt of a household member by single year of age (0..=100) and sex (index `2 * age + female`).
    pub age_tilt: Vec<f64>,
    /// Log of the base acceptance probability of a household.
    pub age_tilt_base: f64,
    /// Gain of the running-deficit feedback of the age-sex control cells.
    pub age_feedback: f64,
    /// Household settings.
    pub household: HouseholdParams,
    /// Region settings.
    pub region: RegionParams,
    /// Labour settings.
    pub labor: LaborParams,
    /// Money settings.
    pub money: MoneyParams,
    /// Trait settings.
    pub traits: TraitParams,
    /// Firm settings.
    pub firm: FirmParams,
    /// Life-course settings.
    pub life: LifeParams,
    /// Tax schedule.
    pub tax: crate::tax::TaxSchedule,
}

fn arr<const N: usize>(p: &ParamSet, prefix: &str, labels: [&str; N]) -> [f64; N] {
    std::array::from_fn(|i| p.get(&format!("{prefix}.{}", labels[i])))
}

const AGE_LABELS: [&str; AGE_BANDS] =
    ["00", "05", "10", "15", "20", "25", "30", "35", "40", "45", "50", "55", "60", "65", "70", "75", "80", "85"];
const LABOR_LABELS: [&str; LABOR_BANDS] = ["16", "20", "25", "35", "45", "55", "65", "75"];
const WEALTH_LABELS: [&str; WEALTH_BANDS] = ["18", "25", "35", "45", "55", "65", "75"];
const EDU_LABELS: [&str; EDU_LEVELS] = ["lt_hs", "hs", "some_college", "ba", "grad"];
const DIS_LABELS: [&str; DIS_BANDS] = ["u18", "18_24", "25_34", "35_44", "45_54", "55_61", "62_64"];
const BAND_LABELS: [&str; SizeBand::COUNT] = ["micro", "small", "mid", "large", "jumbo"];
const REGIME_LABELS: [&str; REGIMES] = ["expansion", "recession", "crisis", "recovery"];

impl PopParams {
    /// Resolve every `population.*` parameter. Panics (with the key) if one is missing.
    #[track_caller]
    pub fn from_params(p: &ParamSet) -> PopParams {
        let g = |k: &str| p.get(k);
        let age_share = normalised(arr(p, "population.age.share", AGE_LABELS));
        let male_share = arr(p, "population.sex.male_share", AGE_LABELS);

        // ---- households
        let mut type_share = [0.0; HH_TYPES];
        let mut head_age = [HeadAge { mean: 40.0, sd: 10.0, min: 18.0, max: 90.0 }; HH_TYPES];
        for (i, t) in HouseholdType::ALL.iter().enumerate() {
            type_share[i] = g(&format!("population.household.type_share.{}", t.key()));
            if !matches!(t, HouseholdType::ElderlyAlone) {
                let k = |f: &str| g(&format!("population.household.head_age.{}.{f}", t.key()));
                head_age[i] = HeadAge { mean: k("mean"), sd: k("sd"), min: k("min"), max: k("max") };
            }
        }
        let h = |k: &str| g(&format!("population.household.{k}"));
        let household = HouseholdParams {
            type_share: normalised(type_share),
            head_age,
            head_age_weight: arr(
                p,
                "population.household.head_age_weight",
                ["15", "20", "25", "30", "35", "40", "45", "50", "55", "60", "65", "70", "75", "80", "85"],
            ),
            elderly_alone_female_share: h("elderly_alone_female_share"),
            elderly_alone_age_tilt: h("elderly_alone_age_tilt"),
            single_parent_female_share: h("single_parent_female_share"),
            same_sex_couple_share: h("same_sex_couple_share"),
            partner_gap_mean: h("partner_age_gap_mean"),
            partner_gap_sd: h("partner_age_gap_sd"),
            children_couple: arr(p, "population.household.children_weight.couple_children", ["1", "2", "3", "4"]),
            children_single: arr(p, "population.household.children_weight.single_parent", ["1", "2", "3", "4"]),
            children_multigen: arr(p, "population.household.children_weight.multigenerational", ["0", "1", "2", "3"]),
            sibling_spacing_mean: h("sibling_spacing_mean"),
            parent_age_min: h("parent_age_at_youngest_min"),
            parent_age_max: h("parent_age_at_youngest_max"),
            adult_child_prob: [
                h("adult_child_prob.couple"),
                h("adult_child_prob.couple_children"),
                h("adult_child_prob.single_parent"),
            ],
            adult_child_second: h("adult_child_second_prob"),
            adult_child_gap_mean: h("adult_child_parent_gap_mean"),
            adult_child_gap_sd: h("adult_child_parent_gap_sd"),
            multigen_partner_prob: h("multigen_partner_prob"),
            multigen_two_gp_prob: h("multigen_two_grandparents_prob"),
            multigen_gp_gap_mean: h("multigen_grandparent_gap_mean"),
            multigen_gp_gap_sd: h("multigen_grandparent_gap_sd"),
            multigen_gp_female_share: h("multigen_grandparent_female_share"),
            shared_adults: arr(p, "population.household.shared_adults_weight", ["2", "3", "4"]),
            shared_age_sd: h("shared_age_spread_sd"),
        };

        // ---- regions
        let rc = |c: &str| RegionClassParams {
            share: g(&format!("population.region.class_share.{c}")),
            density_median: g(&format!("population.region.density.{c}.median")),
            density_sigma: g(&format!("population.region.density.{c}.sigma_ln")),
            income_mean: g(&format!("population.region.income_index.{c}.mean")),
            income_sd: g(&format!("population.region.income_index.{c}.sd")),
            concentration: g(&format!("population.region.concentration.{c}")),
        };
        let r = |k: &str| g(&format!("population.region.{k}"));
        let region = RegionParams {
            classes: [rc("urban"), rc("suburban"), rc("rural")],
            concentration_sd: r("concentration_sd"),
            cost_income_elasticity: r("cost_income_elasticity"),
            cost_density_slope: r("cost_density_slope"),
            uninsured_income_elasticity: r("uninsured_income_elasticity"),
            uninsured_rural_bump: r("uninsured_rural_bump"),
            uninsured_noise_sd: r("uninsured_noise_sd"),
            age_skew_sd: r("age_skew_sd"),
            age_skew_rural_extra: r("age_skew_rural_extra"),
            share_sigma: r("share_sigma_ln"),
            state_tax_zero_share: r("state_tax_zero_share"),
            state_tax_mean: r("state_tax_mean"),
            state_tax_sd: r("state_tax_sd"),
        };

        // ---- labour
        let l = |k: &str| g(&format!("population.labor.{k}"));
        let mut industries = Vec::new();
        for i in 0..Industry::COUNT as usize {
            let k = |f: &str| g(&format!("population.industry.{i:02}.{f}"));
            industries.push(IndustryParams {
                emp_share: k("emp_share"),
                public_share: k("public_share"),
                nonprofit_share: k("nonprofit_share"),
                union_rate_private: k("union_rate_private"),
                wage_index: k("wage_index"),
                cyclicality: k("cyclicality"),
                revenue_per_worker: k("revenue_per_worker"),
                margin_mean: k("margin_mean"),
                large_firm_tilt: k("large_firm_tilt"),
                quit_rate: k("quit_rate_annual"),
                vacancy_rate: k("vacancy_rate"),
                profile: k("occupation_profile").round() as usize,
                skill: k("skill_intensity"),
            });
        }
        let tot: f64 = industries.iter().map(|i| i.emp_share).sum();
        for i in &mut industries {
            i.emp_share /= tot;
        }
        let occupation = std::array::from_fn(|pi| {
            normalised(std::array::from_fn(|c| g(&format!("population.occupation.profile{pi}.class{}", c + 1))))
        });
        let labor = LaborParams {
            lfpr_male: arr(p, "population.labor.lfpr.male", LABOR_LABELS),
            lfpr_female: arr(p, "population.labor.lfpr.female", LABOR_LABELS),
            unemp_mult: arr(p, "population.labor.unemp_age_mult", LABOR_LABELS),
            student_share: arr(p, "population.labor.student_share", ["18", "20", "25"]),
            employment_16_17: l("employment_rate_16_17"),
            retired_share: arr(p, "population.labor.retired_share_of_nilf", ["55", "62", "65"]),
            part_time: arr(p, "population.labor.part_time_share", LABOR_LABELS),
            part_time_mult: [l("part_time_mult.female"), l("part_time_mult.male")],
            ft_hours: (l("hours.full_time_mean"), l("hours.full_time_sd")),
            pt_hours: (l("hours.part_time_mean"), l("hours.part_time_sd")),
            self_employed: (l("self_employed_share"), l("self_employed_share_55plus")),
            tenure_median: arr(p, "population.labor.tenure_median_years", LABOR_LABELS),
            industries,
            occupation,
            skill_slope: l("skill_education_slope"),
            public_union_rate: l("public_union_rate"),
        };

        // ---- money
        let m = |k: &str| g(&format!("population.{k}"));
        let money = MoneyParams {
            education: [
                normalised(arr(p, "population.education.share.age18_34", EDU_LABELS)),
                normalised(arr(p, "population.education.share.age35_64", EDU_LABELS)),
                normalised(arr(p, "population.education.share.age65plus", EDU_LABELS)),
            ],
            parent_tilt: m("education.parent_tilt"),
            median_ft: arr(p, "population.wage.median_ft", EDU_LABELS),
            age_b1: m("wage.age_b1"),
            age_b2: m("wage.age_b2"),
            wage_sigma: m("wage.sigma_ln"),
            tail_start: m("wage.tail_start"),
            tail_alpha: m("wage.tail_alpha"),
            region_elasticity: m("wage.region_elasticity"),
            industry_elasticity: m("wage.industry_elasticity"),
            pt_penalty: m("wage.part_time_hourly_penalty"),
            ss_prob: (m("income.ss_receipt_prob_67plus"), m("income.ss_receipt_prob_62_66_retired")),
            ss_median: m("income.ss_median"),
            ss_sigma: m("income.ss_sigma_ln"),
            ss_edu_elasticity: m("income.ss_edu_elasticity"),
            pension: (m("income.pension_prob_65plus"), m("income.pension_median"), m("income.pension_sigma_ln")),
            ssdi: (m("income.ssdi_prob_nilf_25_64"), m("income.ssdi_median")),
            dis_init: (m("income.disability_child_prevalence"), m("income.disability_ssi_only_nilf")),
            ui: (m("income.ui_prob"), m("income.ui_median"), m("income.ui_sigma_ln")),
            student: (m("income.student_prob"), m("income.student_median")),
            transfer: (m("income.transfer_per_child"), m("income.transfer_phaseout"), m("income.transfer_max_children")),
            liquid_ratio: arr(p, "population.wealth.liquid_ratio", WEALTH_LABELS),
            liquid_sigma: m("wealth.liquid_sigma_ln"),
            wealth_income_elasticity: m("wealth.income_elasticity"),
            wealth_tail: (m("wealth.tail_start"), m("wealth.tail_alpha")),
            near_zero: (
                m("wealth.near_zero_c0"),
                m("wealth.near_zero_c1"),
                m("wealth.near_zero_age_slope"),
                m("wealth.near_zero_cap"),
            ),
            ref_income: m("wealth.reference_unit_income"),
            home_own: arr(p, "population.wealth.home_own_prob", WEALTH_LABELS),
            home_own_income_elasticity: m("wealth.home_own_income_elasticity"),
            home_equity: arr(p, "population.wealth.home_equity_median", WEALTH_LABELS),
            home_equity_sigma: m("wealth.home_equity_sigma_ln"),
            unsecured_prob: arr(p, "population.debt.unsecured_prob", WEALTH_LABELS),
            unsecured: (m("debt.unsecured_median"), m("debt.unsecured_sigma_ln"), m("debt.unsecured_income_elasticity")),
            medical: (
                m("debt.medical_prob"),
                m("debt.medical_income_elasticity"),
                m("debt.medical_median"),
                m("debt.medical_sigma_ln"),
                m("debt.medical_uninsured_tilt_exponent"),
            ),
            save_rate: [m("saving.rate_low"), m("saving.rate_mid"), m("saving.rate_high")],
            expense_shock: (
                m("saving.expense_shock_prob_monthly"),
                m("saving.expense_shock_median"),
                m("saving.expense_shock_sigma_ln"),
            ),
            unemployed_spend: m("saving.unemployed_spend_rate"),
            avg_tax_ratio: m("saving.avg_to_marginal_tax_ratio"),
            net_floor: m("saving.net_of_tax_floor"),
            retiree_drawdown: m("saving.retiree_drawdown_rate"),
            retiree_taxable: m("tax.retiree_taxable_share"),
            equity_share: arr(p, "population.returns.equity_share", ["low", "lower_mid", "upper_mid", "high"]),
            class_threshold: arr(p, "population.returns.class_threshold", ["t1", "t2", "t3"]),
            cash_spread: m("returns.cash_rate_spread"),
            card_apr: m("returns.card_apr"),
            min_payment: m("returns.min_payment"),
        };

        // ---- traits
        let t = |k: &str| g(&format!("population.traits.{k}"));
        let traits = TraitParams {
            risk: (
                t("risk_aversion.median"),
                t("risk_aversion.sigma_ln"),
                t("risk_aversion.age_loading"),
                t("risk_aversion.ses_loading"),
                t("risk_aversion.female_loading"),
            ),
            bias: (t("present_bias.mean"), t("present_bias.sd"), t("present_bias.ses_loading")),
            literacy: (
                t("health_literacy.intercept"),
                t("health_literacy.education_loading"),
                t("health_literacy.ses_loading"),
                t("health_literacy.age_loading"),
                t("health_literacy.noise_sd"),
            ),
            inertia: (t("inertia.base"), t("inertia.age_loading"), t("inertia.literacy_loading"), t("inertia.noise_sd")),
            network: (t("network.median"), t("network.sigma_ln"), t("network.ses_loading"), t("network.age_loading")),
            care: (
                t("care_seeking.base"),
                t("care_seeking.female_loading"),
                t("care_seeking.literacy_loading"),
                t("care_seeking.ses_loading"),
                t("care_seeking.age_loading"),
                t("care_seeking.noise_sd"),
            ),
        };

        // ---- firms
        let f = |k: &str| g(&format!("population.firm.{k}"));
        let obj = |s: &str| arr(p, &format!("population.firm.objectives.{s}"), ["cost", "retention", "productivity", "worker_welfare", "compliance"]);
        let firm = FirmParams {
            emp_share_private: normalised(arr(p, "population.firm.employment_share.private", BAND_LABELS)),
            emp_share_public: normalised(arr(p, "population.firm.employment_share.public", BAND_LABELS)),
            band_correction: [1.0; SizeBand::COUNT],
            size_exponent: arr(p, "population.firm.size_exponent", BAND_LABELS),
            jumbo_max: f("jumbo_max_size"),
            union_size_mult: arr(p, "population.firm.union_size_mult", BAND_LABELS),
            union_coverage: f("union_coverage_mean"),
            margin_sd: f("margin_sd"),
            revenue_sigma: f("revenue_sigma_ln"),
            cash_months: f("cash_months_mean"),
            wage_premium_size: arr(p, "population.firm.wage_premium_size", BAND_LABELS),
            wage_premium_sd: f("wage_premium_sd"),
            quit_noise: f("quit_rate_noise_sd"),
            benefits_weight: (f("benefits_recruiting_weight_mean"), f("benefits_recruiting_weight_sd")),
            objectives: [obj("private"), obj("public"), obj("nonprofit")],
            objectives_noise: f("objectives_noise_sd"),
            ft_threshold: f("ft_hours_threshold") as u8,
            dormant_share: f("dormant_slot_share"),
            max_sampled_per_agent: f("max_sampled_per_agent"),
        };

        // ---- life
        let q = |k: &str| g(&format!("population.life.{k}"));
        let regimes = |prefix: &str| -> [f64; REGIMES] { arr(p, &format!("population.life.{prefix}"), REGIME_LABELS) };
        let life = LifeParams {
            u_ref: q("u_ref"),
            layoff: q("layoff_rate_monthly"),
            quit: q("quit_rate_monthly"),
            layoff_elasticity: q("layoff_elasticity"),
            quit_elasticity: q("quit_elasticity"),
            find_elasticity: q("find_elasticity"),
            kappa: q("tracking_kappa"),
            layoff_regime: regimes("layoff_regime_mult"),
            new_hire_layoff: q("new_hire_layoff_mult"),
            quit_age: arr(p, "population.life.quit_age_mult", ["u25", "25_34", "35_54", "55plus"]),
            quit_to_job: q("quit_to_job_share"),
            find: q("job_find_prob"),
            find_duration: q("job_find_duration_scale"),
            unemp_to_nilf: q("unemp_to_nilf_monthly"),
            emp_to_nilf: arr(p, "population.life.emp_to_nilf_monthly", ["u25", "25_54", "55plus"]),
            emp_to_nilf_female: q("emp_to_nilf_female_mult"),
            displacement_loss: q("displacement_wage_loss"),
            retire: arr(p, "population.life.retire_annual", ["55", "58", "62", "65", "66", "70"]),
            retire_access_ref: q("retire_access_ref"),
            retire_access_elasticity: q("retire_access_elasticity"),
            student_exit: arr(p, "population.life.student_exit_monthly", ["18", "22", "25"]),
            marriage: arr(p, "population.life.marriage_annual", ["18", "25", "35", "45", "55", "65"]),
            marriage_gap: q("marriage_max_age_gap"),
            divorce: arr(p, "population.life.divorce_annual", ["u35", "35_54", "55plus"]),
            children_with_mother: q("divorce_children_with_mother"),
            leave_home: arr(p, "population.life.leave_home_monthly", ["18", "22", "26"]),
            ui_months: q("ui_duration_months"),
            rehire_noise: q("job_find_wage_noise_sd"),
            experience_growth: [q("experience_growth.u30"), q("experience_growth.30_44"), q("experience_growth.45plus")],
            wage_pass_through: q("wage_pass_through"),
            offer: q("offer_monthly"),
            offer_tightness: q("offer_tightness_elasticity"),
            offer_age: (q("offer_young_mult"), q("offer_old_mult")),
            offer_uplift: (q("offer_wage_uplift_mean"), q("offer_wage_uplift_sd")),
            firm_exit: arr(p, "population.life.firm_exit_annual", BAND_LABELS),
            firm_exit_regime: regimes("firm_exit_regime_mult"),
            firm_birth: q("firm_birth_annual"),
            firm_birth_regime: regimes("firm_birth_regime_mult"),
            firm_growth_sd: arr(p, "population.life.firm_growth_sd_annual", BAND_LABELS),
            employment_beta: q("employment_beta"),
            trend_gdp: q("trend_gdp_growth"),
            trend_target: q("trend_target_growth"),
            quit_ema_months: q("quit_ema_months"),
            capacity: (q("capacity_hours_cut"), q("capacity_exit"), q("capacity_return")),
            capacity_monthly: (q("capacity_exit_monthly"), q("capacity_return_monthly")),
            ssdi: (q("ssdi_wait_months"), q("ssdi_replacement"), q("ssdi_cap_annual")),
            disability: DisabilityParams {
                onset: arr(p, "population.disability.onset_annual", DIS_LABELS),
                exit: arr(p, "population.disability.exit_annual", DIS_LABELS),
                work_cap: g("population.disability.work_capacity"),
            },
        };
        let mut firm = firm;
        firm.band_correction = fit_band_correction(&firm, &labor.industries);
        PopParams {
            age_share,
            male_share,
            age_tilt: (0..=100).flat_map(|a| ['m', 'f'].map(|s| (a, s))).map(|(a, s)| g(&format!("population.age_tilt.{s}.{a:03}"))).collect(),
            age_tilt_base: g("population.age_tilt.base_log_accept"),
            age_feedback: g("population.age_tilt.feedback_gain"),
            household,
            region,
            labor,
            money,
            traits,
            firm,
            life,
            tax: crate::tax::TaxSchedule::from_params(p),
        }
    }
}

/// Find per-band corrections `c` so that, with industry tilts, the employment-weighted private
/// firm-size mix equals the national shares (iterative proportional fitting over the industries).
fn fit_band_correction(firm: &FirmParams, inds: &[IndustryParams]) -> [f64; SizeBand::COUNT] {
    let mut c = [1.0; SizeBand::COUNT];
    let w: Vec<f64> = inds.iter().map(|i| i.emp_share * (1.0 - i.public_share)).collect();
    let wsum: f64 = w.iter().sum();
    if wsum <= 0.0 {
        return c;
    }
    for _ in 0..200 {
        let mut agg = [0.0; SizeBand::COUNT];
        for (i, ind) in inds.iter().enumerate() {
            let p: [f64; SizeBand::COUNT] = normalised(std::array::from_fn(|k| firm.emp_share_private[k] * c[k] * ind.large_firm_tilt.powf(k as f64 - 2.0)));
            for k in 0..SizeBand::COUNT {
                agg[k] += w[i] / wsum * p[k];
            }
        }
        for k in 0..SizeBand::COUNT {
            if agg[k] > 0.0 {
                c[k] *= firm.emp_share_private[k] / agg[k];
            }
        }
    }
    c
}
