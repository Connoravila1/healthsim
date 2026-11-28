//! Parameters, scenarios and macro paths compiled into the binary (the `bundled` feature), for targets with
//! no file system (the browser) and for tests. Native builds keep loading from disk by default; the
//! loaders here read the same files, in the same order, so a bundled load equals a disk load.

include!(concat!(env!("OUT_DIR"), "/bundled.rs"));

/// Every bundled scenario as `(path relative to the workspace root, TOML text)`, sorted by path.
pub fn scenarios() -> &'static [(&'static str, &'static str)] {
    SCENARIOS
}

/// The text of a bundled data file. `path` matches by its trailing components, so
/// `data/macro/us_2017_2024.csv`, `./data/macro/us_2017_2024.csv` and an absolute path to it all find it.
pub fn data_file(path: &std::path::Path) -> Option<&'static str> {
    let want: Vec<_> = path.components().filter_map(|c| c.as_os_str().to_str()).collect();
    MACRO_CSV.iter().find(|(k, _)| {
        let have: Vec<&str> = k.split('/').collect();
        want.len() >= have.len() && want[want.len() - have.len()..] == have[..]
    }).map(|(_, t)| *t)
}

pub(crate) fn params() -> &'static [(&'static str, &'static str)] {
    PARAMS
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::params::ParamSet;
    use std::path::Path;

    #[test]
    fn bundled_params_equal_disk_params() {
        let disk = ParamSet::load_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../params")).unwrap();
        let bundled = ParamSet::load_bundled().unwrap();
        assert!(bundled.len() > 100);
        assert_eq!(disk.len(), bundled.len());
        assert_eq!(disk.fingerprint(), bundled.fingerprint());
    }

    #[test]
    fn every_bundled_scenario_parses_and_validates() {
        assert!(scenarios().len() >= 10);
        for (name, text) in scenarios() {
            let s = crate::scenario::Scenario::from_toml_str(text).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert!(!s.name.is_empty());
        }
    }

    #[test]
    fn data_files_match_by_trailing_components() {
        assert!(data_file(Path::new("data/macro/us_2017_2024.csv")).is_some());
        assert!(data_file(Path::new("./data/macro/us_2017_2024.csv")).is_some());
        assert!(data_file(Path::new("/x/y/data/macro/us_2017_2024.csv")).is_some());
        assert!(data_file(Path::new("data/macro/")).is_none());
        assert!(data_file(Path::new("us_2017_2024.csv")).is_none());
    }
}
