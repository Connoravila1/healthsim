//! Sink keys written by the delivery crate beyond those in `hs_core::sink::keys`.
//!
//! Counters (summed over the year) and gauges (latest value). Core keys also
//! written: `PROVIDERS` (gauge), `ADMIN_PROVIDER` (contracting overhead beyond
//! per-episode attribution) and `CHARITY_SPEND` (charity care given, in cents).

macro_rules! per_service_keys {
    ($prefix:literal) => {
        [
            concat!($prefix, ".primary_care"),
            concat!($prefix, ".urgent_care"),
            concat!($prefix, ".emergency"),
            concat!($prefix, ".inpatient_medical"),
            concat!($prefix, ".inpatient_surgical"),
            concat!($prefix, ".outpatient_surgery"),
            concat!($prefix, ".imaging"),
            concat!($prefix, ".lab"),
            concat!($prefix, ".specialist_visit"),
            concat!($prefix, ".oncology_chemotherapy"),
            concat!($prefix, ".oncology_radiation"),
            concat!($prefix, ".dialysis"),
            concat!($prefix, ".mental_health"),
            concat!($prefix, ".substance_use"),
            concat!($prefix, ".maternity"),
            concat!($prefix, ".neonatal"),
            concat!($prefix, ".rehab"),
            concat!($prefix, ".long_term_care"),
            concat!($prefix, ".pharmacy_generic"),
            concat!($prefix, ".pharmacy_brand"),
            concat!($prefix, ".pharmacy_specialty"),
            concat!($prefix, ".telehealth"),
            concat!($prefix, ".skilled_nursing"),
            concat!($prefix, ".home_health"),
            concat!($prefix, ".hospice"),
            concat!($prefix, ".dental"),
        ]
    };
}

/// Gauge per service line: capacity-weighted mean expected wait in days.
pub const WAIT_DAYS: [&str; 26] = per_service_keys!("gauge.delivery.wait_days");
/// Gauge per service line: capacity-weighted trailing utilisation.
pub const UTILIZATION: [&str; 26] = per_service_keys!("gauge.delivery.utilization");
/// Gauge per service line: mean Herfindahl-Hirschman index (0..10000) of local markets, shares by owner (system or provider).
pub const HHI: [&str; 26] = per_service_keys!("gauge.delivery.hhi");

/// Counter: providers that entered.
pub const ENTRIES: &str = "delivery.entries";
/// Counter: providers that closed (insolvent or voluntary).
pub const CLOSURES: &str = "delivery.closures";
/// Counter: rural (critical-access) hospital closures.
pub const RURAL_HOSPITAL_CLOSURES: &str = "delivery.rural_hospital_closures";
/// Counter: acquisitions and mergers.
pub const MERGERS: &str = "delivery.mergers";
/// Counter: insolvent providers taken over and recapitalised by an acquirer instead of closing.
pub const DISTRESSED_SALES: &str = "delivery.distressed_sales";
/// Counter: acquisitions by private-equity platforms.
pub const PE_ACQUISITIONS: &str = "delivery.pe_acquisitions";
/// Counter (cents): purchase prices paid to sellers (leave the model).
pub const ACQUISITION_PAYMENTS: &str = "delivery.acquisition_payments";
/// Counter (cents): bad debt written off by providers.
pub const BAD_DEBT: &str = "delivery.bad_debt";
/// Counter (cents): charity care given by providers (discounts and write-offs).
pub const CHARITY_CARE: &str = "delivery.charity_care";
/// Counter (cents): profits paid out to owners.
pub const DIVIDENDS: &str = "delivery.dividends";
/// Counter: bookings refused for lack of capacity.
pub const REFUSED_NO_CAPACITY: &str = "delivery.refused_no_capacity";
/// Counter: bookings refused because payment was required.
pub const REFUSED_PAYMENT: &str = "delivery.refused_payment";
/// Counter: emergency episodes of uninsured patients treated.
pub const EMTALA_TREATED: &str = "delivery.emtala_treated";
/// Counter: contracts that failed to reach agreement in the annual round.
pub const NEGOTIATIONS_FAILED: &str = "delivery.negotiations_failed";
/// Counter: contracts negotiated in the annual round.
pub const NEGOTIATIONS: &str = "delivery.negotiations";
/// Counter (cents): surprise (out-of-network) billing above the in-network rate.
pub const SURPRISE_BILLS: &str = "delivery.surprise_bills";
/// Counter: certificate-of-need applications denied.
pub const CON_DENIED: &str = "delivery.con_denied";
/// Gauge: mean provider billing cost per episode (USD).
pub const ADMIN_PER_EPISODE: &str = "gauge.delivery.admin_cost_per_episode";
/// Gauge: capacity-weighted mean private price over the Medicare-type benchmark for hospital services.
pub const PRIVATE_TO_MEDICARE: &str = "gauge.delivery.private_to_medicare";
/// Gauge: mean operating margin of active providers (last year).
pub const MEAN_MARGIN: &str = "gauge.delivery.mean_margin";
/// Gauge: share of hospitals that belong to a system.
pub const HOSPITAL_SYSTEM_SHARE: &str = "gauge.delivery.hospital_system_share";
/// Gauge: share of providers owned by private equity.
pub const PE_SHARE: &str = "gauge.delivery.pe_share";
/// Gauge per clinician category: share of demanded FTE that can be employed.
pub const WORKFORCE_FILL: [&str; 5] = [
    "gauge.delivery.fill.pcp",
    "gauge.delivery.fill.specialist",
    "gauge.delivery.fill.surgeon",
    "gauge.delivery.fill.nppa",
    "gauge.delivery.fill.nurse",
];
/// Gauge per clinician category: mean wage (USD per year).
pub const WORKFORCE_WAGE: [&str; 5] = [
    "gauge.delivery.wage.pcp",
    "gauge.delivery.wage.specialist",
    "gauge.delivery.wage.surgeon",
    "gauge.delivery.wage.nppa",
    "gauge.delivery.wage.nurse",
];
/// Gauge: AI share of primary-care physician work, mean over regions.
pub const AI_SHARE: &str = "gauge.delivery.ai_share";

/// Counter per service line: needs refused for lack of capacity.
pub const REFUSED_BY_LINE: [&str; 26] = per_service_keys!("delivery.refused_no_capacity");
/// Counter: emergent needs diverted to another nearby provider because the first was overloaded.
pub const DIVERSIONS: &str = "delivery.emergency_diversions";

/// Counter: real facilities closed (closures weighted by what each agent represents).
pub const CLOSURES_REPRESENTED: &str = "delivery.closures_represented";
/// Gauge: real hospitals the active hospital agents stand for in the modelled market.
pub const REPRESENTED_HOSPITALS: &str = "gauge.delivery.represented_hospitals";
/// Gauge: real facilities and practices the active agents stand for in the modelled market.
pub const REPRESENTED_PROVIDERS: &str = "gauge.delivery.represented_providers";
/// Gauge: real population the modelled regions stand for.
pub const MARKET_POPULATION: &str = "gauge.delivery.market_population";
