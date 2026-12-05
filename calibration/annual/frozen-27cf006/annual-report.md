# One-year US health forecasts

Recorded health outcomes through the origin. Forecast origins 2007, 2008, 2009, 2010, 2011, 2012, 2013, 2014, 2015, 2016, 2017, 2018, 2019, 2020, 2021, 2022, 2023. Each forecast was produced before the scorer joined the following year's observations. Values come from revised historical series.

## Mean absolute error across matched years

Every column in a row uses the same origin and target years. Share errors are percentage points, spending errors are nominal dollars per person, and mortality errors are deaths per 100,000. The raw and anchored simulation columns use the supplied policy, economy and shocks.

| Outcome | Years | Last observation | Historical trend | Raw simulation | Simulation change from observed level | Unchanged | Specified policy | Policy and unemployment | All supplied inputs | All inputs, full paired response |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| Uninsured | 14 | 0.67 | 0.99 | 5.36 | 1.04 | 0.75 | 0.95 | 0.93 | 0.94 | 0.93 |
| Employer coverage | 14 | 0.46 | 0.55 | 12.05 | 1.04 | 0.52 | 0.69 | 0.68 | 0.66 | 0.66 |
| Direct purchase | 14 | 0.42 | 0.60 | 2.83 | 0.71 | 0.46 | 0.72 | 0.70 | 0.66 | 0.69 |
| Medicaid coverage | 14 | 0.56 | 0.72 | 4.95 | 1.74 | 0.72 | 1.07 | 1.04 | 1.04 | 1.05 |
| Medicare coverage | 14 | 0.32 | 0.11 | 2.87 | 0.50 | 0.14 | 0.14 | 0.14 | 0.14 | 0.14 |
| National health spending per person | 17 | 459.53 | 146.88 | 2,029.93 | 304.47 | 149.31 | 162.01 | 164.34 | 182.55 | 181.33 |
| Out-of-pocket care spending per person | 17 | 44.11 | 25.74 | 226.84 | 104.83 | 28.34 | 42.61 | 38.61 | 39.67 | 39.98 |
| Medicare care spending per person | 17 | 100.33 | 37.22 | 320.71 | 91.84 | 39.19 | 39.76 | 38.86 | 40.79 | 40.65 |
| Medicaid care spending per person | 17 | 87.01 | 48.99 | 710.56 | 121.18 | 52.93 | 56.57 | 55.81 | 56.51 | 54.66 |
| Age-adjusted mortality | 17 | 23.85 | 30.31 | 302.22 | 55.88 | 21.08 | 23.89 | 21.69 | 19.34 | 21.13 |
| Dental spending per person | 17 | 15.49 | 11.89 | 69.37 | 17.64 | 11.88 | 14.80 | 14.18 | 15.92 | 16.05 |
| Home health spending per person | 17 | 17.97 | 5.26 | 78.53 | 16.80 | 5.11 | 4.88 | 4.73 | 4.69 | 4.60 |
| Community hospitals (facilities) | 17 | 25.35 | 33.29 | 967.86 | 161.57 | 31.04 | 34.80 | 37.55 | 47.74 | 55.31 |
| Hospitals in a system | 17 | 0.87 | 0.28 | 14.88 | 2.25 | 0.42 | 0.58 | 0.50 | 0.62 | 0.81 |
| Hospitals with operating losses | 11 | 2.35 | 2.78 | 19.65 | 6.87 | 2.37 | 3.61 | 4.53 | 4.24 | 4.61 |

## Does supplying the policy improve the forecast?

Each cell compares the absolute error with the unchanged-policy case at the same origin, for the same outcome and seeds. The policy-only comparison holds the economic outlook fixed. Outcomes in the same year can move together. These counts measure predictive value against the observed next year and do not identify the causal effect.

| Inputs supplied | Closer to observation | Farther from observation | Tied |
|---|---:|---:|---:|
| Policy only | 57 | 78 | 99 |
| Policy and unemployment | 63 | 65 | 106 |
| Policy, economy and shocks | 59 | 75 | 100 |

## National health spending and mortality by target year

Columns show the observed level followed by the forecast under each input assumption. A year without a major new law still allows existing people, insurers and providers to evolve.

| Year | Health spending observed | Unchanged | Policy | Policy and unemployment | All inputs | Mortality observed | Unchanged | Policy | Policy and unemployment | All inputs |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 2008 | 7,907.0 | 8,091.0 | 8,067.2 | 8,083.2 | 8,091.0 | 774.9 | 775.3 | 775.3 | 775.3 | 772.0 |
| 2009 | 8,132.0 | 8,337.9 | 8,337.9 | 8,297.0 | 8,337.9 | 749.6 | 774.9 | 767.9 | 774.9 | 766.6 |
| 2010 | 8,377.0 | 8,392.0 | 8,392.0 | 8,392.0 | 8,392.0 | 747.0 | 738.5 | 747.9 | 753.3 | 738.5 |
| 2011 | 8,590.0 | 8,621.2 | 8,621.2 | 8,625.4 | 8,621.5 | 741.3 | 745.5 | 755.4 | 745.5 | 745.5 |
| 2012 | 8,860.0 | 8,863.0 | 8,862.0 | 8,850.9 | 8,863.0 | 732.8 | 738.0 | 738.0 | 732.5 | 739.2 |
| 2013 | 9,024.0 | 8,845.2 | 8,884.4 | 8,876.5 | 8,854.3 | 731.9 | 729.7 | 729.7 | 729.7 | 729.7 |
| 2014 | 9,421.0 | 9,253.5 | 9,253.5 | 9,253.5 | 9,253.5 | 724.6 | 727.0 | 694.7 | 701.2 | 689.5 |
| 2015 | 9,860.0 | 9,717.1 | 9,729.4 | 9,717.1 | 9,717.1 | 733.1 | 721.6 | 721.6 | 721.6 | 721.6 |
| 2016 | 10,229.0 | 10,286.8 | 10,322.2 | 10,286.8 | 10,341.5 | 728.8 | 733.1 | 722.1 | 726.5 | 722.9 |
| 2017 | 10,582.0 | 10,654.1 | 10,654.1 | 10,619.9 | 10,654.1 | 731.9 | 727.6 | 715.9 | 727.6 | 726.5 |
| 2018 | 11,042.0 | 10,971.4 | 10,953.3 | 10,965.1 | 10,971.4 | 723.6 | 732.4 | 740.2 | 738.5 | 732.4 |
| 2019 | 11,487.0 | 11,433.8 | 11,389.0 | 11,409.9 | 11,416.7 | 715.2 | 723.6 | 723.6 | 723.6 | 723.6 |
| 2020 | 12,637.0 | 11,949.9 | 11,833.1 | 11,753.0 | 11,592.9 | 835.4 | 715.2 | 715.2 | 717.6 | 789.8 |
| 2021 | 13,137.0 | 13,186.3 | 12,838.4 | 12,832.0 | 12,843.1 | 879.7 | 835.4 | 831.9 | 830.8 | 821.3 |
| 2022 | 13,689.0 | 13,666.4 | 13,753.8 | 13,759.8 | 13,729.5 | 798.8 | 879.7 | 878.7 | 869.7 | 879.7 |
| 2023 | 14,580.0 | 14,264.2 | 14,478.6 | 14,486.9 | 14,381.5 | 750.5 | 759.4 | 759.4 | 759.4 | 759.4 |
| 2024 | 15,474.0 | 15,192.6 | 15,192.6 | 15,141.3 | 15,192.6 | 722.1 | 740.9 | 741.3 | 740.9 | 740.9 |

The headline table requires a measured anchor in the last allowed observation year. The detailed file also includes forecasts missing that measurement. Those rows advance the latest observation using the estimated trend and changes in the simulation. They use the raw simulation when no earlier observation is available. They are excluded from the matched comparison. Census omitted standard 2020 ACS coverage estimates. Seed ranges describe simulation variability. Historical macro inputs, parameter vintages and the timing of data publication limit prospective interpretation. [Methods and sources](README.md) · [All annual predictions](predictions.csv)
