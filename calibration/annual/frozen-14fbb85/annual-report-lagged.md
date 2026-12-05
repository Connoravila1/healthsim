# One-year US health forecasts

Recorded health outcomes through the preceding calendar year. Forecast origins 2007, 2008, 2009, 2010, 2011, 2012, 2013, 2014, 2015, 2016, 2017, 2018, 2019, 2020, 2021, 2022, 2023. Each forecast was produced before the scorer joined the following year's observations. Values come from revised historical series.

## Mean absolute error across matched years

Every column in a row uses the same origin and target years. Share errors are percentage points, spending errors are nominal dollars per person, and mortality errors are deaths per 100,000. The raw and anchored simulation columns use the supplied policy, economy and shocks.

| Outcome | Years | Last observation | Historical trend | Raw simulation | Simulation change from observed level | Unchanged | Specified policy | Policy and unemployment | All supplied inputs | All inputs, full paired response |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| Uninsured | 13 | 1.27 | 2.23 | 5.22 | 1.27 | 1.29 | 1.26 | 1.18 | 1.18 | 1.22 |
| Employer coverage | 13 | 0.80 | 1.25 | 9.16 | 2.55 | 0.90 | 1.08 | 1.10 | 1.08 | 1.16 |
| Direct purchase | 13 | 0.72 | 1.35 | 3.83 | 1.97 | 0.85 | 0.97 | 0.92 | 0.91 | 0.93 |
| Medicaid coverage | 13 | 1.05 | 1.52 | 2.64 | 2.78 | 1.36 | 1.65 | 1.66 | 1.66 | 1.67 |
| Medicare coverage | 13 | 0.62 | 0.27 | 2.87 | 1.04 | 0.33 | 0.33 | 0.33 | 0.33 | 0.33 |
| National health spending per person | 17 | 889.76 | 275.07 | 1,944.90 | 614.82 | 266.50 | 302.45 | 294.68 | 301.63 | 310.90 |
| Out-of-pocket care spending per person | 17 | 76.72 | 39.46 | 269.83 | 129.22 | 44.50 | 49.11 | 47.50 | 49.03 | 48.34 |
| Medicare care spending per person | 17 | 192.46 | 64.14 | 295.94 | 195.81 | 66.62 | 65.56 | 65.01 | 65.74 | 66.40 |
| Medicaid care spending per person | 17 | 167.61 | 107.62 | 807.36 | 195.19 | 109.03 | 115.91 | 120.03 | 115.12 | 110.66 |
| Age-adjusted mortality | 17 | 38.70 | 50.02 | 315.78 | 92.38 | 37.04 | 41.06 | 39.97 | 34.90 | 34.23 |
| Dental spending per person | 17 | 26.29 | 18.19 | 68.40 | 33.95 | 17.22 | 21.59 | 21.48 | 22.83 | 23.03 |
| Home health spending per person | 17 | 34.42 | 9.72 | 67.29 | 30.39 | 9.72 | 9.98 | 9.96 | 10.44 | 10.54 |
| Community hospitals (facilities) | 17 | 40.29 | 55.00 | 1,013.92 | 289.60 | 48.35 | 49.68 | 48.35 | 63.45 | 65.70 |
| Hospitals in a system | 17 | 1.73 | 0.67 | 17.08 | 3.76 | 0.86 | 0.87 | 0.81 | 0.96 | 1.15 |
| Hospitals with operating losses | 11 | 2.83 | 4.26 | 22.69 | 12.24 | 2.58 | 4.19 | 3.72 | 5.07 | 5.01 |

## Does supplying the policy improve the forecast?

Each cell compares the absolute error with the unchanged-policy case at the same origin, for the same outcome and seeds. The policy-only comparison holds the economic outlook fixed. Outcomes in the same year can move together. These counts measure predictive value against the observed next year and do not identify the causal effect.

| Inputs supplied | Closer to observation | Farther from observation | Tied |
|---|---:|---:|---:|
| Policy only | 65 | 72 | 92 |
| Policy and unemployment | 55 | 69 | 105 |
| Policy, economy and shocks | 54 | 75 | 100 |

## National health spending and mortality by target year

Columns show the observed level followed by the forecast under each input assumption. A year without a major new law still allows existing people, insurers and providers to evolve.

| Year | Health spending observed | Unchanged | Policy | Policy and unemployment | All inputs | Mortality observed | Unchanged | Policy | Policy and unemployment | All inputs |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 2008 | 7,907.0 | 8,125.4 | 8,125.4 | 8,125.4 | 8,125.4 | 774.9 | 791.8 | 791.8 | 791.8 | 791.8 |
| 2009 | 8,132.0 | 8,544.1 | 8,573.7 | 8,544.6 | 8,547.2 | 749.6 | 775.3 | 771.2 | 772.1 | 775.3 |
| 2010 | 8,377.0 | 8,792.4 | 8,804.7 | 8,792.4 | 8,831.9 | 747.0 | 774.9 | 774.9 | 774.9 | 774.9 |
| 2011 | 8,590.0 | 8,660.4 | 8,660.4 | 8,662.7 | 8,660.4 | 741.3 | 727.5 | 727.5 | 727.5 | 727.5 |
| 2012 | 8,860.0 | 8,848.3 | 8,848.3 | 8,848.3 | 8,848.3 | 732.8 | 744.0 | 744.0 | 748.7 | 744.0 |
| 2013 | 9,024.0 | 9,078.0 | 9,078.0 | 9,078.0 | 9,098.5 | 731.9 | 734.6 | 746.5 | 742.9 | 734.6 |
| 2014 | 9,421.0 | 9,401.9 | 9,401.9 | 9,445.1 | 9,437.0 | 724.6 | 726.6 | 674.1 | 692.1 | 684.2 |
| 2015 | 9,860.0 | 9,488.7 | 9,495.2 | 9,499.0 | 9,519.0 | 733.1 | 722.1 | 722.1 | 710.6 | 725.1 |
| 2016 | 10,229.0 | 10,022.5 | 9,999.1 | 10,022.5 | 10,022.5 | 728.8 | 718.7 | 718.8 | 722.9 | 718.7 |
| 2017 | 10,582.0 | 10,584.2 | 10,584.2 | 10,584.2 | 10,584.2 | 731.9 | 731.9 | 726.2 | 729.0 | 719.1 |
| 2018 | 11,042.0 | 11,060.0 | 11,003.7 | 11,060.0 | 11,060.0 | 723.6 | 728.7 | 728.7 | 729.0 | 731.3 |
| 2019 | 11,487.0 | 11,257.7 | 11,190.7 | 11,223.2 | 11,153.2 | 715.2 | 735.2 | 737.7 | 735.2 | 735.2 |
| 2020 | 12,637.0 | 11,883.9 | 11,780.7 | 11,777.2 | 11,524.6 | 835.4 | 723.6 | 712.4 | 723.6 | 786.0 |
| 2021 | 13,137.0 | 12,431.5 | 11,996.4 | 12,025.8 | 12,173.3 | 879.7 | 715.2 | 721.8 | 716.1 | 716.4 |
| 2022 | 13,689.0 | 13,759.5 | 13,898.8 | 13,938.7 | 13,867.0 | 798.8 | 835.4 | 835.4 | 835.4 | 835.4 |
| 2023 | 14,580.0 | 14,217.2 | 14,453.4 | 14,462.0 | 14,479.3 | 750.5 | 879.7 | 879.7 | 879.7 | 871.3 |
| 2024 | 15,474.0 | 14,863.6 | 14,840.0 | 14,863.6 | 14,863.6 | 722.1 | 763.2 | 762.6 | 763.2 | 748.0 |

The headline table requires a measured anchor in the last allowed observation year. The detailed file also includes forecasts missing that measurement. Those rows advance the latest observation using the estimated trend and changes in the simulation. They use the raw simulation when no earlier observation is available. They are excluded from the matched comparison. Census omitted standard 2020 ACS coverage estimates. Seed ranges describe simulation variability. Historical macro inputs, parameter vintages and the timing of data publication limit prospective interpretation. [Methods and sources](README.md) · [All annual predictions](predictions-lagged.csv)
