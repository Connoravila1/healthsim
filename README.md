# healthsim

An agent-based simulation of a national health-care economy. Different systems run on the same synthetic population, with the same illnesses and economic shocks. The systems include current US policy, single payer, universal basic coverage, universal catastrophic coverage, a Swiss-style mandate, and free markets with and without EMTALA. Because everything else is held fixed, the differences between runs come from the system itself.

Prices, waits, products, provider entry and exit, and coverage all emerge from people, employers, insurers and providers acting on their own rules. The outputs show what each system costs, who gets left behind, and who dies from care that was delayed or never received.

**Status:** early. It runs end to end but is not yet calibrated. Treat results as illustrations of mechanisms, not forecasts.

Try it in the browser at [healthsim.avilalabs.org](https://healthsim.avilalabs.org/); how it is built and deployed is in [docs/WEB.md](docs/WEB.md).

## Layout

| Path | What |
|---|---|
| `crates/hs-core` | Shared types, parameters, randomness, policy, metrics |
| `crates/hs-health` | Disease, care needs, mortality, births |
| `crates/hs-population` | Synthetic people, households, employers, life course |
| `crates/hs-delivery` | Providers, clinicians, capacity, price bargaining |
| `crates/hs-coverage` | Insurers, public programs, employer benefits, household finance |
| `crates/hs-market` | Joins delivery and coverage; care-seeking; new enterprises |
| `crates/hs-sim`, `crates/hs-cli` | Runner, Monte Carlo, search, calibration |
| `crates/hs-app` | Desktop and web interface (egui) |
| `crates/hs-llm`, `py/llm_agent` | Optional LLM agents in place of rule-based actors |
| `params/` | Every numeric assumption, with source, evidence grade and range |
| `scenarios/` | Ready-made systems and shocks |
| [Calibration and forecasts](calibration/annual/README.md) | Rolling US forecasts for 2008–2024 and multi-year policy replays |

## Run

```sh
cargo run --release -p hs-app                     # interface
cargo run --release -p hs-cli -- run scenarios/baseline_us.toml --people 20000 --runs 4
```

[DESIGN.md](DESIGN.md) explains how the model works and why. [KNOWN_GAPS.md](KNOWN_GAPS.md) lists what it does not model yet.
