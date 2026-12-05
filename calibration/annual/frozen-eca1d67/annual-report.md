# One-year US health forecasts

Recorded health outcomes through the origin. Forecast origins 2007, 2008, 2009, 2010, 2011, 2012, 2013, 2014, 2015, 2016, 2017, 2018, 2019, 2020, 2021, 2022, 2023. Each forecast was produced before the scorer joined the following year's observations. Values come from revised historical series.

## Mean absolute error across matched years

Every column in a row uses the same origin and target years. Share errors are percentage points, spending errors are nominal dollars per person, and mortality errors are deaths per 100,000. The raw and anchored simulation columns use the supplied policy, economy and shocks.

| Outcome | Years | Last observation | Historical trend | Raw simulation | Simulation change from observed level | Unchanged | Specified policy | Policy and unemployment | All supplied inputs | All inputs, full paired response |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| Uninsured | 14 | 0.67 | 0.99 | 5.44 | 1.10 | 0.74 | 0.85 | 0.86 | 0.88 | 0.89 |
| Employer coverage | 14 | 0.46 | 0.55 | 12.66 | 1.07 | 0.51 | 0.64 | 0.63 | 0.63 | 0.63 |
| Direct purchase | 14 | 0.42 | 0.60 | 2.29 | 0.66 | 0.48 | 0.65 | 0.64 | 0.62 | 0.66 |
| Medicaid coverage | 14 | 0.56 | 0.72 | 5.02 | 1.75 | 0.71 | 1.05 | 1.04 | 1.03 | 1.03 |
| Medicare coverage | 14 | 0.32 | 0.11 | 2.87 | 0.50 | 0.14 | 0.14 | 0.14 | 0.14 | 0.14 |
| National health spending per person | 17 | 459.53 | 146.88 | 1,946.21 | 290.72 | 147.82 | 156.70 | 153.22 | 165.26 | 163.99 |
| Out-of-pocket care spending per person | 17 | 44.11 | 25.74 | 210.35 | 96.92 | 29.79 | 48.81 | 45.28 | 47.23 | 47.43 |
| Medicare care spending per person | 17 | 100.33 | 37.22 | 306.17 | 85.77 | 37.46 | 38.25 | 38.67 | 37.14 | 37.90 |
| Medicaid care spending per person | 17 | 87.01 | 48.99 | 689.18 | 124.05 | 56.63 | 59.23 | 58.87 | 59.43 | 60.61 |
| Age-adjusted mortality | 17 | 23.85 | 30.31 | 301.85 | 58.17 | 20.95 | 22.90 | 24.81 | 19.80 | 22.49 |
| Dental spending per person | 17 | 15.49 | 11.89 | 70.22 | 19.00 | 12.11 | 14.66 | 14.37 | 16.46 | 16.49 |
| Home health spending per person | 17 | 17.97 | 5.26 | 72.95 | 14.77 | 5.33 | 5.19 | 5.11 | 5.22 | 5.25 |
| Community hospitals (facilities) | 17 | 25.35 | 33.29 | 880.65 | 131.12 | 33.22 | 39.13 | 44.01 | 37.24 | 46.98 |
| Hospitals in a system | 17 | 0.87 | 0.28 | 14.27 | 1.94 | 0.41 | 0.40 | 0.43 | 0.45 | 0.58 |
| Hospitals with operating losses | 11 | 2.35 | 2.78 | 18.43 | 6.40 | 2.40 | 3.01 | 3.30 | 3.16 | 3.28 |

## Does supplying the policy improve the forecast?

Each cell compares the absolute error with the unchanged-policy case at the same origin, for the same outcome and seeds. The policy-only comparison holds the economic outlook fixed. Outcomes in the same year can move together. These counts measure predictive value against the observed next year and do not identify the causal effect.

| Inputs supplied | Closer to observation | Farther from observation | Tied |
|---|---:|---:|---:|
| Policy only | 52 | 62 | 120 |
| Policy and unemployment | 61 | 76 | 97 |
| Policy, economy and shocks | 57 | 75 | 102 |

## National health spending and mortality by target year

Columns show the observed level followed by the forecast under each input assumption. A year without a major new law still allows existing people, insurers and providers to evolve.

| Year | Health spending observed | Unchanged | Policy | Policy and unemployment | All inputs | Mortality observed | Unchanged | Policy | Policy and unemployment | All inputs |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 2008 | 7,907.0 | 8,091.0 | 8,091.0 | 8,091.0 | 8,091.0 | 774.9 | 775.3 | 775.3 | 773.2 | 775.3 |
| 2009 | 8,132.0 | 8,337.9 | 8,325.8 | 8,298.2 | 8,301.0 | 749.6 | 774.9 | 774.9 | 774.9 | 774.9 |
| 2010 | 8,377.0 | 8,392.0 | 8,392.0 | 8,392.0 | 8,392.0 | 747.0 | 738.5 | 738.5 | 746.3 | 738.5 |
| 2011 | 8,590.0 | 8,565.6 | 8,565.6 | 8,573.0 | 8,565.6 | 741.3 | 745.5 | 741.9 | 731.3 | 745.5 |
| 2012 | 8,860.0 | 8,854.9 | 8,851.8 | 8,855.4 | 8,854.9 | 732.8 | 738.0 | 738.0 | 738.0 | 738.0 |
| 2013 | 9,024.0 | 9,013.3 | 9,013.3 | 9,013.7 | 9,020.4 | 731.9 | 729.7 | 737.8 | 731.1 | 735.8 |
| 2014 | 9,421.0 | 9,253.5 | 9,270.8 | 9,289.5 | 9,295.6 | 724.6 | 727.0 | 692.6 | 692.5 | 705.4 |
| 2015 | 9,860.0 | 9,717.1 | 9,735.1 | 9,780.9 | 9,732.9 | 733.1 | 721.6 | 721.6 | 721.1 | 721.6 |
| 2016 | 10,229.0 | 10,100.7 | 10,100.7 | 10,100.7 | 10,140.3 | 728.8 | 732.8 | 726.7 | 731.0 | 730.9 |
| 2017 | 10,582.0 | 10,637.6 | 10,610.6 | 10,637.6 | 10,637.6 | 731.9 | 727.7 | 727.7 | 736.2 | 727.7 |
| 2018 | 11,042.0 | 10,876.2 | 10,839.8 | 10,833.8 | 10,839.3 | 723.6 | 732.2 | 728.0 | 732.2 | 729.8 |
| 2019 | 11,487.0 | 11,435.5 | 11,435.5 | 11,435.5 | 11,435.5 | 715.2 | 723.8 | 723.8 | 723.8 | 724.9 |
| 2020 | 12,637.0 | 11,949.9 | 11,857.7 | 11,798.0 | 11,576.4 | 835.4 | 715.2 | 715.2 | 705.9 | 777.1 |
| 2021 | 13,137.0 | 13,186.3 | 12,801.8 | 12,833.8 | 12,839.7 | 879.7 | 835.4 | 835.4 | 823.2 | 829.9 |
| 2022 | 13,689.0 | 13,666.4 | 13,776.2 | 13,781.9 | 13,752.5 | 798.8 | 879.7 | 879.7 | 886.9 | 885.0 |
| 2023 | 14,580.0 | 14,264.2 | 14,521.0 | 14,543.0 | 14,525.5 | 750.5 | 764.0 | 773.5 | 774.5 | 775.5 |
| 2024 | 15,474.0 | 15,192.6 | 15,192.6 | 15,192.6 | 15,192.6 | 722.1 | 734.4 | 734.4 | 734.4 | 739.3 |

The headline table requires a measured anchor in the last allowed observation year. The detailed file also includes forecasts missing that measurement. Those rows advance the latest observation using the estimated trend and changes in the simulation. They use the raw simulation when no earlier observation is available. They are excluded from the matched comparison. Census omitted standard 2020 ACS coverage estimates. Seed ranges describe simulation variability. Historical macro inputs, parameter vintages and the timing of data publication limit prospective interpretation. [Methods and sources](README.md) · [All annual predictions](predictions.csv)
