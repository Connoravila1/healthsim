//! General hospitals operating before a historical county simulation begins.
use crate::care::ServiceLine;
use std::collections::BTreeMap;
use std::sync::OnceLock;

/// Facility information supplied by the opening regulatory return.
#[derive(Debug)]
pub struct OpeningHospital {
    /// State facility identifier, stable across annual filings.
    pub facility: u32,
    /// State hospital facility planning area.
    pub area: u16,
    /// Residents assigned to this planning area from the last decennial census.
    pub area_residents: u32,
    /// General, teaching or Medicare-certified critical-access hospital.
    pub kind: &'static str,
    /// Nonprofit, for-profit or public control.
    pub ownership: &'static str,
    /// Licensed acute beds.
    pub beds: u32,
    /// Licensed owner in the opening state return.
    pub licensee: &'static str,
    /// Unrestricted dollars on deposit, if this facility filed operating financials.
    pub cash_usd: Option<i64>,
    /// Gross long-term debt including current maturities on the opening balance sheet.
    pub long_term_debt_usd: Option<i64>,
    /// Depreciation and rent, with the entire general-services budget added for the upper estimate.
    plant_expense_range_usd: Option<(i64, i64)>,
    report_days: u32,
    emergency_visits: Option<u32>,
    inpatient_surgeries: Option<u32>,
    outpatient_surgeries: Option<u32>,
    births: Option<u32>,
}

impl OpeningHospital {
    /// Monthly filing estimates for the full facility, using its actual reporting period.
    pub fn monthly_plant_range(&self) -> Option<(f64, f64)> {
        let (lower, upper) = self.plant_expense_range_usd?;
        let factor = 365.25 / (12.0 * f64::from(self.report_days));
        Some((lower as f64 * factor, upper as f64 * factor))
    }

    /// Reported activity per day for hospital services with a direct volume series.
    pub fn service_per_day(&self, line: ServiceLine) -> Option<f64> {
        let count = match line {
            ServiceLine::Emergency => self.emergency_visits,
            ServiceLine::InpatientSurgical => self.inpatient_surgeries,
            ServiceLine::OutpatientSurgery => self.outpatient_surgeries,
            ServiceLine::Maternity => self.births,
            _ => None,
        }?;
        Some(f64::from(count) / f64::from(self.report_days))
    }
}

/// The fiscal 2007–08 release was available in September 2009.
/// The roster reconstructs the January 2010 opening of the ACA study.
pub fn at_origin(county: Option<&str>, first_year: Option<i32>) -> &'static [OpeningHospital] {
    if first_year != Some(2010) { return &[]; }
    let Some(county) = county else { return &[]; };
    static INVENTORY: OnceLock<BTreeMap<&str, Vec<OpeningHospital>>> = OnceLock::new();
    let counties = INVENTORY.get_or_init(|| {
        let mut residents = BTreeMap::new();
        for row in include_str!("../../../data/states/county_hospital_catchments_2000.csv").lines().skip(1) {
            let mut fields = row.split(',');
            let county = fields.next().unwrap();
            let area: u16 = fields.next().unwrap().parse().unwrap();
            let count: u32 = fields.next().unwrap().parse().unwrap();
            assert!(count > 0 && residents.insert((county, area), count).is_none());
        }
        let mut counties = BTreeMap::<_, Vec<_>>::new();
        for line in include_str!("../../../data/states/county_hospital_openings_2009.csv").lines().skip(1) {
            let mut f = line.split(',');
            let county = f.next().unwrap();
            let area = f.next().unwrap().parse().unwrap();
            let facility = f.next().unwrap().parse().unwrap();
            let kind = f.next().unwrap();
            let ownership = f.next().unwrap();
            let beds = f.next().unwrap().parse().unwrap();
            let licensee = f.next().expect("opening hospital licensee");
            let cash_usd = f.next().expect("opening cash column");
            let cash_usd = (!cash_usd.is_empty()).then(|| cash_usd.parse().expect("opening hospital cash"));
            let report_days: u32 = f.next().expect("opening report days").parse().unwrap();
            assert!(report_days > 0);
            let mut volume = || {
                let field = f.next().expect("opening service count");
                (!field.is_empty()).then(|| field.parse::<u32>().unwrap())
            };
            let (emergency_visits, inpatient_surgeries, outpatient_surgeries, births) = (volume(), volume(), volume(), volume());
            let debt = f.next().expect("opening long-term debt column");
            let long_term_debt_usd = (!debt.is_empty()).then(|| debt.parse::<i64>().expect("opening long-term debt"));
            let mut expense = || {
                let v = f.next().expect("opening plant expense column");
                (!v.is_empty()).then(|| v.parse::<i64>().expect("opening plant expense"))
            };
            let plant_expense_range_usd = match (expense(), expense(), expense()) {
                (Some(depreciation), Some(leases), Some(general)) => {
                    assert!(depreciation >= 0 && leases >= 0 && general >= 0);
                    Some((depreciation + leases, depreciation + leases + general))
                }
                (None, None, None) => None,
                _ => panic!("incomplete opening plant accounts"),
            };
            assert!(f.next().is_none());
            let area_residents = residents[&(county, area)];
            counties.entry(county).or_default().push(OpeningHospital { facility, area, area_residents, kind, ownership, beds, licensee, cash_usd, long_term_debt_usd,
                plant_expense_range_usd, report_days, emergency_visits, inpatient_surgeries, outpatient_surgeries, births });
        }
        counties
    });
    counties.get(county).map_or(&[], Vec::as_slice)
}

/// A hospital market at the origin, possibly combining planning areas at small sample sizes.
#[derive(Default)]
pub struct Catchment<'a> {
    /// Census population assigned to all constituent areas.
    pub residents: u32,
    /// Every opening hospital in the constituent areas.
    pub hospitals: Vec<&'a OpeningHospital>,
}

/// Assign whole areas to available regions in descending resident count. Both population
/// synthesis and hospital seeding use this ordering, independently of realized patient volume.
pub fn catchments(opening: &[OpeningHospital], slots: usize) -> Vec<Catchment<'_>> {
    if slots == 0 { return vec![]; }
    let mut by_area = BTreeMap::<u16, Vec<_>>::new();
    for hospital in opening { by_area.entry(hospital.area).or_default().push(hospital); }
    let mut areas: Vec<_> = by_area.into_values().collect();
    areas.sort_by_key(|a| std::cmp::Reverse(a[0].area_residents));
    let mut groups = Vec::<Catchment>::new();
    for area in areas {
        let group = if groups.len() < slots {
            groups.push(Catchment::default());
            groups.last_mut().unwrap()
        } else {
            groups.iter_mut().min_by_key(|g| g.residents).unwrap()
        };
        group.residents += area[0].area_residents;
        group.hospitals.extend(area);
    }
    groups.sort_by_key(|g| std::cmp::Reverse(g.residents));
    groups
}
