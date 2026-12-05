# One-year US health forecasts

Recorded health outcomes through the origin. Forecast origins 2007, 2008, 2009, 2010, 2011, 2012, 2013, 2014, 2015, 2016, 2017, 2018, 2019, 2020, 2021, 2022, 2023. Each forecast was produced before the scorer joined the following year's observations. Values come from revised historical series.

## Mean absolute error across matched years

Every column in a row uses the same origin and target years. Share errors are percentage points, spending errors are nominal dollars per person, and mortality errors are deaths per 100,000. The raw and anchored simulation columns use the supplied policy, economy and shocks.

| Outcome | Years | Last observation | Historical trend | Raw simulation | Simulation change from observed level | Unchanged | Specified policy | Policy and unemployment | All supplied inputs | All inputs, full paired response |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| Uninsured | 14 | 0.67 | 0.99 | 6.19 | 1.41 | 0.75 | 0.89 | 0.87 | 0.89 | 0.93 |
| Employer coverage | 14 | 0.46 | 0.55 | 12.98 | 1.41 | 0.52 | 0.69 | 0.67 | 0.67 | 0.68 |
| Direct purchase | 14 | 0.42 | 0.60 | 2.88 | 0.64 | 0.56 | 0.65 | 0.66 | 0.63 | 0.64 |
| Medicaid coverage | 14 | 0.56 | 0.72 | 5.24 | 1.80 | 0.70 | 1.07 | 1.06 | 1.06 | 1.07 |
| Medicare coverage | 14 | 0.32 | 0.11 | 2.82 | 0.49 | 0.14 | 0.14 | 0.14 | 0.14 | 0.14 |
| National health spending per person | 17 | 459.53 | 146.88 | 1,983.86 | 293.82 | 149.54 | 178.59 | 171.56 | 186.11 | 185.25 |
| Out-of-pocket care spending per person | 17 | 44.11 | 25.74 | 276.29 | 99.62 | 29.86 | 46.59 | 44.25 | 44.70 | 43.29 |
| Medicare care spending per person | 17 | 100.33 | 37.22 | 290.38 | 89.68 | 38.58 | 39.60 | 40.22 | 39.02 | 40.53 |
| Medicaid care spending per person | 17 | 87.01 | 48.99 | 747.75 | 151.05 | 51.24 | 58.77 | 59.93 | 57.19 | 58.56 |
| Age-adjusted mortality | 17 | 23.85 | 30.31 | 323.41 | 55.29 | 21.04 | 22.76 | 23.66 | 17.97 | 18.14 |
| Dental spending per person | 17 | 15.49 | 11.89 | 68.20 | 16.84 | 11.74 | 14.50 | 14.23 | 16.10 | 15.97 |
| Home health spending per person | 17 | 17.97 | 5.26 | 76.24 | 18.59 | 5.24 | 4.79 | 4.79 | 4.95 | 5.30 |
| Community hospitals (facilities) | 17 | 25.35 | 33.29 | 852.57 | 116.20 | 31.71 | 32.86 | 35.75 | 35.54 | 44.64 |
| Hospitals in a system | 17 | 0.87 | 0.28 | 18.09 | 1.82 | 0.39 | 0.35 | 0.48 | 0.48 | 0.70 |
| Hospitals with operating losses | 11 | 2.35 | 2.78 | 33.82 | 7.50 | 2.35 | 3.53 | 3.54 | 3.86 | 4.67 |

## Does supplying the policy improve the forecast?

Each cell compares the absolute error with the unchanged-policy case at the same origin, for the same outcome and seeds. The policy-only comparison holds the economic outlook fixed. Outcomes in the same year can move together. These counts measure predictive value against the observed next year and do not identify the causal effect.

| Inputs supplied | Closer to observation | Farther from observation | Tied |
|---|---:|---:|---:|
| Policy only | 60 | 66 | 108 |
| Policy and unemployment | 52 | 74 | 108 |
| Policy, economy and shocks | 59 | 70 | 105 |

## National health spending and mortality by target year

Columns show the observed level followed by the forecast under each input assumption. A year without a major new law still allows existing people, insurers and providers to evolve.

| Year | Health spending observed | Unchanged | Policy | Policy and unemployment | All inputs | Mortality observed | Unchanged | Policy | Policy and unemployment | All inputs |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 2008 | 7,907.0 | 8,091.0 | 8,091.0 | 8,091.0 | 8,083.5 | 774.9 | 775.3 | 775.3 | 775.3 | 775.3 |
| 2009 | 8,132.0 | 8,337.9 | 8,337.9 | 8,337.9 | 8,337.9 | 749.6 | 774.9 | 774.9 | 774.9 | 774.9 |
| 2010 | 8,377.0 | 8,392.0 | 8,392.0 | 8,410.6 | 8,414.2 | 747.0 | 738.5 | 738.5 | 738.5 | 738.5 |
| 2011 | 8,590.0 | 8,508.5 | 8,508.5 | 8,508.5 | 8,508.5 | 741.3 | 745.5 | 745.5 | 751.9 | 745.5 |
| 2012 | 8,860.0 | 8,772.5 | 8,794.6 | 8,796.9 | 8,772.5 | 732.8 | 738.0 | 731.6 | 726.6 | 736.2 |
| 2013 | 9,024.0 | 8,961.0 | 8,963.4 | 8,961.0 | 8,961.0 | 731.9 | 729.7 | 724.7 | 724.9 | 729.4 |
| 2014 | 9,421.0 | 9,253.5 | 9,155.6 | 9,226.0 | 9,183.8 | 724.6 | 727.0 | 687.5 | 691.2 | 697.3 |
| 2015 | 9,860.0 | 9,717.1 | 9,735.1 | 9,749.1 | 9,717.1 | 733.1 | 721.6 | 726.9 | 728.1 | 741.4 |
| 2016 | 10,229.0 | 10,274.8 | 10,274.8 | 10,285.4 | 10,274.8 | 728.8 | 732.9 | 732.9 | 732.9 | 730.0 |
| 2017 | 10,582.0 | 10,593.2 | 10,593.2 | 10,640.9 | 10,625.3 | 731.9 | 727.7 | 726.6 | 727.7 | 727.7 |
| 2018 | 11,042.0 | 10,924.7 | 10,924.7 | 10,924.7 | 10,924.7 | 723.6 | 732.2 | 732.2 | 732.2 | 731.9 |
| 2019 | 11,487.0 | 11,422.6 | 11,382.2 | 11,386.7 | 11,358.8 | 715.2 | 724.2 | 724.2 | 724.2 | 724.2 |
| 2020 | 12,637.0 | 11,949.9 | 11,814.4 | 11,787.6 | 11,575.4 | 835.4 | 715.2 | 725.2 | 715.2 | 794.3 |
| 2021 | 13,137.0 | 13,186.3 | 12,690.4 | 12,756.2 | 12,784.0 | 879.7 | 835.4 | 839.1 | 823.1 | 833.0 |
| 2022 | 13,689.0 | 13,666.4 | 13,769.1 | 13,785.8 | 13,793.9 | 798.8 | 879.7 | 883.5 | 872.5 | 877.0 |
| 2023 | 14,580.0 | 14,264.2 | 14,525.5 | 14,547.1 | 14,545.4 | 750.5 | 760.9 | 760.9 | 760.9 | 760.9 |
| 2024 | 15,474.0 | 15,192.6 | 15,123.6 | 15,187.6 | 15,230.5 | 722.1 | 738.4 | 745.9 | 741.2 | 748.5 |

The headline table requires a measured anchor in the last allowed observation year. The detailed file also includes forecasts missing that measurement. Those rows advance the latest observation using the estimated trend and changes in the simulation. They use the raw simulation when no earlier observation is available. They are excluded from the matched comparison. Census omitted standard 2020 ACS coverage estimates. Seed ranges describe simulation variability. Historical macro inputs, parameter vintages and the timing of data publication limit prospective interpretation. [Methods and sources](README.md) · [All annual predictions](predictions.csv)
