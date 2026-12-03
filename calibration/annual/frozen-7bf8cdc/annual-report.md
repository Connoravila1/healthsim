# One-year US health forecasts

Recorded health outcomes through the origin. Forecast origins 2007, 2008, 2009, 2010, 2011, 2012, 2013, 2014, 2015, 2016, 2017, 2018, 2019, 2020, 2021, 2022, 2023. Each forecast was produced before the scorer joined the following year's observations. Values come from revised historical series.

## Mean absolute error across matched years

Every column in a row uses the same origin and target years. Share errors are percentage points, spending errors are nominal dollars per person, and mortality errors are deaths per 100,000. The raw and anchored simulation columns use the supplied policy, economy and shocks.

| Outcome | Years | Last observation | Historical trend | Raw simulation | Simulation change from observed level | Unchanged | Specified policy | Policy and unemployment | All supplied inputs | All inputs, full paired response |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| Uninsured | 14 | 0.67 | 0.99 | 3.90 | 0.98 | 0.70 | 0.76 | 0.70 | 0.71 | 0.76 |
| Employer coverage | 14 | 0.46 | 0.55 | 7.40 | 1.25 | 0.51 | 0.92 | 0.87 | 0.87 | 0.99 |
| Direct purchase | 14 | 0.42 | 0.60 | 6.24 | 1.49 | 0.49 | 0.53 | 0.52 | 0.57 | 0.63 |
| Medicaid coverage | 14 | 0.56 | 0.72 | 2.39 | 1.45 | 0.73 | 0.94 | 0.92 | 0.91 | 0.92 |
| Medicare coverage | 14 | 0.32 | 0.11 | 3.04 | 0.46 | 0.14 | 0.14 | 0.14 | 0.14 | 0.14 |
| National health spending per person | 17 | 459.53 | 146.88 | 1,924.47 | 317.11 | 145.07 | 146.10 | 153.81 | 164.96 | 163.34 |
| Out-of-pocket care spending per person | 17 | 44.11 | 25.74 | 272.06 | 89.57 | 36.47 | 47.74 | 43.92 | 46.25 | 49.82 |
| Medicare care spending per person | 17 | 100.33 | 37.22 | 289.47 | 83.81 | 38.19 | 37.06 | 38.11 | 38.45 | 38.72 |
| Medicaid care spending per person | 17 | 87.01 | 48.99 | 842.69 | 145.34 | 48.72 | 53.20 | 55.38 | 55.46 | 56.79 |
| Age-adjusted mortality | 17 | 23.85 | 30.31 | 314.79 | 50.27 | 23.33 | 25.87 | 26.88 | 19.99 | 22.16 |
| Dental spending per person | 17 | 15.49 | 11.89 | 62.95 | 18.21 | 11.64 | 14.68 | 14.73 | 16.10 | 16.09 |
| Home health spending per person | 17 | 17.97 | 5.26 | 74.13 | 17.44 | 5.24 | 5.21 | 5.02 | 5.98 | 6.12 |
| Community hospitals (facilities) | 17 | 25.35 | 33.29 | 968.41 | 155.25 | 30.74 | 31.51 | 31.51 | 38.54 | 50.58 |
| Hospitals in a system | 17 | 0.87 | 0.28 | 16.59 | 1.75 | 0.39 | 0.46 | 0.46 | 0.47 | 0.74 |
| Hospitals with operating losses | 11 | 2.35 | 2.78 | 19.15 | 11.49 | 2.31 | 4.01 | 4.53 | 4.42 | 4.88 |

## Does supplying the policy improve the forecast?

Each cell compares the absolute error with the unchanged-policy case at the same origin, for the same outcome and seeds. The policy-only comparison holds the economic outlook fixed. Outcomes in the same year can move together. These counts measure predictive value against the observed next year and do not identify the causal effect.

| Inputs supplied | Closer to observation | Farther from observation | Tied |
|---|---:|---:|---:|
| Policy only | 59 | 69 | 106 |
| Policy and unemployment | 57 | 86 | 91 |
| Policy, economy and shocks | 56 | 83 | 95 |

## National health spending and mortality by target year

Columns show the observed level followed by the forecast under each input assumption. A year without a major new law still allows existing people, insurers and providers to evolve.

| Year | Health spending observed | Unchanged | Policy | Policy and unemployment | All inputs | Mortality observed | Unchanged | Policy | Policy and unemployment | All inputs |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 2008 | 7,907.0 | 8,091.0 | 8,091.0 | 8,091.0 | 8,029.2 | 774.9 | 775.3 | 775.3 | 775.3 | 775.3 |
| 2009 | 8,132.0 | 8,337.9 | 8,308.7 | 8,337.9 | 8,337.9 | 749.6 | 774.9 | 776.1 | 788.3 | 774.9 |
| 2010 | 8,377.0 | 8,392.0 | 8,398.6 | 8,392.0 | 8,456.1 | 747.0 | 738.5 | 738.5 | 738.5 | 738.5 |
| 2011 | 8,590.0 | 8,629.4 | 8,629.4 | 8,621.6 | 8,620.5 | 741.3 | 745.5 | 751.6 | 752.3 | 745.5 |
| 2012 | 8,860.0 | 8,845.6 | 8,855.9 | 8,845.6 | 8,844.2 | 732.8 | 738.0 | 729.4 | 725.5 | 734.8 |
| 2013 | 9,024.0 | 9,085.0 | 9,085.0 | 9,085.0 | 9,091.4 | 731.9 | 729.7 | 729.7 | 729.7 | 729.7 |
| 2014 | 9,421.0 | 9,253.5 | 9,347.2 | 9,316.3 | 9,314.6 | 724.6 | 727.0 | 700.7 | 708.9 | 693.6 |
| 2015 | 9,860.0 | 9,717.1 | 9,717.1 | 9,717.1 | 9,751.9 | 733.1 | 721.6 | 719.7 | 721.6 | 735.6 |
| 2016 | 10,229.0 | 10,293.8 | 10,293.8 | 10,293.8 | 10,293.8 | 728.8 | 744.8 | 744.8 | 744.8 | 730.4 |
| 2017 | 10,582.0 | 10,654.4 | 10,644.3 | 10,655.8 | 10,670.1 | 731.9 | 728.4 | 722.5 | 719.5 | 728.4 |
| 2018 | 11,042.0 | 10,941.4 | 10,953.0 | 10,941.4 | 10,948.6 | 723.6 | 730.9 | 734.0 | 743.4 | 724.5 |
| 2019 | 11,487.0 | 11,444.9 | 11,406.6 | 11,444.9 | 11,419.9 | 715.2 | 721.3 | 721.3 | 726.7 | 721.3 |
| 2020 | 12,637.0 | 11,949.9 | 11,911.9 | 11,854.4 | 11,640.1 | 835.4 | 715.2 | 715.2 | 715.2 | 767.6 |
| 2021 | 13,137.0 | 13,186.3 | 12,843.1 | 12,786.5 | 12,802.3 | 879.7 | 835.4 | 823.9 | 827.7 | 835.4 |
| 2022 | 13,689.0 | 13,666.4 | 13,769.1 | 13,784.4 | 13,791.1 | 798.8 | 879.7 | 873.5 | 879.7 | 879.7 |
| 2023 | 14,580.0 | 14,264.2 | 14,510.9 | 14,493.1 | 14,491.7 | 750.5 | 709.9 | 709.9 | 715.2 | 709.9 |
| 2024 | 15,474.0 | 15,192.6 | 15,158.6 | 15,215.4 | 15,240.5 | 722.1 | 740.3 | 740.3 | 736.0 | 740.3 |

The headline table requires a measured anchor in the last allowed observation year. The detailed file also includes forecasts missing that measurement. Those rows advance the latest observation using the estimated trend and changes in the simulation. They use the raw simulation when no earlier observation is available. They are excluded from the matched comparison. Census omitted standard 2020 ACS coverage estimates. Seed ranges describe simulation variability. Historical macro inputs, parameter vintages and the timing of data publication limit prospective interpretation. [Methods and sources](README.md) · [All annual predictions](predictions.csv)
