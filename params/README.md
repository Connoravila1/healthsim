# params/

Every numeric assumption in healthsim lives in this directory, in TOML files,
with a source and an evidence grade. Code must not contain modelling numbers:
it asks the parameter registry (`hs_core::params::ParamSet`) by key.

## The rule

**Never invent a precise-looking number.** If there is no good source, mark the
entry `evidence = "assumption"`, say `source = "none; guess"`, and give a
**wide** `[low, high]` range. A parameter graded `assumption` must have
`low < high`. Sensitivity analysis sweeps every parameter that has a range, so
an honest wide range is how an unknown shows up in the results.

## Schema

Files are `params/**/*.toml` (any depth, any file names; one file per domain is
the convention: `sim.toml`, `health_cancer.toml`, `market_providers.toml`, ...).
Each file is a list of `[[param]]` tables:

```toml
[[param]]
key      = "sim.discount_rate_annual"   # unique, dotted, lower_snake_case segments
value    = 0.03                         # default used when a scenario does not override it
low      = 0.0                          # lowest plausible value (sweep lower bound)
high     = 0.07                         # highest plausible value (sweep upper bound)
unit     = "fraction per year"          # free text, always fill it in
source   = "Neumann et al., JAMA 2016 (Second Panel on Cost-Effectiveness)"
evidence = "measured"                   # measured | estimated | assumption
note     = "Anything needed to interpret the number"   # optional
```

| field | meaning |
|---|---|
| `key` | Globally unique. Prefix by domain: `sim.`, `health.<condition>.`, `market.`, `econ.`, `us_policy.`. |
| `value` | The default. Must satisfy `low <= value <= high`. |
| `low`, `high` | Plausible range. Equal only for true constants (statutory numbers). |
| `unit` | What the number is measured in. Money is in **dollars** here unless the unit says otherwise (the engine converts to cents). |
| `source` | A citation a reader can find, or `"none; guess"`. |
| `evidence` | `measured`: the published number for this very quantity. `estimated`: derived or fitted from related data. `assumption`: a guess. |
| `note` | Caveats, population, year, transformations applied. |

## Evidence grades in practice

* `measured`: a statute (Medicare eligibility at 65), a published statistic for
  the same population and definition.
* `estimated`: a published number adapted to the model (rescaled, a different
  age range, output of calibration). Say what was done in `note`.
* `assumption`: everything else. Prefer a range that spans "plausibly
  everything"; the sensitivity analysis will say whether it matters.

## Scenario overrides

A scenario file may set `[param_overrides]` (`key = value`). Overrides must be
for known keys and within `[low, high]`; widen the range here if an experiment
needs to go beyond it. Overrides are recorded in the run manifest.

## Checking

`cargo test -p hs-core` loads this whole directory and fails on a duplicate
key, a value outside its range, a missing source, or an `assumption` without a
range.

## Data sources to use when filling employer and employment parameters

Not fetched by the code; cite them in `source`. Employer-side numbers (who offers coverage,
how much employers contribute, how much is self-funded) are `estimated` or `assumption`
until fitted to these:

* **Census SUSB** (Statistics of US Businesses): firm counts and employment by firm size and
  industry. Builds the employer size and industry distribution.
* **KFF Employer Health Benefits Survey** (annual): offer rates by firm size, premiums,
  worker and employer contribution shares, self-funded share, plan types, waiting periods.
* **MEPS-Insurance Component** (AHRQ): establishment-level offer, eligibility and take-up
  rates, premiums and contributions by size and industry.
* **BLS National Compensation Survey**: benefits access and participation by occupation,
  wages and hours, union status.
