//! General hospitals operating before a historical county simulation begins.
use std::collections::BTreeMap;
use std::sync::OnceLock;

/// Facility information supplied by the opening regulatory return.
#[derive(Debug)]
pub struct OpeningHospital {
    /// State facility identifier, stable across annual filings.
    pub facility: u32,
    /// State hospital facility planning area.
    pub area: u16,
    /// General, teaching or Medicare-certified critical-access hospital.
    pub kind: &'static str,
    /// Nonprofit, for-profit or public control.
    pub ownership: &'static str,
    /// Licensed acute beds.
    pub beds: u32,
}

/// The fiscal 2007–08 release was available in September 2009.
/// The roster reconstructs the January 2010 opening of the ACA study.
pub fn at_origin(county: Option<&str>, first_year: Option<i32>) -> &'static [OpeningHospital] {
    if first_year != Some(2010) { return &[]; }
    let Some(county) = county else { return &[]; };
    static INVENTORY: OnceLock<BTreeMap<&str, Vec<OpeningHospital>>> = OnceLock::new();
    let counties = INVENTORY.get_or_init(|| {
        let mut counties = BTreeMap::<_, Vec<_>>::new();
        for line in include_str!("../../../data/states/county_hospital_openings_2009.csv").lines().skip(1) {
            let mut f = line.split(',');
            let county = f.next().unwrap();
            let area = f.next().unwrap().parse().unwrap();
            let facility = f.next().unwrap().parse().unwrap();
            let kind = f.next().unwrap();
            let ownership = f.next().unwrap();
            let beds = f.next().unwrap().parse().unwrap();
            counties.entry(county).or_default().push(OpeningHospital { facility, area, kind, ownership, beds });
        }
        counties
    });
    counties.get(county).map_or(&[], Vec::as_slice)
}
