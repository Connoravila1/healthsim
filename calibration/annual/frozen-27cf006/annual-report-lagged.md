# One-year US health forecasts

Recorded health outcomes through the preceding calendar year. Forecast origins 2007, 2008, 2009, 2010, 2011, 2012, 2013, 2014, 2015, 2016, 2017, 2018, 2019, 2020, 2021, 2022, 2023. Each forecast was produced before the scorer joined the following year's observations. Values come from revised historical series.

## Mean absolute error across matched years

Every column in a row uses the same origin and target years. Share errors are percentage points, spending errors are nominal dollars per person, and mortality errors are deaths per 100,000. The raw and anchored simulation columns use the supplied policy, economy and shocks.

| Outcome | Years | Last observation | Historical trend | Raw simulation | Simulation change from observed level | Unchanged | Specified policy | Policy and unemployment | All supplied inputs | All inputs, full paired response |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| Uninsured | 13 | 1.27 | 2.23 | 5.19 | 1.44 | 1.56 | 1.52 | 1.53 | 1.51 | 1.52 |
| Employer coverage | 13 | 0.80 | 1.25 | 11.98 | 1.62 | 0.93 | 1.07 | 1.12 | 1.13 | 1.12 |
| Direct purchase | 13 | 0.72 | 1.35 | 2.57 | 1.32 | 0.75 | 0.98 | 0.95 | 0.92 | 0.94 |
| Medicaid coverage | 13 | 1.05 | 1.52 | 4.81 | 3.32 | 1.33 | 1.80 | 1.80 | 1.80 | 1.80 |
| Medicare coverage | 13 | 0.62 | 0.27 | 2.91 | 1.05 | 0.33 | 0.33 | 0.33 | 0.33 | 0.33 |
| National health spending per person | 17 | 889.76 | 275.07 | 2,029.93 | 570.09 | 282.20 | 295.97 | 302.55 | 316.37 | 317.32 |
| Out-of-pocket care spending per person | 17 | 76.72 | 39.46 | 226.84 | 136.39 | 43.08 | 49.76 | 46.91 | 48.30 | 48.98 |
| Medicare care spending per person | 17 | 192.46 | 64.14 | 320.71 | 187.84 | 67.46 | 69.07 | 67.84 | 66.50 | 66.24 |
| Medicaid care spending per person | 17 | 167.61 | 107.62 | 710.56 | 158.37 | 118.47 | 122.78 | 121.99 | 121.52 | 119.16 |
| Age-adjusted mortality | 17 | 38.70 | 50.02 | 302.22 | 85.47 | 36.26 | 39.38 | 38.38 | 34.65 | 36.09 |
| Dental spending per person | 17 | 26.29 | 18.19 | 69.37 | 32.97 | 16.94 | 21.09 | 20.44 | 22.10 | 22.12 |
| Home health spending per person | 17 | 34.42 | 9.72 | 78.53 | 28.16 | 9.54 | 9.64 | 9.68 | 9.38 | 9.36 |
| Community hospitals (facilities) | 17 | 40.29 | 55.00 | 967.86 | 295.37 | 46.15 | 49.90 | 52.65 | 58.98 | 73.96 |
| Hospitals in a system | 17 | 1.73 | 0.67 | 14.88 | 3.75 | 0.87 | 0.99 | 0.83 | 0.98 | 1.12 |
| Hospitals with operating losses | 11 | 2.83 | 4.26 | 19.65 | 11.23 | 2.98 | 3.91 | 5.04 | 4.74 | 5.26 |

## Does supplying the policy improve the forecast?

Each cell compares the absolute error with the unchanged-policy case at the same origin, for the same outcome and seeds. The policy-only comparison holds the economic outlook fixed. Outcomes in the same year can move together. These counts measure predictive value against the observed next year and do not identify the causal effect.

| Inputs supplied | Closer to observation | Farther from observation | Tied |
|---|---:|---:|---:|
| Policy only | 57 | 76 | 96 |
| Policy and unemployment | 59 | 66 | 104 |
| Policy, economy and shocks | 62 | 71 | 96 |

## National health spending and mortality by target year

Columns show the observed level followed by the forecast under each input assumption. A year without a major new law still allows existing people, insurers and providers to evolve.

| Year | Health spending observed | Unchanged | Policy | Policy and unemployment | All inputs | Mortality observed | Unchanged | Policy | Policy and unemployment | All inputs |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 2008 | 7,907.0 | 8,125.4 | 8,101.5 | 8,117.5 | 8,125.4 | 774.9 | 791.8 | 791.8 | 791.8 | 788.5 |
| 2009 | 8,132.0 | 8,544.1 | 8,544.1 | 8,502.1 | 8,544.1 | 749.6 | 775.3 | 768.3 | 775.3 | 767.0 |
| 2010 | 8,377.0 | 8,792.4 | 8,792.4 | 8,792.4 | 8,792.4 | 747.0 | 774.9 | 784.2 | 789.7 | 774.9 |
| 2011 | 8,590.0 | 8,660.4 | 8,660.4 | 8,664.5 | 8,660.8 | 741.3 | 727.5 | 737.3 | 727.5 | 727.5 |
| 2012 | 8,860.0 | 8,912.1 | 8,911.0 | 8,899.9 | 8,912.1 | 732.8 | 744.0 | 744.0 | 738.6 | 745.2 |
| 2013 | 9,024.0 | 8,841.3 | 8,880.6 | 8,872.6 | 8,849.8 | 731.9 | 734.6 | 734.6 | 734.6 | 734.6 |
| 2014 | 9,421.0 | 9,401.9 | 9,401.9 | 9,401.9 | 9,401.9 | 724.6 | 726.6 | 694.3 | 700.7 | 689.1 |
| 2015 | 9,860.0 | 9,488.7 | 9,500.8 | 9,488.7 | 9,488.7 | 733.1 | 722.1 | 722.1 | 722.1 | 722.1 |
| 2016 | 10,229.0 | 10,022.5 | 10,057.0 | 10,022.5 | 10,075.8 | 728.8 | 718.7 | 707.7 | 712.2 | 708.5 |
| 2017 | 10,582.0 | 10,730.0 | 10,730.0 | 10,695.6 | 10,730.0 | 731.9 | 732.5 | 720.8 | 732.5 | 731.4 |
| 2018 | 11,042.0 | 11,113.9 | 11,095.7 | 11,107.6 | 11,113.9 | 723.6 | 727.2 | 735.1 | 733.3 | 727.2 |
| 2019 | 11,487.0 | 11,359.6 | 11,315.1 | 11,335.8 | 11,342.6 | 715.2 | 733.8 | 733.8 | 733.8 | 733.8 |
| 2020 | 12,637.0 | 11,883.9 | 11,767.7 | 11,688.1 | 11,528.9 | 835.4 | 723.6 | 723.6 | 726.0 | 798.2 |
| 2021 | 13,137.0 | 12,431.5 | 12,103.5 | 12,097.5 | 12,108.0 | 879.7 | 715.2 | 711.7 | 710.6 | 701.1 |
| 2022 | 13,689.0 | 13,759.5 | 13,847.5 | 13,853.5 | 13,823.0 | 798.8 | 835.4 | 834.4 | 825.4 | 835.4 |
| 2023 | 14,580.0 | 14,217.2 | 14,430.9 | 14,439.2 | 14,334.1 | 750.5 | 879.7 | 879.8 | 879.7 | 879.7 |
| 2024 | 15,474.0 | 14,863.6 | 14,863.6 | 14,813.3 | 14,863.6 | 722.1 | 752.1 | 752.5 | 752.1 | 752.1 |

The headline table requires a measured anchor in the last allowed observation year. The detailed file also includes forecasts missing that measurement. Those rows advance the latest observation using the estimated trend and changes in the simulation. They use the raw simulation when no earlier observation is available. They are excluded from the matched comparison. Census omitted standard 2020 ACS coverage estimates. Seed ranges describe simulation variability. Historical macro inputs, parameter vintages and the timing of data publication limit prospective interpretation. [Methods and sources](README.md) · [All annual predictions](predictions-lagged.csv)
