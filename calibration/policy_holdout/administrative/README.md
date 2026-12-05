# Three US health policy changes in four local markets

Engine `24967a9` met the full registered criteria for **0 of 3 reforms**. 0 of 12 comparisons were within their point tolerances and had the required direction. 2 comparisons lacked complete forecasts for the named hospitals. Of the 10 measurable changes, 8 had the observed sign. Each policy-off comparison uses the same opening market, realized economy and simulation seed. [Registration](PROTOCOL.md) · [Frozen predictions and denominators](forecast.json) · [Source cells and hospital accounts](observations.json) · [Full score](score.json) · [Hosted trajectories](https://github.com/Connoravila1/healthsim/actions/runs/47550710732)

| Market | Outcome | Through | Predicted | Three-seed range | Observed | Policy off | Pretrend forecast | Tolerance | Point result |
|---|---|---|---:|---:|---:|---:|---:|---:|---|
| Stanislaus minus San Joaquin | Low-income uninsurance, pp | 2014 | -8.76 | -9.63 to -7.49 | -4.20 | -12.48 | 3.70 | 2.00 | Miss |
| Stanislaus minus San Joaquin | Hospital cost per discharge, $ | 2014 | Unavailable | Unavailable | 844.65 | Unavailable | 718.24 | 250.00 | Unavailable |
| Stanislaus minus San Joaquin | Low-income uninsurance, pp | 2018 | -15.49 | -18.17 to -12.82 | -4.40 | -15.16 | 18.50 | 2.00 | Miss |
| Stanislaus minus San Joaquin | Hospital cost per discharge, $ | 2018 | Unavailable | Unavailable | -74.67 | Unavailable | 3,591.19 | 250.00 | Unavailable |
| Oregon | Federal credit per member, $/month | 2022-02 | 174.98 | 127.81 to 209.46 | 54.98 | 105.66 | 13.10 | 25.00 | Miss |
| Oregon | Members with credit, pp | 2022-02 | 14.16 | 13.16 to 16.06 | 5.34 | 2.74 | -2.65 | 2.00 | Miss |
| Oregon | Medicaid and CHIP enrollment, % change | 2023-06 | -3.84 | -3.94 to -3.75 | 1.38 | 1.99 | 1.14 | 2.00 | Miss |
| Oregon | Medicaid and CHIP enrollment, % change | 2023-12 | -15.22 | -15.68 to -14.56 | 4.07 | 5.43 | 6.56 | 2.00 | Miss |
| Washington | Federal credit per member, $/month | 2022-02 | 155.03 | 82.27 to 194.22 | 52.52 | 68.83 | 4.02 | 25.00 | Miss |
| Washington | Members with credit, pp | 2022-02 | 13.72 | 10.68 to 16.68 | 8.69 | -1.73 | -2.02 | 2.00 | Miss |
| Washington | Medicaid and CHIP enrollment, % change | 2023-06 | -5.43 | -5.60 to -5.29 | -3.28 | 2.30 | 1.40 | 2.00 | Miss |
| Washington | Medicaid and CHIP enrollment, % change | 2023-12 | -20.34 | -20.58 to -20.11 | -12.04 | 6.31 | 4.16 | 2.00 | Miss |

## Comparisons with simple forecasts

The values below are mean absolute errors divided by the registered tolerance for each row. Each reform requires all four point comparisons and lower error than both zero change and the policy-off path. A missing required row makes that method’s four-row mean unavailable.

| Reform | Points within limits | Historical path | Zero change | Policy off | Pretrend |
|---|---:|---:|---:|---:|---:|
| Enhanced credits | 0/4 | 3.96 | 2.83 | 2.30 | 3.24 |
| Medicaid expansion | 0/4 | Unavailable | 1.99 | Unavailable | 7.64 |
| End of continuous enrollment | 0/4 | 4.37 | 2.60 | 3.24 | 2.95 |

## County uncertainty and hospital observation

The observed 2012–13 differential for Low-income uninsurance, pp was 3.70, compared with 9.73 in the model. The observed 2009–10 differential was -1.30. The pretrend exceeded tolerance, so the causal interpretation is inconclusive.

For 2014, the sum of the four published county margins is 9.50 points. The resulting uncertainty interval intersects the registered prediction band.

The observed 2012–13 differential for Hospital cost per discharge, $ was 718.24, compared with Unavailable in the model. The pretrend exceeded tolerance, so the causal interpretation is inconclusive.

For 2018, the sum of the four published county margins is 8.50 points. The resulting uncertainty interval misses the registered prediction band.

Counts below are named hospitals with four complete financial returns in each of three simulation seeds.

| County | Required | Historical | Expansion off |
|---|---:|---:|---:|
| Stanislaus | 4 | 4, 3, 2 | 4, 4, 2 |
| San Joaquin | 6 | 5, 5, 4 | 5, 5, 3 |

The county estimates use person-months in Census families and exclude institutional group quarters. The sensitivity below excludes all group quarters. Entries are the historical county differential averaged across seeds.

| Through | Primary, pp | Excluding all group quarters, pp |
|---|---:|---:|
| 2014 | -8.76 | -8.68 |
| 2018 | -15.49 | -15.41 |

## State enrollment and premiums

The model counts people in 100,000-person starting simulations. The model columns report means across three seeds. CMS counts people in the entire state. Gross premiums and advance credits here are monthly dollars per covered member, including members with zero credit.

| State | February | CMS members | Model members | CMS gross | Model gross | CMS credit | Model credit |
|---|---|---:|---:|---:|---:|---:|---:|
| Oregon | 2018 | 143,157 | 10,408 | 525.39 | 386.29 | 322.70 | 233.32 |
| Oregon | 2020 | 135,313 | 7,621 | 554.71 | 584.64 | 335.80 | 406.38 |
| Oregon | 2022 | 137,128 | 7,162 | 591.68 | 697.34 | 390.78 | 581.36 |
| Washington | 2018 | 203,581 | 11,027 | 511.04 | 404.44 | 238.06 | 240.04 |
| Washington | 2020 | 202,150 | 8,328 | 506.65 | 585.74 | 242.08 | 405.45 |
| Washington | 2022 | 210,862 | 7,805 | 512.90 | 690.81 | 294.59 | 560.48 |

Hospital spending and uninsurance both showed county differences before statewide expansion. The state credit and enrollment series are before-and-after comparisons with concurrent changes in premiums, employment, eligibility and administrative operations. The records establish the point errors. They do not identify how much of each error is attributable to a single rule.

CMS marked every selected Medicaid state-month as updated and final. The source supplied no footnotes for these twelve total-enrollment cells.

The enhanced-credit pretrend benchmark extrapolates the February 2018–2020 pretrend for comparison. The enrollment benchmark uses the same months in 2022. State-level comparisons include other contemporaneous changes. The three-seed range measures simulation variability. Only the Census series includes survey-estimation margins. The national and state targets previously used in modeling overlap these markets. [Annual national forecast performance](../../annual/frozen-ec139cb/README.md)
