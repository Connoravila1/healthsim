# One-year US health forecasts

Recorded health outcomes through the preceding calendar year. Forecast origins 2007, 2008, 2009, 2010, 2011, 2012, 2013, 2014, 2015, 2016, 2017, 2018, 2019, 2020, 2021, 2022, 2023. Each forecast was produced before the scorer joined the following year's observations. Values come from revised historical series.

## Mean absolute error across matched years

Every column in a row uses the same origin and target years. Share errors are percentage points, spending errors are nominal dollars per person, and mortality errors are deaths per 100,000. The raw and anchored simulation columns use the supplied policy, economy and shocks.

| Outcome | Years | Last observation | Historical trend | Raw simulation | Simulation change from observed level | Unchanged | Specified policy | Policy and unemployment | All supplied inputs | All inputs, full paired response |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| Uninsured | 13 | 1.27 | 2.23 | 4.00 | 1.48 | 1.51 | 1.37 | 1.38 | 1.40 | 1.40 |
| Employer coverage | 13 | 0.80 | 1.25 | 7.41 | 1.84 | 0.86 | 1.25 | 1.25 | 1.23 | 1.31 |
| Direct purchase | 13 | 0.72 | 1.35 | 6.28 | 2.69 | 0.86 | 0.84 | 0.85 | 0.92 | 0.96 |
| Medicaid coverage | 13 | 1.05 | 1.52 | 2.07 | 2.63 | 1.33 | 1.61 | 1.62 | 1.59 | 1.61 |
| Medicare coverage | 13 | 0.62 | 0.27 | 3.11 | 0.98 | 0.33 | 0.33 | 0.33 | 0.33 | 0.33 |
| National health spending per person | 17 | 889.76 | 275.07 | 1,924.47 | 610.53 | 274.06 | 293.83 | 295.20 | 307.07 | 310.84 |
| Out-of-pocket care spending per person | 17 | 76.72 | 39.46 | 272.06 | 113.42 | 44.50 | 52.97 | 47.83 | 51.78 | 55.83 |
| Medicare care spending per person | 17 | 192.46 | 64.14 | 289.47 | 166.95 | 67.61 | 68.54 | 69.23 | 67.62 | 69.09 |
| Medicaid care spending per person | 17 | 167.61 | 107.62 | 842.69 | 198.51 | 103.26 | 108.80 | 109.54 | 103.77 | 104.40 |
| Age-adjusted mortality | 17 | 38.70 | 50.02 | 314.79 | 86.82 | 36.23 | 37.03 | 38.41 | 35.11 | 36.89 |
| Dental spending per person | 17 | 26.29 | 18.19 | 62.95 | 33.88 | 17.16 | 21.78 | 21.07 | 22.69 | 22.52 |
| Home health spending per person | 17 | 34.42 | 9.72 | 74.13 | 28.25 | 9.70 | 10.02 | 10.17 | 11.06 | 11.24 |
| Community hospitals (facilities) | 17 | 40.29 | 55.00 | 968.41 | 294.81 | 45.33 | 46.11 | 46.11 | 49.67 | 67.61 |
| Hospitals in a system | 17 | 1.73 | 0.67 | 16.59 | 3.53 | 0.86 | 0.92 | 0.91 | 0.93 | 1.17 |
| Hospitals with operating losses | 11 | 2.83 | 4.26 | 19.15 | 14.67 | 2.82 | 4.44 | 4.85 | 4.90 | 5.26 |

## Does supplying the policy improve the forecast?

Each cell compares the absolute error with the unchanged-policy case at the same origin, for the same outcome and seeds. The policy-only comparison holds the economic outlook fixed. Outcomes in the same year can move together. These counts measure predictive value against the observed next year and do not identify the causal effect.

| Inputs supplied | Closer to observation | Farther from observation | Tied |
|---|---:|---:|---:|
| Policy only | 56 | 70 | 103 |
| Policy and unemployment | 67 | 75 | 87 |
| Policy, economy and shocks | 54 | 79 | 96 |

## National health spending and mortality by target year

Columns show the observed level followed by the forecast under each input assumption. A year without a major new law still allows existing people, insurers and providers to evolve.

| Year | Health spending observed | Unchanged | Policy | Policy and unemployment | All inputs | Mortality observed | Unchanged | Policy | Policy and unemployment | All inputs |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 2008 | 7,907.0 | 8,125.4 | 8,125.4 | 8,125.4 | 8,063.4 | 774.9 | 791.8 | 791.8 | 791.8 | 791.8 |
| 2009 | 8,132.0 | 8,544.1 | 8,514.1 | 8,544.1 | 8,544.1 | 749.6 | 775.3 | 776.5 | 788.7 | 775.3 |
| 2010 | 8,377.0 | 8,792.4 | 8,799.2 | 8,792.4 | 8,859.5 | 747.0 | 774.9 | 774.9 | 774.9 | 774.9 |
| 2011 | 8,590.0 | 8,660.4 | 8,660.4 | 8,652.6 | 8,651.4 | 741.3 | 727.5 | 733.5 | 734.2 | 727.5 |
| 2012 | 8,860.0 | 8,889.4 | 8,899.7 | 8,889.4 | 8,888.0 | 732.8 | 744.0 | 735.5 | 731.5 | 740.8 |
| 2013 | 9,024.0 | 9,062.2 | 9,062.2 | 9,062.2 | 9,068.6 | 731.9 | 734.6 | 734.6 | 734.6 | 734.6 |
| 2014 | 9,421.0 | 9,401.9 | 9,497.1 | 9,465.7 | 9,464.0 | 724.6 | 726.6 | 700.3 | 708.5 | 693.2 |
| 2015 | 9,860.0 | 9,488.7 | 9,488.7 | 9,488.7 | 9,522.7 | 733.1 | 722.1 | 720.2 | 722.1 | 736.0 |
| 2016 | 10,229.0 | 10,022.5 | 10,022.5 | 10,022.5 | 10,022.5 | 728.8 | 718.7 | 718.7 | 718.7 | 704.3 |
| 2017 | 10,582.0 | 10,746.6 | 10,736.4 | 10,748.0 | 10,762.5 | 731.9 | 745.5 | 739.7 | 736.6 | 745.5 |
| 2018 | 11,042.0 | 11,095.5 | 11,107.2 | 11,095.5 | 11,102.8 | 723.6 | 726.5 | 729.6 | 739.0 | 720.1 |
| 2019 | 11,487.0 | 11,329.0 | 11,291.0 | 11,329.0 | 11,304.3 | 715.2 | 729.5 | 729.5 | 734.9 | 729.5 |
| 2020 | 12,637.0 | 11,883.9 | 11,846.1 | 11,789.0 | 11,575.8 | 835.4 | 723.6 | 723.6 | 723.6 | 776.0 |
| 2021 | 13,137.0 | 12,431.5 | 12,107.9 | 12,054.6 | 12,069.5 | 879.7 | 715.2 | 703.7 | 707.5 | 715.2 |
| 2022 | 13,689.0 | 13,759.5 | 13,862.9 | 13,878.3 | 13,885.0 | 798.8 | 835.4 | 829.2 | 835.4 | 835.4 |
| 2023 | 14,580.0 | 14,217.2 | 14,463.1 | 14,445.3 | 14,443.9 | 750.5 | 879.7 | 879.7 | 885.0 | 879.7 |
| 2024 | 15,474.0 | 14,863.6 | 14,830.3 | 14,885.8 | 14,910.4 | 722.1 | 700.4 | 700.4 | 696.1 | 700.4 |

The headline table requires a measured anchor in the last allowed observation year. The detailed file also includes forecasts missing that measurement. Those rows advance the latest observation using the estimated trend and changes in the simulation. They use the raw simulation when no earlier observation is available. They are excluded from the matched comparison. Census omitted standard 2020 ACS coverage estimates. Seed ranges describe simulation variability. Historical macro inputs, parameter vintages and the timing of data publication limit prospective interpretation. [Methods and sources](README.md) · [All annual predictions](predictions-lagged.csv)
