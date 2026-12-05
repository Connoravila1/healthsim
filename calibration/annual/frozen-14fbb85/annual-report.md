# One-year US health forecasts

Recorded health outcomes through the origin. Forecast origins 2007, 2008, 2009, 2010, 2011, 2012, 2013, 2014, 2015, 2016, 2017, 2018, 2019, 2020, 2021, 2022, 2023. Each forecast was produced before the scorer joined the following year's observations. Values come from revised historical series.

## Mean absolute error across matched years

Every column in a row uses the same origin and target years. Share errors are percentage points, spending errors are nominal dollars per person, and mortality errors are deaths per 100,000. The raw and anchored simulation columns use the supplied policy, economy and shocks.

| Outcome | Years | Last observation | Historical trend | Raw simulation | Simulation change from observed level | Unchanged | Specified policy | Policy and unemployment | All supplied inputs | All inputs, full paired response |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| Uninsured | 14 | 0.67 | 0.99 | 5.32 | 0.88 | 0.75 | 0.76 | 0.72 | 0.72 | 0.73 |
| Employer coverage | 14 | 0.46 | 0.55 | 9.22 | 1.56 | 0.50 | 0.74 | 0.72 | 0.73 | 0.81 |
| Direct purchase | 14 | 0.42 | 0.60 | 4.20 | 1.50 | 0.44 | 0.67 | 0.66 | 0.61 | 0.65 |
| Medicaid coverage | 14 | 0.56 | 0.72 | 2.94 | 1.52 | 0.73 | 0.95 | 0.94 | 0.95 | 0.95 |
| Medicare coverage | 14 | 0.32 | 0.11 | 2.83 | 0.50 | 0.14 | 0.14 | 0.13 | 0.14 | 0.14 |
| National health spending per person | 17 | 459.53 | 146.88 | 1,944.90 | 322.90 | 148.72 | 179.80 | 166.76 | 174.45 | 175.89 |
| Out-of-pocket care spending per person | 17 | 44.11 | 25.74 | 269.83 | 119.63 | 29.91 | 44.24 | 43.27 | 42.42 | 42.16 |
| Medicare care spending per person | 17 | 100.33 | 37.22 | 295.94 | 93.26 | 39.36 | 38.33 | 37.11 | 38.21 | 37.67 |
| Medicaid care spending per person | 17 | 87.01 | 48.99 | 807.36 | 137.54 | 49.37 | 56.60 | 61.15 | 57.77 | 53.59 |
| Age-adjusted mortality | 17 | 23.85 | 30.31 | 315.78 | 54.14 | 22.26 | 25.99 | 25.37 | 20.07 | 19.17 |
| Dental spending per person | 17 | 15.49 | 11.89 | 68.40 | 19.39 | 12.03 | 14.82 | 14.45 | 15.89 | 15.88 |
| Home health spending per person | 17 | 17.97 | 5.26 | 67.29 | 18.70 | 5.26 | 4.85 | 5.11 | 5.32 | 5.39 |
| Community hospitals (facilities) | 17 | 25.35 | 33.29 | 1,013.92 | 148.18 | 31.12 | 27.99 | 31.12 | 41.48 | 49.87 |
| Hospitals in a system | 17 | 0.87 | 0.28 | 17.08 | 2.07 | 0.41 | 0.53 | 0.43 | 0.55 | 0.79 |
| Hospitals with operating losses | 11 | 2.35 | 2.78 | 22.69 | 11.36 | 2.56 | 4.03 | 4.20 | 4.76 | 5.33 |

## Does supplying the policy improve the forecast?

Each cell compares the absolute error with the unchanged-policy case at the same origin, for the same outcome and seeds. The policy-only comparison holds the economic outlook fixed. Outcomes in the same year can move together. These counts measure predictive value against the observed next year and do not identify the causal effect.

| Inputs supplied | Closer to observation | Farther from observation | Tied |
|---|---:|---:|---:|
| Policy only | 64 | 75 | 95 |
| Policy and unemployment | 60 | 69 | 105 |
| Policy, economy and shocks | 53 | 79 | 102 |

## National health spending and mortality by target year

Columns show the observed level followed by the forecast under each input assumption. A year without a major new law still allows existing people, insurers and providers to evolve.

| Year | Health spending observed | Unchanged | Policy | Policy and unemployment | All inputs | Mortality observed | Unchanged | Policy | Policy and unemployment | All inputs |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 2008 | 7,907.0 | 8,091.0 | 8,091.0 | 8,091.0 | 8,091.0 | 774.9 | 775.3 | 775.3 | 775.3 | 775.3 |
| 2009 | 8,132.0 | 8,337.9 | 8,366.9 | 8,338.5 | 8,341.0 | 749.6 | 774.9 | 770.8 | 771.7 | 774.9 |
| 2010 | 8,377.0 | 8,392.0 | 8,403.8 | 8,392.0 | 8,429.8 | 747.0 | 738.5 | 738.5 | 738.5 | 738.5 |
| 2011 | 8,590.0 | 8,579.1 | 8,579.1 | 8,581.4 | 8,579.1 | 741.3 | 745.5 | 745.5 | 745.5 | 745.5 |
| 2012 | 8,860.0 | 8,846.1 | 8,846.1 | 8,846.1 | 8,846.1 | 732.8 | 738.0 | 738.0 | 742.6 | 738.0 |
| 2013 | 9,024.0 | 9,104.2 | 9,104.2 | 9,104.2 | 9,124.9 | 731.9 | 729.7 | 741.6 | 737.9 | 729.7 |
| 2014 | 9,421.0 | 9,253.5 | 9,253.5 | 9,296.0 | 9,288.0 | 724.6 | 727.0 | 674.6 | 692.5 | 684.6 |
| 2015 | 9,860.0 | 9,717.1 | 9,723.8 | 9,727.6 | 9,748.1 | 733.1 | 721.6 | 721.6 | 710.1 | 724.6 |
| 2016 | 10,229.0 | 10,147.3 | 10,123.6 | 10,147.3 | 10,147.3 | 728.8 | 732.0 | 732.1 | 736.2 | 732.0 |
| 2017 | 10,582.0 | 10,670.0 | 10,670.0 | 10,670.0 | 10,670.0 | 731.9 | 728.0 | 722.3 | 725.1 | 715.2 |
| 2018 | 11,042.0 | 10,906.4 | 10,850.9 | 10,906.4 | 10,906.4 | 723.6 | 734.0 | 734.0 | 734.3 | 736.7 |
| 2019 | 11,487.0 | 11,440.5 | 11,372.5 | 11,405.5 | 11,334.4 | 715.2 | 723.8 | 726.3 | 723.8 | 723.8 |
| 2020 | 12,637.0 | 11,949.9 | 11,846.2 | 11,842.6 | 11,588.6 | 835.4 | 715.2 | 704.0 | 715.2 | 777.6 |
| 2021 | 13,137.0 | 13,186.3 | 12,724.8 | 12,755.9 | 12,912.4 | 879.7 | 835.4 | 842.0 | 836.3 | 836.6 |
| 2022 | 13,689.0 | 13,666.4 | 13,804.7 | 13,844.4 | 13,773.2 | 798.8 | 879.7 | 879.7 | 879.7 | 879.7 |
| 2023 | 14,580.0 | 14,264.2 | 14,501.1 | 14,509.8 | 14,527.2 | 750.5 | 779.0 | 779.0 | 779.0 | 770.6 |
| 2024 | 15,474.0 | 15,192.6 | 15,168.6 | 15,192.6 | 15,192.6 | 722.1 | 740.9 | 740.3 | 740.9 | 725.6 |

The headline table requires a measured anchor in the last allowed observation year. The detailed file also includes forecasts missing that measurement. Those rows advance the latest observation using the estimated trend and changes in the simulation. They use the raw simulation when no earlier observation is available. They are excluded from the matched comparison. Census omitted standard 2020 ACS coverage estimates. Seed ranges describe simulation variability. Historical macro inputs, parameter vintages and the timing of data publication limit prospective interpretation. [Methods and sources](README.md) · [All annual predictions](predictions.csv)
