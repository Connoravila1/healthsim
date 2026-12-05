# Historical replay with state-specific dates for Medicaid coverage loss

Engine `430ae26` ran all 30 registered trajectories, using three seeds. Two of 12 registered comparisons now fall within their original tolerances. Both measure June 2023 Medicaid enrollment. Eight miss and two are unavailable. All three reform-level gates still fail. Outcomes for these places and periods had already been opened. [First independent score](../../administrative/README.md) · [Hosted replay](https://github.com/Connoravila1/healthsim/actions/runs/47554846508) · [All forecasts and seed results](forecast.json) · [Full scoring data](score.json)

| Outcome | Market | Through | First forecast | Revised forecast | Observed | Reform switched off | Tolerance |
|---|---|---|---:|---:|---:|---:|---:|
| Low-income uninsured rate (pp) | Stanislaus minus San Joaquin | 2014 | -8.76 | -9.02 | -4.20 | -13.63 | ±2 |
| Hospital uncompensated care ($/discharge) | Stanislaus minus San Joaquin | 2014 | Unavailable | Unavailable | +844.65 | Unavailable | ±250 |
| Low-income uninsured rate (pp) | Stanislaus minus San Joaquin | 2018 | -15.49 | -12.17 | -4.40 | -13.85 | ±2 |
| Hospital uncompensated care ($/discharge) | Stanislaus minus San Joaquin | 2018 | Unavailable | Unavailable | -74.67 | Unavailable | ±250 |
| Monthly credit per exchange enrollee ($) | OR | 2022-02 | +174.98 | +84.47 | +54.98 | +13.03 | ±25 |
| Assisted enrollees (pp) | OR | 2022-02 | +14.16 | +10.16 | +5.34 | -3.75 | ±2 |
| Medicaid/CHIP enrollment change (%) | OR | 2023-06 | -3.84 | +1.53 | +1.38 | +2.08 | ±2 |
| Medicaid/CHIP enrollment change (%) | OR | 2023-12 | -15.22 | -11.40 | +4.07 | +5.68 | ±2 |
| Monthly credit per exchange enrollee ($) | WA | 2022-02 | +155.03 | +104.46 | +52.52 | +38.15 | ±25 |
| Assisted enrollees (pp) | WA | 2022-02 | +13.72 | +12.73 | +8.69 | -2.64 | ±2 |
| Medicaid/CHIP enrollment change (%) | WA | 2023-06 | -5.43 | -2.97 | -3.28 | +2.20 | ±2 |
| Medicaid/CHIP enrollment change (%) | WA | 2023-12 | -20.34 | -17.24 | -12.04 | +6.15 | ±2 |

Oregon enrollment increased 1.38% through June, 0.006 percentage points below the lowest of the three forecasts. By December every seed predicted a decline of 10.42% to 12.32%, while observed enrollment rose 4.07%. Washington also passed in June and exaggerated the loss through December. Across these four comparisons applying the reform beat switching it off, but both lost to predicting zero change. The comparison includes new enrollments, renewals and exits, so the next diagnostic needs to separate these flows.

Applying the enhanced marketplace credits beat the reform-off, zero-change and historical-trend comparisons on average. All four credit estimates still missed their tolerances. The California coverage contrast exceeded the observed magnitude in both years, and the registered hospital result requires a complete set of named filings. The original pre-period county differences also exceeded the tolerances. Changes since the first forecast include provider payroll and renewal timing, which limits attribution across model revisions.

For the next diagnostic, compare the same people's enrollment at adjacent month ends in Oregon and Washington. Count first observed entries, returns, living exits and deaths. Require these flows to reconcile exactly to the monthly enrollment change. Compare March through June and July through December across the three seeds and with continuous enrollment retained. The opening roll is an initial condition. Returns are observable only after a previous month on the simulated roll. State renewal terminations count administrative decisions at different times, so compare their timing and denominators before attributing the stock error.

The revised CMS series shows Oregon gaining 38,765 enrollees from June to July and ending December 57,222 above March. Washington ended December 263,972 below March. In the updated renewal cohorts through November, Oregon reports 61,006 terminations and Washington 365,590. CMS generally assigns a reported termination to the following month's roll. The Oregon original September through December reports identify holds on some terminations. The published file retains original reports, updates, missing values, application determinations and footnotes. Determinations can lead to enrollment at different times. The renewal counts alone cannot identify all exits or entries. [Monthly evidence](renewals.json) · [CMS renewal cohorts](https://data.medicaid.gov/dataset/5abea2e0-3f8e-4b49-a50d-d63d5fd9103c) · [CMS timing guidance, page 14](https://www.medicaid.gov/resources-for-states/downloads/december-2023-national-summary-renewal-outcomes.pdf#page=14)
