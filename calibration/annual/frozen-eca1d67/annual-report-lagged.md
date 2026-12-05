# One-year US health forecasts

Recorded health outcomes through the preceding calendar year. Forecast origins 2007, 2008, 2009, 2010, 2011, 2012, 2013, 2014, 2015, 2016, 2017, 2018, 2019, 2020, 2021, 2022, 2023. Each forecast was produced before the scorer joined the following year's observations. Values come from revised historical series.

## Mean absolute error across matched years

Every column in a row uses the same origin and target years. Share errors are percentage points, spending errors are nominal dollars per person, and mortality errors are deaths per 100,000. The raw and anchored simulation columns use the supplied policy, economy and shocks.

| Outcome | Years | Last observation | Historical trend | Raw simulation | Simulation change from observed level | Unchanged | Specified policy | Policy and unemployment | All supplied inputs | All inputs, full paired response |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| Uninsured | 13 | 1.27 | 2.23 | 5.31 | 1.59 | 1.53 | 1.46 | 1.46 | 1.46 | 1.45 |
| Employer coverage | 13 | 0.80 | 1.25 | 12.61 | 1.61 | 0.85 | 1.01 | 1.03 | 1.03 | 1.05 |
| Direct purchase | 13 | 0.72 | 1.35 | 1.96 | 1.18 | 0.71 | 0.89 | 0.88 | 0.87 | 0.87 |
| Medicaid coverage | 13 | 1.05 | 1.52 | 4.91 | 3.37 | 1.33 | 1.78 | 1.78 | 1.77 | 1.78 |
| Medicare coverage | 13 | 0.62 | 0.27 | 2.91 | 1.05 | 0.33 | 0.33 | 0.33 | 0.33 | 0.33 |
| National health spending per person | 17 | 889.76 | 275.07 | 1,946.21 | 540.84 | 274.33 | 293.63 | 290.02 | 301.72 | 296.06 |
| Out-of-pocket care spending per person | 17 | 76.72 | 39.46 | 210.35 | 150.88 | 44.88 | 54.66 | 51.62 | 54.09 | 54.30 |
| Medicare care spending per person | 17 | 192.46 | 64.14 | 306.17 | 173.45 | 65.71 | 65.79 | 65.98 | 64.43 | 65.85 |
| Medicaid care spending per person | 17 | 167.61 | 107.62 | 689.18 | 168.52 | 120.31 | 124.60 | 124.33 | 122.94 | 123.96 |
| Age-adjusted mortality | 17 | 38.70 | 50.02 | 301.85 | 85.77 | 36.33 | 39.57 | 42.31 | 35.71 | 38.25 |
| Dental spending per person | 17 | 26.29 | 18.19 | 70.22 | 36.05 | 16.78 | 20.68 | 20.25 | 21.91 | 21.85 |
| Home health spending per person | 17 | 34.42 | 9.72 | 72.95 | 24.72 | 9.78 | 10.11 | 9.67 | 9.73 | 9.21 |
| Community hospitals (facilities) | 17 | 40.29 | 55.00 | 880.65 | 257.30 | 45.77 | 54.04 | 57.61 | 43.54 | 48.20 |
| Hospitals in a system | 17 | 1.73 | 0.67 | 14.27 | 3.61 | 0.86 | 0.85 | 0.86 | 0.95 | 1.01 |
| Hospitals with operating losses | 11 | 2.83 | 4.26 | 18.43 | 10.04 | 2.99 | 3.61 | 4.00 | 3.21 | 3.24 |

## Does supplying the policy improve the forecast?

Each cell compares the absolute error with the unchanged-policy case at the same origin, for the same outcome and seeds. The policy-only comparison holds the economic outlook fixed. Outcomes in the same year can move together. These counts measure predictive value against the observed next year and do not identify the causal effect.

| Inputs supplied | Closer to observation | Farther from observation | Tied |
|---|---:|---:|---:|
| Policy only | 48 | 63 | 118 |
| Policy and unemployment | 64 | 71 | 94 |
| Policy, economy and shocks | 58 | 71 | 100 |

## National health spending and mortality by target year

Columns show the observed level followed by the forecast under each input assumption. A year without a major new law still allows existing people, insurers and providers to evolve.

| Year | Health spending observed | Unchanged | Policy | Policy and unemployment | All inputs | Mortality observed | Unchanged | Policy | Policy and unemployment | All inputs |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 2008 | 7,907.0 | 8,125.4 | 8,125.4 | 8,125.4 | 8,125.4 | 774.9 | 791.8 | 791.8 | 789.7 | 791.8 |
| 2009 | 8,132.0 | 8,544.1 | 8,531.6 | 8,503.3 | 8,506.2 | 749.6 | 775.3 | 775.3 | 775.3 | 775.3 |
| 2010 | 8,377.0 | 8,792.4 | 8,792.4 | 8,792.4 | 8,792.4 | 747.0 | 774.9 | 774.9 | 782.7 | 774.9 |
| 2011 | 8,590.0 | 8,660.4 | 8,660.4 | 8,667.8 | 8,660.4 | 741.3 | 727.5 | 723.8 | 713.2 | 727.5 |
| 2012 | 8,860.0 | 8,812.7 | 8,809.3 | 8,813.2 | 8,812.7 | 732.8 | 744.0 | 744.0 | 744.0 | 744.0 |
| 2013 | 9,024.0 | 8,988.7 | 8,988.7 | 8,989.1 | 8,996.8 | 731.9 | 734.6 | 742.7 | 736.1 | 740.8 |
| 2014 | 9,421.0 | 9,401.9 | 9,419.5 | 9,438.5 | 9,444.7 | 724.6 | 726.6 | 692.1 | 692.1 | 705.0 |
| 2015 | 9,860.0 | 9,488.7 | 9,506.3 | 9,551.0 | 9,504.2 | 733.1 | 722.1 | 722.1 | 721.6 | 722.1 |
| 2016 | 10,229.0 | 10,022.5 | 10,022.5 | 10,022.5 | 10,062.1 | 728.8 | 718.7 | 712.6 | 717.0 | 716.8 |
| 2017 | 10,582.0 | 10,521.3 | 10,494.5 | 10,521.3 | 10,521.3 | 731.9 | 732.5 | 732.5 | 740.9 | 732.5 |
| 2018 | 11,042.0 | 10,989.0 | 10,952.2 | 10,946.1 | 10,951.7 | 723.6 | 727.0 | 722.9 | 727.0 | 724.6 |
| 2019 | 11,487.0 | 11,235.0 | 11,235.0 | 11,235.0 | 11,235.0 | 715.2 | 733.2 | 733.2 | 733.2 | 734.3 |
| 2020 | 12,637.0 | 11,883.9 | 11,792.2 | 11,732.9 | 11,512.5 | 835.4 | 723.6 | 723.6 | 714.3 | 785.5 |
| 2021 | 13,137.0 | 12,431.5 | 12,069.0 | 12,099.2 | 12,104.7 | 879.7 | 715.2 | 715.2 | 703.0 | 709.7 |
| 2022 | 13,689.0 | 13,759.5 | 13,870.0 | 13,875.8 | 13,846.2 | 798.8 | 835.4 | 835.4 | 842.6 | 840.7 |
| 2023 | 14,580.0 | 14,217.2 | 14,473.1 | 14,495.1 | 14,477.7 | 750.5 | 879.7 | 889.2 | 890.2 | 891.2 |
| 2024 | 15,474.0 | 14,863.6 | 14,863.6 | 14,863.6 | 14,863.6 | 722.1 | 754.3 | 754.3 | 754.3 | 759.2 |

The headline table requires a measured anchor in the last allowed observation year. The detailed file also includes forecasts missing that measurement. Those rows advance the latest observation using the estimated trend and changes in the simulation. They use the raw simulation when no earlier observation is available. They are excluded from the matched comparison. Census omitted standard 2020 ACS coverage estimates. Seed ranges describe simulation variability. Historical macro inputs, parameter vintages and the timing of data publication limit prospective interpretation. [Methods and sources](README.md) · [All annual predictions](predictions-lagged.csv)
