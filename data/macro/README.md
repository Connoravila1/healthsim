# data/macro/

Monthly macroeconomic paths for scenarios that use
`macro_spec.mode.kind = "historical"`. **No data is committed or fetched by the
code;** put prepared files here yourself (see `py/dataprep` when it exists).
Raw downloads belong in `data/raw/` (git-ignored).

Monetary policy is **exogenous by design**: the policy rate, yields and all other
macro variables are paths read from a file or drawn from the stochastic regime
model. The Fed is not an agent and does not respond to the simulated health sector.

## CSV schema

UTF-8, comma-separated, a header row, one row per **month**, in order. The first
row applies to the simulation month given by `macro_spec.mode.start`; before it
the first row is used, after the last row the last row is used.

| column | meaning |
|---|---|
| `unemployment_rate` | fraction of the labour force (0.05 = 5%) |
| `wage_growth` | nominal wage growth, fraction per year, annualised |
| `cpi_inflation` | consumer price inflation, fraction per year, annualised |
| `medical_price_inflation` | baseline medical price inflation before market effects, fraction per year |
| `policy_rate` | central-bank policy rate, fraction per year |
| `yield_10y` | 10-year government yield, fraction per year |
| `equity_return` | equity return, fraction per year, annualised |
| `house_price_return` | house-price return, fraction per year, annualised |
| `gdp_growth` | real GDP growth, fraction per year, annualised |
| `credit_spread` | corporate credit spread, fraction per year |
| `regime` | optional: `expansion`, `recession`, `crisis` or `recovery` (default `expansion`) |

Extra columns (for example `date`) are ignored. Rates are fractions, never percents.
Record the source and transformation of each file in a sibling `<name>.md`.

State-level conditional replays use monthly seasonally adjusted BLS Local Area Unemployment Statistics. The bundled 2006–2024 table contains percentages for the fifty states and DC from FRED series formed from each postal code plus UR. To supply a historical scenario with a state path, run `python3 data/macro/state_path.py data/macro/us_2010_2024.csv KY kentucky.csv` and set its historical macro path to the generated file. The output uses the existing fractional macro format. Other national variables and scenario shocks retain their supplied paths. These are revised realized inputs, suitable for conditioning on the economy that occurred. An origin-date forecast requires an economic outlook available at that origin. [BLS state labor force data](https://www.bls.gov/lau/tables.htm) · [Kentucky source series](https://fred.stlouisfed.org/series/KYUR)

The county table contains monthly seasonally unadjusted unemployment percentages for the 2010–2019 conditional hospital studies. The Stanislaus and San Joaquin columns use individual monthly BLS county estimates as distributed by FRED. [Stanislaus series](https://fred.stlouisfed.org/series/CASTAN7URN) · [San Joaquin series](https://fred.stlouisfed.org/series/CASANJ8URN)
