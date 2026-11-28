//! With the `bundled` feature, embeds `params/`, `scenarios/` and `data/macro/*.csv` from the workspace root
//! as `include_str!` tables (see `src/bundled.rs`). Without it nothing is generated.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

fn walk(dir: &Path, ext: &str, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            walk(&p, ext, out);
        } else if p.extension().is_some_and(|x| x == ext) {
            out.push(p);
        }
    }
}

fn table(root: &Path, name: &str, dir: &str, ext: &str, recursive: bool, out: &mut String) {
    let base = root.join(dir);
    println!("cargo:rerun-if-changed={}", base.display());
    let mut files = Vec::new();
    if recursive {
        walk(&base, ext, &mut files);
    } else if let Ok(rd) = std::fs::read_dir(&base) {
        files.extend(rd.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == ext)));
    }
    // Same order as `ParamSet::load_dir`: sorted by path components.
    files.sort();
    let _ = writeln!(out, "pub(crate) static {name}: &[(&str, &str)] = &[");
    for f in files {
        let rel = f.strip_prefix(root).expect("under root").to_string_lossy().replace('\\', "/");
        let _ = writeln!(out, "    ({rel:?}, include_str!({:?})),", f.display().to_string());
    }
    out.push_str("];\n");
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let mut out = String::new();
    if std::env::var_os("CARGO_FEATURE_BUNDLED").is_some() {
        let root = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("manifest dir")).join("../..");
        table(&root, "PARAMS", "params", "toml", true, &mut out);
        table(&root, "SCENARIOS", "scenarios", "toml", true, &mut out);
        table(&root, "MACRO_CSV", "data/macro", "csv", false, &mut out);
    }
    let dest = PathBuf::from(std::env::var("OUT_DIR").expect("out dir")).join("bundled.rs");
    std::fs::write(dest, out).expect("write bundled.rs");
}
