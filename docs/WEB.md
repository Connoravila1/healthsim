# healthsim in the browser

[healthsim.avilalabs.org](https://healthsim.avilalabs.org/) runs the simulation in your tab. Nothing is uploaded.

## Layout

| Path on the site | Source | What |
|---|---|---|
| `/` | `web/` (`index.html`, `style.css`, `app.js`) | The public page: pick a system, see what changes for the same people, and how far to trust it. Plain HTML, no dependencies. |
| `/data/summary.json` | `web/build_data.py` | The precomputed results condensed to about 100 KiB, plus the accuracy figures from `calibration/report-latest.md` and `calibration/aca/`. |
| `/app/` | `crates/hs-app` (Trunk) | The full egui app: edit and run your own scenarios, every page and metric. |

Assemble and preview everything:

```sh
(cd crates/hs-app && trunk build --release)      # only when the app changed; writes dist/web/app
web/build.sh                                      # condenses the results and copies the page into dist/web
python3 -m http.server 8080 --directory dist/web --bind 127.0.0.1
npx wrangler deploy                               # publishes dist/web (wrangler.jsonc)
```

The page marks results computed before the financing fix of 28 November 2026 as needing to be recomputed (the
`FINANCING_FIX` constant in `web/app.js`); regenerating the bundle (below) and re-running `web/build.sh` clears it.

## What the app does

- Opens with precomputed results (fetched from `results/` beside the page): every scenario in `scenarios/` at 20,000 people, 2 runs and 20 years, run on the same
  seeds as `baseline_us` so the comparison is paired. Compare, Left behind, Money and the other result pages work at once.
- Runs your own scenarios on the page. A run advances a few months per frame (about 12 ms of work), so the page stays
  responsive; the Runs page shows a progress bar and a Cancel button. A new scenario starts at 5,000 people and 1 run.
  The web version caps a run at 10,000 people and 5 runs. The desktop app has no cap.
- Keeps the scenario you were editing, the theme and the page in the browser's local storage. Your own runs are not kept.

Not in the browser (desktop only): LLM deciders (they start a Python process), saving and opening files, the demo
comparison queue, and multi-threaded runs. The numbers are the same: with or without threads the model gives
identical results for the same scenario and seed.

The app says, quietly, in its header that the model is not yet calibrated. The two numbers in that line are
`CALIBRATION_PASSED` and `CALIBRATION_TARGETS` in `crates/hs-app/src/app.rs`; update them when `healthsim-cli calibrate` is re-run.

## Build

Install the `wasm32-unknown-unknown` target and [Trunk](https://github.com/trunk-rs/trunk). From the repository root:

```sh
cd crates/hs-app && trunk build --release     # writes dist/web/app (index.html, the wasm and its JS)
python3 -m http.server 8080 --directory dist/web --bind 127.0.0.1   # the app is at /app/
```

Serve the files over HTTP; opening `index.html` directly does not load WebAssembly. `trunk build --release=false` is the
quick debug build. Check the web target without building the bundle:

```sh
cargo check -p hs-app --target wasm32-unknown-unknown --no-default-features --features web
```

### Feature flags

| Crate | Flag | Default | Meaning |
|---|---|---|---|
| `hs-core` | `parallel` | on | rayon for the data-parallel loops; off runs them in order on one thread |
| `hs-core` | `bundled` | off | `params/`, `scenarios/` and `data/macro/*.csv` compiled in (`ParamSet::load_bundled`, `hs_core::bundled`) |
| `hs-health`, `hs-sim` | `parallel` | on | pass `hs-core/parallel` |
| `hs-llm`, `hs-market`, `hs-sim` | `llm` | on | the Python service as a child process |
| `hs-sim` | `bundled` | off | `SimRunner::bundled()` |
| `hs-app` | `desktop` | on | threads, LLM, Wayland and X11 (the `healthsim` binary needs it) |
| `hs-app` | `web` | off | the compiled-in parameters and scenarios, the results fetch, the browser entry point |

Run a test of the sequential fallback with
`cargo test -p hs-sim --no-default-features --features llm --test parallel_equivalence`.

## Regenerate the precomputed results

`healthsim-cli bundle` runs every scenario in `scenarios/` and writes `crates/hs-app/assets/results/`: an `index.json` and
one compact JSON file per scenario. Trunk copies the directory to `dist/web/app/results/`, and the page fetches the index and
then each file at startup (reference first), so it opens at once and no file nears Cloudflare's 25 MiB per-asset limit.
Run it with a release build; at the full size it takes a while (11 scenarios x 2 runs x 20,000 people x 25 simulated years):

```sh
cargo run --release -p hs-cli -- bundle scenarios --people 20000 --runs 2 --years 20 \
    --out crates/hs-app/assets/results
```

Those sizes are the defaults. `--life-histories N` sets how many life histories each run keeps (default 4; they and the
market events dominate the size). Every scenario takes `baseline_us`'s seed, so run `i` of each sees the same people,
illnesses and macro path, and any two can be compared as pairs. Market events keep their description but not the full
business model or product design, which no page reads. Expect roughly 2.5 MB per run: about 55 MB of JSON in all, which
Cloudflare serves compressed. Scenarios in `scenarios/history/` are not included. Rebuild the web bundle and re-run `web/build.sh` afterwards.

The files in the repository are an empty index so a fresh checkout builds. A quick test with a debug build and tiny sizes
(`--years 4` is the least that reaches the dated policy changes of the transition scenario):

```sh
cargo run -p hs-cli -- bundle scenarios --people 1500 --runs 1 --years 4 --out /tmp/results-test
```

Copy that directory to `dist/web/app/results` to see it in the app without touching `assets/`.

The Explore page opens a policy search if `crates/hs-app/assets/bundled_search.json` is not empty (it ships empty); make it
with `healthsim-cli search --out crates/hs-app/assets/bundled_search.json` (see `--help`) and rebuild.

## Deploy

Hosting is Cloudflare Workers Static Assets, like the other Avila Labs sites. After a release build:

```sh
npx wrangler@4 deploy --config wrangler.jsonc
```

from an authenticated checkout. `wrangler.jsonc` serves `dist/web` at `healthsim.avilalabs.org`; Cloudflare manages the
DNS record and certificate. The site is static: no server, accounts or uploads.
