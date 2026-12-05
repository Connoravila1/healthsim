# US forecast validation, 2008–2024

The latest 17-origin replay at `14fbb85` got 172 of 231 nonzero directions right with all inputs, compared with 181 for historical trend and 142 for the simulator's own year-over-year change. Dated policy information improved 64 forecasts and worsened 75. The combined forecast beat both simple baselines for one of 15 outcomes. [Results by outcome and year](frozen-14fbb85/README.md)


## One-year forecasts from 17 different starting years

Each December from 2007 through 2023 begins a new forecast. Fifteen outcomes are evaluated under four information cases with three matched samples of 20,000 people. The scorer found 234 comparable outcome-years when observations were available through the origin, and 229 when publication was delayed by one year. The remaining rows include missing observations, such as the standard 2020 ACS coverage series. [Annual forecast errors and predictions](annual-report.md) · [One-year publication delay](annual-report-lagged.md) · [Simulation run](https://github.com/Connoravila1/healthsim/actions/runs/46991797563)

With outcomes available through December, the combined forecast with all the historical inputs beat both carrying the previous observation forward and extrapolating its recent trend on two of 15 outcomes, national spending and mortality. It beat carrying the observation forward on eight outcomes and improved on the unchanged-policy-and-economy forecast on four. The raw simulation beat both simple benchmarks on zero outcomes. The combined forecast starts from measured conditions, uses dated policies and shocks, and weights simulated changes using history and simulation precision. Across 17 years, its mean national spending error was $141 per resident, compared with $1,821 for the raw model and $147 for the trend. The difference of $6 versus trend is a sample result across this historical period. [Matched comparisons for all outcomes](annual-report.md)

| Forecast with measured origin outcomes | Observed | Unchanged law and economy | Specified law | Law and unemployment | Law, economy and shocks |
|---|---:|---:|---:|---:|---:|
| 2008 hospitals with operating losses | 32.10% | 29.65% | 29.65% | 29.65% | 29.65% |
| 2009 people with employer coverage | 56.60% | 58.70% | 58.60% | 58.03% | 58.20% |
| 2014 people uninsured | 11.70% | 14.50% | 9.93% | 9.85% | 9.84% |
| 2020 spending per resident | $12,637 | $11,950 | $11,808 | $11,786 | $11,536 |
| 2020 age-adjusted deaths per 100,000 | 835.4 | 715.2 | 715.2 | 715.2 | 765.9 |
| 2023 people uninsured | 7.90% | 8.00% | 8.58% | 8.54% | 8.56% |
| 2023 Medicaid coverage | 21.30% | 21.20% | 16.70% | 16.72% | 16.77% |

The financial crisis increased the share of hospitals reporting operating losses by 2.3 percentage points in 2008. The forecast missed that increase under every information case. In 2009, supplying unemployment improved the employer coverage forecast by 0.67 points relative to holding conditions fixed. In 2020 the pandemic shock explained some of the rise in mortality, and the more detailed scenario worsened the national spending forecast by $414 per resident. Each comparison uses the historical series and sources recorded in the panel. [Forecasts by year](predictions.csv) · [Methods and source tables](README.md)

For the 2023 unwinding, switching the coverage measurement from December to the person-months sampled by ACS moved the full-information uninsured forecast from 14.80% to 10.11%. Opening enrollment for people losing Medicaid and removing the broad private enrollment triggered solely by the renewal rule further reduced it to 8.56%. The Medicaid coverage rate itself is still 4.53 points below the observed value. That remaining error matters to estimates of government spending and the number of people transitioning to other coverage. [Earlier December forecast](https://github.com/Connoravila1/healthsim/actions/runs/46988301880) · [Survey measurement before changes to enrollment](https://github.com/Connoravila1/healthsim/actions/runs/46991322912) · [Final predictions](predictions.csv)

With the latest year's health observations withheld, the complete-input forecast's mean errors were $273 per resident for national spending, 1.22 points for the uninsured share, and 34.91 deaths per 100,000 for mortality. Their corresponding trend errors were $275, 2.23 points and 50.02 deaths per 100,000. This comparison uses the same publication cutoff across forecast methods. Actual releases vary by series. [Delayed-observation comparison](annual-report-lagged.md)

## Multi-year simulations from before the policy changes

The 2014–2019 replay starts measurement in 2012 and fits four coverage parameters using 2012–2013 targets. It advances the same simulated population through six post-reform years without updating it to each year's observed outcome. The best confirmed pre-reform candidate scored 14 of 48 targets. The evaluation used three seeds of 30,000 people for the post-reform years and two seeds for the separate 2019–2023 scenario. [Pre-reform fit](https://github.com/Connoravila1/healthsim/actions/runs/46987015545) · [Pre-reform scores](replay/report-2012-2013.md) · [Revised multi-year runs](https://github.com/Connoravila1/healthsim/actions/runs/46991808101)

| Multi-year check | Previous published score | Revised score on those targets | Revised score with the added measures |
|---|---:|---:|---:|
| 2014–2019 ACA replay | 52 / 175 | 49 / 175 | 49 / 178 |
| 2020–2023 pandemic and unwinding | 15 / 88 | 18 / 88 | 19 / 92 |

The additional measures cover February marketplace tax credits, premiums paid after assistance, and growth in hospital and dental spending. The separate 2019 initialization passed 26 of 75 targets. Each pass count uses the published target's tolerance. Several outcomes measure overlapping populations. [Previous replay](../aca/RESULT-2026-12-02.md) · [ACA results](replay/report-2014-2019.md) · [2019 results](replay/report-2019.md) · [Pandemic results](replay/report-2020-2023.md)

The ACA replay's mean absolute uninsured-rate error fell from 3.24 to 2.09 percentage points. The simulator still produced 11.04% uninsured in 2019 against 9.20% observed. It overpredicted marketplace enrollment at 8.54% of the population against 2.96% observed. Medicaid paid 10.09% of modeled personal health spending against the 18.51% target. Age-adjusted mortality reached 1,137 deaths per 100,000 against 715.2 observed. Small one-year errors after updating to the most recent observed level can coexist with large errors when the model runs forward for six years. [ACA results](replay/report-2014-2019.md)

In states that expanded Medicaid in January 2014, the decline in uninsurance through 2019 exceeded the decline in comparison states by 1.84 percentage points. The model predicted a 0.90-point differential. A separate within-simulation comparison follows the same people under the historical policy schedule and a policy held at December 2013. In 2019 the paired model puts uninsurance at 11.04% under the historical schedule and 20.36% under the frozen schedule. Only the historical path has observable national outcomes. [State comparisons](replay/report-2014-2019.md) · [Paired policy trajectories](replay/paired-aca.txt)

In 2020 the raw simulator predicted a 2.27% decline in total national health spending against a 10.5% observed increase. It predicted a 12.25% rise in deaths against 18.5% observed. Hospital spending rose 4.24% against 5.9%, while dental spending fell 18.20% against 2.8%. The spending accounts omit federal public health activity and pandemic provider relief. [Pandemic replay](replay/report-2020-2023.md) · [CMS 2020 spending analysis](https://www.cms.gov/newsroom/press-releases/national-health-spending-2020-increases-due-impact-covid-19-pandemic)

## Interpretation

The annual forecasts use revised data, and historical outcomes informed model development. The complete-information case supplies the subsequent economic path and any specified health shocks. The three-seed ranges quantify simulation noise. The observed errors include errors in starting conditions, behavior, policy representation and accounting definitions. Free-market reorganization, the effects of bundling life insurance with care, hospital exit during a deep recession and insurer solvency still lack independent predictive validation.

## Individual coverage and early retirement

For workers aged 55–64 with no qualifying public coverage, the early retirement calculation used an average regional silver benchmark. If the benchmark was absent, an empty market could appear fully affordable. The calculation also discounted access by half for all applicants in a market that allowed underwriting. Use each worker's cheapest qualifying individual medical offer that an active insurer will actually sell them, with the same geography, age rating, underwriting, catastrophic eligibility, exchange credit and premium rebate as the coverage decision. The policy change can affect labor supply through the existing early-retirement response. The calculation holds current household income fixed and measures the worker's own premium. A spouse's employer offer, future retirement income and differences in networks or cost sharing remain outside this calculation.

Repeat the historical annual forecasts at the same sample size and seeds, including the simple trend and carry-forward comparisons. These outcomes have been used for development. A regression test switches local supply, price, underwriting and guaranteed issue individually to verify the direction of the immediate affordability response. The historical forecast score determines whether the change improves aggregate predictions.
