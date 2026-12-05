# One-year US health forecasts

Recorded health outcomes through the preceding calendar year. Forecast origins 2007, 2008, 2009, 2010, 2011, 2012, 2013, 2014, 2015, 2016, 2017, 2018, 2019, 2020, 2021, 2022, 2023. Each forecast was produced before the scorer joined the following year's observations. Values come from revised historical series.

## Mean absolute error across matched years

Every column in a row uses the same origin and target years. Share errors are percentage points, spending errors are nominal dollars per person, and mortality errors are deaths per 100,000. The raw and anchored simulation columns use the supplied policy, economy and shocks.

| Outcome | Years | Last observation | Historical trend | Raw simulation | Simulation change from observed level | Unchanged | Specified policy | Policy and unemployment | All supplied inputs | All inputs, full paired response |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| Uninsured | 13 | 1.27 | 2.23 | 5.14 | 1.50 | 1.54 | 1.51 | 1.54 | 1.52 | 1.54 |
| Employer coverage | 13 | 0.80 | 1.25 | 12.11 | 1.67 | 0.93 | 1.10 | 1.15 | 1.15 | 1.18 |
| Direct purchase | 13 | 0.72 | 1.35 | 2.48 | 1.28 | 0.74 | 0.96 | 0.96 | 0.92 | 0.92 |
| Medicaid coverage | 13 | 1.05 | 1.52 | 4.83 | 3.34 | 1.33 | 1.81 | 1.80 | 1.80 | 1.80 |
| Medicare coverage | 13 | 0.62 | 0.27 | 2.91 | 1.06 | 0.33 | 0.33 | 0.33 | 0.33 | 0.33 |
| National health spending per person | 17 | 889.76 | 275.07 | 2,034.95 | 571.64 | 278.94 | 298.21 | 303.84 | 314.61 | 315.07 |
| Out-of-pocket care spending per person | 17 | 76.72 | 39.46 | 231.41 | 142.85 | 42.83 | 50.73 | 46.73 | 49.20 | 49.23 |
| Medicare care spending per person | 17 | 192.46 | 64.14 | 324.51 | 186.94 | 67.41 | 68.15 | 68.02 | 65.42 | 65.39 |
| Medicaid care spending per person | 17 | 167.61 | 107.62 | 708.04 | 161.00 | 118.58 | 123.15 | 122.65 | 122.49 | 119.46 |
| Age-adjusted mortality | 17 | 38.70 | 50.02 | 301.84 | 87.93 | 36.33 | 37.93 | 37.91 | 35.34 | 36.04 |
| Dental spending per person | 17 | 26.29 | 18.19 | 69.78 | 33.29 | 16.99 | 21.19 | 20.69 | 22.17 | 22.13 |
| Home health spending per person | 17 | 34.42 | 9.72 | 79.31 | 29.34 | 9.63 | 9.64 | 9.61 | 9.25 | 9.07 |
| Community hospitals (facilities) | 17 | 40.29 | 55.00 | 994.01 | 309.38 | 46.28 | 49.45 | 53.84 | 48.51 | 75.47 |
| Hospitals in a system | 17 | 1.73 | 0.67 | 14.94 | 3.78 | 0.85 | 1.00 | 0.88 | 0.94 | 1.11 |
| Hospitals with operating losses | 11 | 2.83 | 4.26 | 19.23 | 9.04 | 2.99 | 3.60 | 4.89 | 4.30 | 4.46 |

## Does supplying the policy improve the forecast?

Each cell compares the absolute error with the unchanged-policy case at the same origin, for the same outcome and seeds. The policy-only comparison holds the economic outlook fixed. Outcomes in the same year can move together. These counts measure predictive value against the observed next year and do not identify the causal effect.

| Inputs supplied | Closer to observation | Farther from observation | Tied |
|---|---:|---:|---:|
| Policy only | 53 | 70 | 106 |
| Policy and unemployment | 54 | 68 | 107 |
| Policy, economy and shocks | 58 | 68 | 103 |

## National health spending and mortality by target year

Columns show the observed level followed by the forecast under each input assumption. A year without a major new law still allows existing people, insurers and providers to evolve.

| Year | Health spending observed | Unchanged | Policy | Policy and unemployment | All inputs | Mortality observed | Unchanged | Policy | Policy and unemployment | All inputs |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 2008 | 7,907.0 | 8,125.4 | 8,101.5 | 8,117.5 | 8,125.4 | 774.9 | 791.8 | 791.8 | 791.8 | 788.5 |
| 2009 | 8,132.0 | 8,544.1 | 8,544.1 | 8,502.1 | 8,544.1 | 749.6 | 775.3 | 768.3 | 775.3 | 767.0 |
| 2010 | 8,377.0 | 8,792.4 | 8,797.9 | 8,806.5 | 8,792.4 | 747.0 | 774.9 | 785.8 | 782.5 | 790.2 |
| 2011 | 8,590.0 | 8,660.4 | 8,660.4 | 8,660.5 | 8,660.4 | 741.3 | 727.5 | 738.9 | 727.5 | 727.5 |
| 2012 | 8,860.0 | 8,963.6 | 8,963.6 | 8,936.6 | 8,960.3 | 732.8 | 744.0 | 744.0 | 734.7 | 745.2 |
| 2013 | 9,024.0 | 8,914.9 | 8,924.5 | 8,914.9 | 8,914.9 | 731.9 | 734.6 | 734.6 | 734.6 | 734.6 |
| 2014 | 9,421.0 | 9,401.9 | 9,401.9 | 9,401.9 | 9,401.9 | 724.6 | 726.6 | 694.9 | 692.6 | 687.9 |
| 2015 | 9,860.0 | 9,488.7 | 9,488.7 | 9,488.7 | 9,488.7 | 733.1 | 722.1 | 722.1 | 722.1 | 722.1 |
| 2016 | 10,229.0 | 10,022.5 | 10,037.8 | 10,022.5 | 10,036.2 | 728.8 | 718.7 | 718.7 | 716.6 | 718.7 |
| 2017 | 10,582.0 | 10,707.8 | 10,707.8 | 10,707.8 | 10,710.9 | 731.9 | 732.2 | 732.2 | 729.6 | 732.2 |
| 2018 | 11,042.0 | 11,091.6 | 11,091.6 | 11,071.9 | 11,091.6 | 723.6 | 727.4 | 727.4 | 727.4 | 727.4 |
| 2019 | 11,487.0 | 11,348.5 | 11,296.2 | 11,293.6 | 11,348.5 | 715.2 | 734.2 | 738.7 | 736.4 | 738.1 |
| 2020 | 12,637.0 | 11,883.9 | 11,767.7 | 11,688.1 | 11,528.9 | 835.4 | 723.6 | 723.6 | 726.0 | 798.2 |
| 2021 | 13,137.0 | 12,431.5 | 12,103.5 | 12,097.5 | 12,108.0 | 879.7 | 715.2 | 711.7 | 710.6 | 701.1 |
| 2022 | 13,689.0 | 13,759.5 | 13,847.5 | 13,853.5 | 13,823.0 | 798.8 | 835.4 | 834.4 | 825.4 | 835.4 |
| 2023 | 14,580.0 | 14,217.2 | 14,430.9 | 14,439.2 | 14,334.7 | 750.5 | 879.7 | 879.8 | 879.7 | 879.7 |
| 2024 | 15,474.0 | 14,863.6 | 14,863.6 | 14,814.7 | 14,867.9 | 722.1 | 753.0 | 753.0 | 753.0 | 753.0 |

The headline table requires a measured anchor in the last allowed observation year. The detailed file also includes forecasts missing that measurement. Those rows advance the latest observation using the estimated trend and changes in the simulation. They use the raw simulation when no earlier observation is available. They are excluded from the matched comparison. Census omitted standard 2020 ACS coverage estimates. Seed ranges describe simulation variability. Historical macro inputs, parameter vintages and the timing of data publication limit prospective interpretation. [Methods and sources](README.md) · [All annual predictions](predictions-lagged.csv)
