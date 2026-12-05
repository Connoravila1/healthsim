# One-year US health forecasts

Recorded health outcomes through the origin. Forecast origins 2007, 2008, 2009, 2010, 2011, 2012, 2013, 2014, 2015, 2016, 2017, 2018, 2019, 2020, 2021, 2022, 2023. Each forecast was produced before the scorer joined the following year's observations. Values come from revised historical series.

## Mean absolute error across matched years

Every column in a row uses the same origin and target years. Share errors are percentage points, spending errors are nominal dollars per person, and mortality errors are deaths per 100,000. The raw and anchored simulation columns use the supplied policy, economy and shocks.

| Outcome | Years | Last observation | Historical trend | Raw simulation | Simulation change from observed level | Unchanged | Specified policy | Policy and unemployment | All supplied inputs | All inputs, full paired response |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| Uninsured | 14 | 0.67 | 0.99 | 5.31 | 1.15 | 0.72 | 0.97 | 0.96 | 0.96 | 0.96 |
| Employer coverage | 14 | 0.46 | 0.55 | 12.17 | 1.08 | 0.52 | 0.69 | 0.70 | 0.68 | 0.71 |
| Direct purchase | 14 | 0.42 | 0.60 | 2.75 | 0.73 | 0.45 | 0.70 | 0.72 | 0.67 | 0.69 |
| Medicaid coverage | 14 | 0.56 | 0.72 | 4.97 | 1.75 | 0.72 | 1.06 | 1.05 | 1.05 | 1.05 |
| Medicare coverage | 14 | 0.32 | 0.11 | 2.87 | 0.50 | 0.14 | 0.14 | 0.14 | 0.14 | 0.14 |
| National health spending per person | 17 | 459.53 | 146.88 | 2,034.95 | 305.12 | 149.83 | 163.63 | 169.87 | 179.88 | 180.23 |
| Out-of-pocket care spending per person | 17 | 44.11 | 25.74 | 231.41 | 98.01 | 28.39 | 42.68 | 38.73 | 39.78 | 40.26 |
| Medicare care spending per person | 17 | 100.33 | 37.22 | 324.51 | 93.00 | 39.18 | 39.57 | 38.40 | 39.54 | 39.22 |
| Medicaid care spending per person | 17 | 87.01 | 48.99 | 708.04 | 121.58 | 54.21 | 57.20 | 57.18 | 57.47 | 55.89 |
| Age-adjusted mortality | 17 | 23.85 | 30.31 | 301.84 | 56.86 | 21.15 | 23.05 | 22.07 | 19.45 | 20.42 |
| Dental spending per person | 17 | 15.49 | 11.89 | 69.78 | 17.39 | 11.91 | 14.89 | 14.37 | 16.03 | 16.14 |
| Home health spending per person | 17 | 17.97 | 5.26 | 79.31 | 17.34 | 5.18 | 4.86 | 4.65 | 4.56 | 4.34 |
| Community hospitals (facilities) | 17 | 25.35 | 33.29 | 994.01 | 164.76 | 31.37 | 34.54 | 38.92 | 35.96 | 53.94 |
| Hospitals in a system | 17 | 0.87 | 0.28 | 14.94 | 2.20 | 0.42 | 0.56 | 0.45 | 0.48 | 0.79 |
| Hospitals with operating losses | 11 | 2.35 | 2.78 | 19.23 | 5.80 | 2.39 | 3.21 | 4.40 | 3.80 | 3.76 |

## Does supplying the policy improve the forecast?

Each cell compares the absolute error with the unchanged-policy case at the same origin, for the same outcome and seeds. The policy-only comparison holds the economic outlook fixed. Outcomes in the same year can move together. These counts measure predictive value against the observed next year and do not identify the causal effect.

| Inputs supplied | Closer to observation | Farther from observation | Tied |
|---|---:|---:|---:|
| Policy only | 53 | 72 | 109 |
| Policy and unemployment | 59 | 66 | 109 |
| Policy, economy and shocks | 60 | 67 | 107 |

## National health spending and mortality by target year

Columns show the observed level followed by the forecast under each input assumption. A year without a major new law still allows existing people, insurers and providers to evolve.

| Year | Health spending observed | Unchanged | Policy | Policy and unemployment | All inputs | Mortality observed | Unchanged | Policy | Policy and unemployment | All inputs |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 2008 | 7,907.0 | 8,091.0 | 8,067.2 | 8,083.2 | 8,091.0 | 774.9 | 775.3 | 775.3 | 775.3 | 772.0 |
| 2009 | 8,132.0 | 8,337.9 | 8,337.9 | 8,297.0 | 8,337.9 | 749.6 | 774.9 | 767.9 | 774.9 | 766.6 |
| 2010 | 8,377.0 | 8,392.0 | 8,397.3 | 8,405.5 | 8,392.0 | 747.0 | 738.5 | 749.4 | 746.1 | 753.8 |
| 2011 | 8,590.0 | 8,649.7 | 8,649.7 | 8,649.8 | 8,649.7 | 741.3 | 745.5 | 756.9 | 745.5 | 745.5 |
| 2012 | 8,860.0 | 8,906.8 | 8,906.8 | 8,879.9 | 8,903.4 | 732.8 | 738.0 | 738.0 | 728.7 | 739.2 |
| 2013 | 9,024.0 | 8,896.0 | 8,905.1 | 8,896.0 | 8,896.0 | 731.9 | 729.7 | 729.7 | 729.7 | 729.7 |
| 2014 | 9,421.0 | 9,253.5 | 9,253.5 | 9,253.5 | 9,253.5 | 724.6 | 727.0 | 695.4 | 693.0 | 688.3 |
| 2015 | 9,860.0 | 9,717.1 | 9,717.1 | 9,717.1 | 9,717.1 | 733.1 | 721.6 | 721.6 | 721.6 | 721.6 |
| 2016 | 10,229.0 | 10,276.6 | 10,292.3 | 10,276.6 | 10,290.7 | 728.8 | 732.9 | 732.9 | 730.8 | 732.9 |
| 2017 | 10,582.0 | 10,639.0 | 10,639.0 | 10,639.0 | 10,642.0 | 731.9 | 727.4 | 727.4 | 724.8 | 727.4 |
| 2018 | 11,042.0 | 10,961.2 | 10,961.2 | 10,941.8 | 10,961.2 | 723.6 | 732.6 | 732.6 | 732.6 | 732.6 |
| 2019 | 11,487.0 | 11,431.2 | 11,378.6 | 11,375.9 | 11,431.2 | 715.2 | 723.6 | 728.1 | 725.8 | 727.5 |
| 2020 | 12,637.0 | 11,949.9 | 11,833.1 | 11,753.0 | 11,592.9 | 835.4 | 715.2 | 715.2 | 717.6 | 789.8 |
| 2021 | 13,137.0 | 13,186.3 | 12,838.4 | 12,832.0 | 12,843.1 | 879.7 | 835.4 | 831.9 | 830.8 | 821.3 |
| 2022 | 13,689.0 | 13,666.4 | 13,753.8 | 13,759.8 | 13,729.5 | 798.8 | 879.7 | 878.7 | 869.7 | 879.7 |
| 2023 | 14,580.0 | 14,264.2 | 14,478.6 | 14,486.9 | 14,382.1 | 750.5 | 759.4 | 759.4 | 759.4 | 759.4 |
| 2024 | 15,474.0 | 15,192.6 | 15,192.6 | 15,142.7 | 15,197.0 | 722.1 | 741.8 | 741.8 | 741.8 | 741.8 |

The headline table requires a measured anchor in the last allowed observation year. The detailed file also includes forecasts missing that measurement. Those rows advance the latest observation using the estimated trend and changes in the simulation. They use the raw simulation when no earlier observation is available. They are excluded from the matched comparison. Census omitted standard 2020 ACS coverage estimates. Seed ranges describe simulation variability. Historical macro inputs, parameter vintages and the timing of data publication limit prospective interpretation. [Methods and sources](README.md) · [All annual predictions](predictions.csv)
