# Three-policy replay including Oregon's July 2023 eligibility transition

The fixed engine at `b7897f3` ran all 30 histories, covering three seeds in four markets. Two of the 12 comparisons met their original point tolerances. Eight missed, and two lacked complete hospital filings. All three reforms missed the complete criteria. The two passing estimates were June 2023 Medicaid enrollment changes. This comparison reuses outcomes opened in the independent study. [Original independent score](../../administrative/README.md) · [This replay's full score](score.json) · [Frozen engine and raw trajectories](https://github.com/Connoravila1/healthsim/actions/runs/47560085600)

| Outcome | Market | Through | Policy on | Observed | Policy off | Tolerance |
|---|---|---|---:|---:|---:|---:|
| Low-income uninsurance, pp | Stanislaus minus San Joaquin | 2014 | -10.77 | -4.20 | -16.04 | ±2 |
| Hospital uncompensated care, $/discharge | Stanislaus minus San Joaquin | 2014 | Unavailable | +844.65 | Unavailable | ±250 |
| Low-income uninsurance, pp | Stanislaus minus San Joaquin | 2018 | -14.62 | -4.40 | -14.98 | ±2 |
| Hospital uncompensated care, $/discharge | Stanislaus minus San Joaquin | 2018 | Unavailable | -74.67 | Unavailable | ±250 |
| Federal credit, $/member/month | OR | 2022-02 | +115.84 | +54.98 | +61.32 | ±25 |
| Members with credit, pp | OR | 2022-02 | +11.93 | +5.34 | +1.11 | ±2 |
| Medicaid and CHIP roll, % change | OR | 2023-06 | +1.56 | +1.38 | +2.12 | ±2 |
| Medicaid and CHIP roll, % change | OR | 2023-12 | -10.43 | +4.07 | +5.76 | ±2 |
| Federal credit, $/member/month | WA | 2022-02 | +83.76 | +52.52 | +27.03 | ±25 |
| Members with credit, pp | WA | 2022-02 | +11.18 | +8.69 | -2.49 | ±2 |
| Medicaid and CHIP roll, % change | WA | 2023-06 | -3.06 | -3.28 | +2.31 | ±2 |
| Medicaid and CHIP roll, % change | WA | 2023-12 | -17.83 | -12.04 | +6.47 | ±2 |

In Oregon, carrying eligible spring approvals into the July continuous-eligibility period reduced simulated July–December living exits from 17.69% to 16.31% of the March roll. The March–December enrollment change moved from −11.77% to −10.43%, against an observed gain of 4.07%. All six Washington state-month series for the two renewal paths and the three Oregon continuous-enrollment counterfactuals matched their preceding monthly counts exactly. This isolates the modeled Oregon change from changes to other parts of the earlier development replay. [Monthly enrollment accounts](medicaid_flows.json) · [Preceding flow records](../medicaid_flows_88a0529/months.json)

For the end of continuous enrollment, the mean absolute error divided by the registered tolerance was 2.59 on the historical path, 2.60 for zero change and 3.32 on the policy-off path. The small average advantage leaves the large December errors. Enhanced credits also improved average error over both comparators, and all four individual credit outcomes exceeded their tolerances. [Point predictions and three-seed ranges](forecast.json) · [Scores and comparators](score.json)
