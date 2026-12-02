# Annual US forecasts

The forecast starts from a calendar year, advances people, payers and providers through the following year, and reports which changes depend on the specified policy and economic conditions. Each information case uses the same population, random seeds and simulated history through the origin. The command checks that history for equality before returning predictions.

From the repository root, this forecasts 2019 using only 2018 policy and December economic conditions.

```sh
cargo run --release -p hs-cli -- forecast scenarios/history/us_2012_2019_aca.toml --origin 2018 --information unchanged --out forecast.json
```

| Information | Inputs for the next year |
|---|---|
| `unchanged` (default) | Existing policy and December economic rates continue. Existing health conditions, contracts, eligibility changes and prior health shocks continue to affect people. |
| `policy` | The specified federal and state policy schedules take effect. December economic rates continue. |
| `outlook` | The specified policy takes effect. A user supplies selected monthly economic assumptions. Each field starts at its December value and changes only from a specified month onward. |
| `supplied` | The specified policy, complete economic scenario and dated shocks take effect. In the historical benchmark these inputs include realized next-year economic conditions and the dated pandemic shock. |
| `all` | Runs each available case. Add `--outlook FILE` to include the partial economic outlook. |

For example, a user assessing a downturn in 2025 from the end of 2024 could put the following in `outlook.toml` and pass `--origin 2024 --outlook outlook.toml` with the later US scenario. Rates are annualized fractions. The hypothetical inputs below change unemployment in January and July and change wage growth from July.

```toml
[months."2025-01"]
unemployment_rate = 0.055

[months."2025-07"]
unemployment_rate = 0.07
wage_growth = 0.01
```

Use `scenarios/history/us_2007_2012_recession.toml` for origins 2007–2011 and `scenarios/history/us_2012_2019_aca.toml` for origins 2012–2018. Use `scenarios/history/us_2019_2023.toml` for later origins. The later scenario includes dated state expansion and child continuous eligibility through 2024. New origin years can use a dated scenario with appropriate initial population, policy and history. A historical economic path must cover the origin for partial-information forecasts and the target year for the supplied-path forecast. Additional real observations can be passed with `--observations FILE`, using the format of [us.toml](us.toml).

## What the numbers mean

The raw level reflects the microsimulation directly. The anchored structural forecast applies the simulation's one-year change to the latest observation, using differences for counts and rates and log growth for spending. If a measurement is missing at the origin, the simulation advances the most recent measurement within the simulated history to the origin. If the model has no measured anchor it returns the raw level.

The combined forecast uses a historical trend as its starting point. The trend benchmark uses the median of up to three completed annual changes, in log units for dollars. The combined forecast extrapolates spending growth directly. For rates and counts it shrinks the trend toward zero using the performance of previous trend projections over up to five completed transitions. Three informative historical changes are required. With at least three matched past transitions, constrained least squares estimates how much of the simulation's movement beyond trend has carried into observations. It uses up to five transitions ending at the origin and restricts the weight to the interval from zero to one. With less history the trend gets full weight. A policy or economic change adds the within-seed difference between the specified and unchanged simulations on the same scale. This preserves scenario responses even when the model has a biased starting level. The CSV includes the weight, raw level, structural change forecast, carry-forward, trend and paired scenario effect.

The forecast drops observations beyond the origin before using them. A separate scorer joins saved predictions to next-year observations. Each row of the headline error table uses identical years across methods. Seed ranges measure simulation variation. Forecast error also includes measurement error and incorrect assumptions about behavior, law and the economy.

## Historical evaluation

The annual job in the GitHub Actions `calibrate` workflow runs every origin from 2007 through 2023, predicting 2008 through 2024. Each origin produces predictions for its following year under four information cases. The partial economic case supplies unemployment alone from the historical monthly path. Leave every next-year input unknown to evaluate the unchanged case. To compare to the known policy schedule, use the policy case. Use the supplied case to measure the model conditional on the economic path and shocks people actually faced. Errors on observed outcomes measure predictive performance. Attributing a difference between policy paths to a real policy requires independent evidence about its counterfactual.

The panel uses revised observations. Some origin-year observations were published after the end of that year, and some structural parameters draw on later research. These are retrospective rolling forecasts. A historical as-of analysis requires release-vintage inputs, including withholding unreleased observations at the origin. Census coverage refers to the interview date, while simulated holdings are measured at year end. CMS accounts cover national spending categories beyond simulated personal care. The public payer metrics compare personal health care payments per resident, and the out-of-pocket metric excludes household premiums. The bundled tests cover service mix through dental and home health spending. Insurer entry, provider concentration, layoffs, and industry solvency need independent outcome series to validate their responses.

## Historical starting conditions

The financial crisis scenario opens in January 2006 with the July 2005 Census age and sex distribution, 2006 contiguous-US poverty guidelines and the FY2005 hospital affiliation rate. The three historical scenarios initialize full-time wages by education using the latest calendar quarter before warm-up. The scale factor divides the BLS weekly median for each education group by its Q4 2023 median, the reference period for the model's wage parameters. Both college degree groups use the published bachelor's-or-higher index. Other household and provider balance-sheet inputs retain the simulator's defaults. [Census intercensal estimates](https://www.census.gov/data/datasets/time-series/demo/popest/intercensal-2000-2010-national.html) · [BLS weekly earnings by education](https://www.bls.gov/charts/usual-weekly-earnings/usual-weekly-earnings-over-time-by-education.htm)

For 2006–2009, the economic path uses the same price, rates, output, housing, unemployment and recession series as the later scenarios. The hourly wage growth series uses production and nonsupervisory earnings until all-private annual changes become available. Stock returns use year-over-year S&P 500 monthly closes. For 2010–2012 the data reproduce the later scenario's monthly inputs exactly. The supplied case admits information about the recession's realized path. Unchanged and policy-only forecasts carry forward December conditions. The early scenario represents Medicaid and CHIP eligibility, the rescission ban and the minimum medical loss ratio. The temporary federal COBRA subsidy and the change in dependent coverage in 2010 are absent from this reconstruction. [FRED hourly earnings](https://fred.stlouisfed.org/series/AHETPI) · [S&P 500 historical closes](https://finance.yahoo.com/quote/%5EGSPC/history/) · [US Department of Labor COBRA subsidy evaluation](https://www.dol.gov/resource-library/american-recovery-and-reinvestment-act-arra-cobra-subsidy-evaluation-final-report)

## Observation sources

* Coverage comes from Census ACS HIC-4, rows 9, 11, 12, 15 and 16. The civilian noninstitutionalized population is the denominator. Individuals can report several kinds of coverage. Standard 2020 estimates are missing. Workbook SHA-256 begins `9d6d101122aad168`. [Census historical tables](https://www.census.gov/data/tables/time-series/demo/health-insurance/historical-series/hic.html) · [HIC-4 workbook](https://www2.census.gov/programs-surveys/demo/tables/health-insurance/time-series/acs/hic04_acs.xlsx)
* Nominal spending per resident comes from the CMS historical National Health Expenditure Accounts through 2024. Table 1 gives per capita national spending in row 31 and population in row 11. Table 6 provides out-of-pocket, Medicare and Medicaid personal health care spending. Tables 12 and 14 give total dental and home health spending. Each billions-of-dollars total is divided by the population in millions and multiplied by 1,000. Archive SHA-256 begins `a09ef6d3e84e25d7`. [CMS national health expenditure tables](https://www.cms.gov/data-research/statistics-trends-and-reports/national-health-expenditure-data/historical)
* All-cause mortality is age-adjusted to the 2000 US standard population, in deaths per 100,000. Values are for both sexes and all races. [NCHS earlier mortality tables](https://www.cdc.gov/nchs/data/nvsr/nvsr66/nvsr66_06_tables.pdf) · [NCHS final mortality, Table 1](https://www.cdc.gov/nchs/data/nvsr/nvsr75/nvsr75-08.pdf) · [NCHS 2024 mortality](https://www.cdc.gov/nchs/products/databriefs/db548.htm)
* The historical Medicaid continuous-enrollment requirement began in March 2020. States could resume disenrollment on April 1, 2023. The simulation spreads incumbent reviews over a year. The federal twelve-month child eligibility requirement took effect in January 2024. State-level differences in renewal timing and separate CHIP programs are approximated. [CMS unwinding guidance](https://www.medicaid.gov/federal-policy-guidance/downloads/cib010523.pdf) · [CMS child continuous eligibility](https://www.medicaid.gov/medicaid/enrollment-strategies/continuous-eligibility-medicaid-and-chip-coverage)
* Hospital counts and system affiliation come from the American Hospital Association Annual Survey. The counts use the revised historical series in TrendWatch 2020, which applies a comparable definition across the 2017 survey change. Each simulated hospital is weighted by the number of facilities it represents. The AHA definition includes contract management and diversified single-hospital systems, which the model approximates using system ownership. [Historical Table 2.1](https://www.aha.org/system/files/media/file/2020/10/TrendwatchChartbook-2020-Appendix.pdf) · [FY2019](https://www.aha.org/system/files/media/file/2021/01/Fast-Facts-2021-table-FY19-data-14jan21.pdf) · [FY2020](https://www.aha.org/system/files/media/file/2022/01/fast-facts-on-US-hospitals-2022.pdf) · [FY2021](https://annualmeeting.aha.org/system/files/media/file/2023/05/Fast-Facts-on-US-Hospitals-2023.pdf) · [FY2022](https://www.aha.org/system/files/media/file/2024/01/fast-facts-on-us-hospitals-2024-20240112.pdf) · [FY2023](https://www.aha.org/system/files/media/file/2025/01/Fast-Facts-on-US-Hospitals-2025.pdf) · [FY2024](https://www.aha.org/statistics/fast-facts-us-hospitals)
