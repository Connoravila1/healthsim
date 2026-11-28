// healthsim: native desktop interface. Runs the real simulation; `--demo` uses synthetic data instead.
fn main() -> eframe::Result {
    if std::env::args().any(|a| a == "--demo") {
        return hs_app::run_native();
    }
    match hs_app::real::SimRunner::new() {
        Ok(r) => hs_app::run_native_with(Box::new(r)),
        Err(e) => {
            eprintln!("could not load the simulation parameters ({e}); starting with demo data. Run from the repository, or use --demo.");
            hs_app::run_native()
        }
    }
}
