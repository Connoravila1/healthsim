# One-year US health forecasts

Recorded health outcomes through the preceding calendar year. Forecast origins 2007, 2008, 2009, 2010, 2011, 2012, 2013, 2014, 2015, 2016, 2017, 2018, 2019, 2020, 2021, 2022, 2023. Each forecast was produced before the scorer joined the following year's observations. Values come from revised historical series.

## Mean absolute error across matched years

Every column in a row uses the same origin and target years. Share errors are percentage points, spending errors are nominal dollars per person, and mortality errors are deaths per 100,000. The raw and anchored simulation columns use the supplied policy, economy and shocks.

| Outcome | Years | Last observation | Historical trend | Raw simulation | Simulation change from observed level | Unchanged | Specified policy | Policy and unemployment | All supplied inputs | All inputs, full paired response |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| Uninsured | 13 | 1.27 | 2.23 | 6.10 | 2.09 | 1.60 | 1.50 | 1.51 | 1.50 | 1.53 |
| Employer coverage | 13 | 0.80 | 1.25 | 12.98 | 2.13 | 0.88 | 1.08 | 1.10 | 1.10 | 1.13 |
| Direct purchase | 13 | 0.72 | 1.35 | 2.71 | 1.08 | 0.91 | 0.99 | 0.99 | 0.96 | 0.98 |
| Medicaid coverage | 13 | 1.05 | 1.52 | 5.11 | 3.43 | 1.31 | 1.80 | 1.81 | 1.81 | 1.81 |
| Medicare coverage | 13 | 0.62 | 0.27 | 2.86 | 1.03 | 0.33 | 0.33 | 0.33 | 0.33 | 0.33 |
| National health spending per person | 17 | 889.76 | 275.07 | 1,983.86 | 564.64 | 286.66 | 322.59 | 314.62 | 330.46 | 326.53 |
| Out-of-pocket care spending per person | 17 | 76.72 | 39.46 | 276.29 | 139.41 | 42.94 | 52.68 | 50.35 | 52.36 | 50.78 |
| Medicare care spending per person | 17 | 192.46 | 64.14 | 290.38 | 180.79 | 66.82 | 66.70 | 67.41 | 65.63 | 66.95 |
| Medicaid care spending per person | 17 | 167.61 | 107.62 | 747.75 | 178.41 | 112.34 | 117.40 | 118.98 | 116.22 | 115.86 |
| Age-adjusted mortality | 17 | 38.70 | 50.02 | 323.41 | 87.10 | 36.11 | 37.34 | 36.99 | 33.44 | 33.68 |
| Dental spending per person | 17 | 26.29 | 18.19 | 68.20 | 33.43 | 17.06 | 21.52 | 21.29 | 23.40 | 23.31 |
| Home health spending per person | 17 | 34.42 | 9.72 | 76.24 | 29.28 | 9.75 | 10.02 | 10.14 | 10.15 | 10.38 |
| Community hospitals (facilities) | 17 | 40.29 | 55.00 | 852.57 | 225.51 | 47.95 | 49.10 | 55.37 | 50.49 | 47.40 |
| Hospitals in a system | 17 | 1.73 | 0.67 | 18.09 | 3.42 | 0.84 | 0.79 | 0.90 | 0.94 | 1.08 |
| Hospitals with operating losses | 11 | 2.83 | 4.26 | 33.82 | 10.12 | 2.97 | 4.25 | 4.42 | 4.96 | 5.73 |

## Does supplying the policy improve the forecast?

Each cell compares the absolute error with the unchanged-policy case at the same origin, for the same outcome and seeds. The policy-only comparison holds the economic outlook fixed. Outcomes in the same year can move together. These counts measure predictive value against the observed next year and do not identify the causal effect.

| Inputs supplied | Closer to observation | Farther from observation | Tied |
|---|---:|---:|---:|
| Policy only | 64 | 57 | 108 |
| Policy and unemployment | 53 | 71 | 105 |
| Policy, economy and shocks | 61 | 70 | 98 |

## National health spending and mortality by target year

Columns show the observed level followed by the forecast under each input assumption. A year without a major new law still allows existing people, insurers and providers to evolve.

| Year | Health spending observed | Unchanged | Policy | Policy and unemployment | All inputs | Mortality observed | Unchanged | Policy | Policy and unemployment | All inputs |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 2008 | 7,907.0 | 8,125.4 | 8,125.4 | 8,125.4 | 8,117.9 | 774.9 | 791.8 | 791.8 | 791.8 | 791.8 |
| 2009 | 8,132.0 | 8,544.1 | 8,544.1 | 8,544.1 | 8,544.1 | 749.6 | 775.3 | 775.3 | 775.3 | 775.3 |
| 2010 | 8,377.0 | 8,792.4 | 8,792.4 | 8,811.8 | 8,815.6 | 747.0 | 774.9 | 774.9 | 774.9 | 774.9 |
| 2011 | 8,590.0 | 8,660.4 | 8,660.4 | 8,660.4 | 8,660.4 | 741.3 | 727.5 | 727.5 | 733.8 | 727.5 |
| 2012 | 8,860.0 | 8,688.2 | 8,709.9 | 8,712.5 | 8,688.2 | 732.8 | 744.0 | 737.6 | 732.6 | 742.2 |
| 2013 | 9,024.0 | 8,886.5 | 8,888.5 | 8,886.5 | 8,886.5 | 731.9 | 734.6 | 729.7 | 729.9 | 734.3 |
| 2014 | 9,421.0 | 9,401.9 | 9,302.5 | 9,374.0 | 9,331.2 | 724.6 | 726.6 | 687.1 | 690.8 | 696.8 |
| 2015 | 9,860.0 | 9,488.7 | 9,506.3 | 9,520.0 | 9,488.7 | 733.1 | 722.1 | 727.4 | 728.6 | 741.9 |
| 2016 | 10,229.0 | 10,022.5 | 10,022.5 | 10,032.9 | 10,022.5 | 728.8 | 718.7 | 718.7 | 718.7 | 715.8 |
| 2017 | 10,582.0 | 10,688.1 | 10,688.1 | 10,736.3 | 10,720.5 | 731.9 | 732.5 | 731.3 | 732.5 | 732.5 |
| 2018 | 11,042.0 | 11,006.5 | 11,006.5 | 11,006.5 | 11,006.5 | 723.6 | 727.0 | 727.0 | 727.0 | 726.6 |
| 2019 | 11,487.0 | 11,280.1 | 11,240.2 | 11,244.5 | 11,217.0 | 715.2 | 733.5 | 733.5 | 733.5 | 733.5 |
| 2020 | 12,637.0 | 11,883.9 | 11,749.1 | 11,722.5 | 11,511.5 | 835.4 | 723.6 | 733.6 | 723.6 | 802.7 |
| 2021 | 13,137.0 | 12,431.5 | 11,964.0 | 12,026.0 | 12,052.2 | 879.7 | 715.2 | 718.9 | 702.9 | 712.8 |
| 2022 | 13,689.0 | 13,759.5 | 13,862.9 | 13,879.8 | 13,887.9 | 798.8 | 835.4 | 839.2 | 828.2 | 832.7 |
| 2023 | 14,580.0 | 14,217.2 | 14,477.6 | 14,499.1 | 14,497.5 | 750.5 | 879.7 | 879.7 | 879.7 | 879.7 |
| 2024 | 15,474.0 | 14,863.6 | 14,796.0 | 14,858.7 | 14,900.6 | 722.1 | 750.2 | 757.7 | 753.0 | 760.3 |

The headline table requires a measured anchor in the last allowed observation year. The detailed file also includes forecasts missing that measurement. Those rows advance the latest observation using the estimated trend and changes in the simulation. They use the raw simulation when no earlier observation is available. They are excluded from the matched comparison. Census omitted standard 2020 ACS coverage estimates. Seed ranges describe simulation variability. Historical macro inputs, parameter vintages and the timing of data publication limit prospective interpretation. [Methods and sources](README.md) · [All annual predictions](predictions-lagged.csv)
