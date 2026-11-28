use hs_core::params::ParamSet;
use hs_health::HealthSystem;

#[test]
fn shipped_params_load_and_are_complete() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../params/health");
    let ps = ParamSet::load_dir(dir).expect("params/health loads and validates");
    HealthSystem::new(&ps).expect("every key the model reads is defined");
}
