# Rules for every builder agent (read before starting)

- Workspace: the repository root. Read DESIGN.md, then the rustdoc in crates/hs-core/src (start with lib.rs, care.rs, ctx.rs, rng.rs, params.rs) and crates/hs-market-api/src/lib.rs.
- Own ONLY your crate directory (and your params/ subfolder). Do not edit hs-core, hs-market-api, the root Cargo.toml, or other crates. If you need a core/API change, write it under "Requested interface changes" in your final report, and work around it locally meanwhile.
  - Exception: you may add an exact-pinned dependency to your own crate's Cargo.toml (`=x.y.z`). Prefer none.
- Builds: other agents share this workspace and target dir; cargo serializes on its lock, so a wait is normal. Use `cargo check -p <your-crate>`, `cargo test -p <your-crate>`, `cargo clippy -p <your-crate>`. Never run release builds or `--workspace` builds. Zero warnings required.
- Randomness: only via ctx.rng(StreamKind, entity, salt) / rng::stream. Health/Population/Life/Macro streams are scenario-invariant; never let a scenario-dependent decision change how many draws a health stream makes for a person-month (derive per (person, month, salt) instead of drawing sequentially from a shared RNG).
- Numbers: every empirical number goes in params/<your-area>/*.toml with `source`, `evidence` (Measured / Estimated / Assumption), and a plausible `[low, high]`. Never present a guess as measured. If unsure of a figure, grade it Assumption with a wide range and say so in `note`. Resolve params into struct fields at construction; don't call ctx.param in hot loops.
- Performance target: the whole sim should handle 200k people × 20 years in minutes. Avoid per-person heap allocation in hot paths; prefer columnar Vecs keyed by PersonId.
- Granularity: model mechanisms, not shortcuts. When you simplify, document the simplification in the module docs under "Simplifications" so it can be revisited.
- Tests: unit tests for every mechanism, plus at least one property-style test of an invariant (money conserved, no negative capacity, determinism under identical seeds).
- Do not git commit. Do not touch anything outside the workspace.
- Final report: public API summary, mechanisms implemented, simplifications, params added (with evidence grades), test results, requested interface changes.
