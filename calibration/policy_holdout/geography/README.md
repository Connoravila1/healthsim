# Geographic confirmation of three US policy changes

The frozen model met **5 of 8** prespecified error limits. It beat zero differential change for Medicaid expansion. Zero change performed better for the enhanced credits and marginally better for Medicaid unwinding. The validation required all eight limits and a win on all three reforms. The first and reserve attempts each met 2 of 8. Each attempt tested a different model revision on previously unused state comparisons. [Protocol](../PROTOCOL.md) · [First panel](../panel/README.md) · [Reserve panel](../reserve/README.md)

## Historical changes

Each entry compares changes between the specified groups. Expansion uses 20 January 2014 adopters relative to regional nonexpansion states. The two federal reforms use within-state age or income comparisons across 40 states and DC. Coverage values are percentage points. Hospital costs are nominal dollars per inpatient discharge. The last column counts individual state comparisons inside the same absolute error limit as the primary aggregate. [State weights](design.json) · [All 244 local comparisons](local_results.csv)

| Difference in change | Model | Observed | Error limit | Local comparisons within limit |
| --- | ---: | ---: | ---: | ---: |
| Expansion, 2013–14 low-income uninsured | −4.88 | −5.27 | 2.0 | 4/20 |
| Expansion, 2013–14 hospital cost per discharge | −$18 | −$34 | $250 | 7/20 |
| Expansion, 2013–18 low-income uninsured | −5.26 | −5.81 | 2.0 | 4/20 |
| Expansion, 2013–18 hospital cost per discharge | −$241 | −$656 | $250 | 7/20 |
| Enhanced credits, 2019–22 uninsured, older minus younger | −3.77 | +0.49 | 1.5 | 6/41 |
| Enhanced credits, 2019–22 direct purchase, older minus younger | +3.06 | +0.14 | 1.5 | 4/41 |
| Unwinding, 2022–23 Medicaid, lower minus middle income | −0.72 | +0.94 | 2.0 | 24/41 |
| Unwinding, 2022–23 uninsured, lower minus middle income | −0.70 | −0.90 | 2.0 | 27/41 |

The model met 83 of 244 local limits and predicted the direction in 74 of 127 local changes larger than the relevant limit. The state comparisons share controls and policy exposures. They are correlated. All eight aggregate preperiod movements were within their limits. In units of each row's error limit, the mean absolute errors for the model and zero-change forecast were 0.548 and 2.074 for expansion, 2.393 and 0.208 for enhanced credits, and 0.464 and 0.459 for unwinding. [Scores and survey margins](results.csv) · [Decision against the original criteria](score.json)

## What the policy levers did

Turning expansion on in the same simulated states reduced their low-income uninsured differential by 6.41 points in 2014 and 8.63 points by 2018. Other modeled changes partly offset this, leaving the forecast differentials of −4.88 and −5.26. The simulated expansion effect on hospital cost was −$74 and −$272 per discharge. By 2018 the historical path undershot the measured reduction by $415. Simply extending the aggregate 2012–13 hospital differential linearly for five years predicted −$698. The observed historical contrast includes other changes in the states. [Matched policy paths and seed ranges](predictions.csv) · [State trend comparisons](local_results.csv)

Enhanced credits moved the simulated older-minus-younger uninsured and direct-purchase differentials by −3.83 and +4.74 points. The measured historical changes were small, with 90% survey margins of 0.91 and 0.96 points. Across the three simulation seeds the historical forecast for the uninsured differential ranged from −3.94 to −3.55 points. For unwinding the paired model paths attributed −0.01 point of the uninsured differential to ending continuous enrollment. The historical forecast fell within tolerance, while its near-zero modeled policy contribution leaves uncertainty about this lever. Direct-purchase survey responses can include supplemental policies. [Forecasts](predictions.csv) · [Observed effects and margins](results.csv)

### Who was available to gain coverage?

At 401–500% of poverty, the model entered the enhanced-credit period with substantially more uninsured people in both age groups. The 41-jurisdiction averages below use the same states and weights as the registered coverage test. Percentages in the final column are simulated alternative-path levels. There is no observed 2022 outcome for a world that continued the original credits. [Cohort observations](observations.json) · [State, year, policy and seed levels](model_levels.json)

| Cohort and insurance status | 2019 survey | 2019 model | 2022 survey | 2022 model | 2022 model with original credits |
| --- | ---: | ---: | ---: | ---: | ---: |
| Ages 50–64, uninsured | 6.64% | 12.23% | 5.86% | 7.45% | 13.76% |
| Ages 26–39, uninsured | 8.65% | 14.38% | 7.38% | 13.37% | 15.85% |
| Ages 50–64, direct purchase | 12.39% | 14.51% | 13.31% | 16.86% | 9.00% |
| Ages 26–39, direct purchase | 7.84% | 8.05% | 8.63% | 7.34% | 4.21% |

The older group's measured uninsured share fell 0.78 point, while the model predicted a 4.78-point fall. Among younger adults the corresponding declines were 1.27 and 1.01 points. The principal uninsured error arose in the older group's response. The two observed age groups both gained directly purchased coverage, while the model predicted a decline among younger adults.

## Starting conditions and sources

In 2013 the simulated low-income uninsured shares were 39.9% for expansion states and 49.3% for their weighted regional controls. ACS measured 30.8% and 35.9%. Simulated hospital costs at baseline were $3,754 and $4,183 per discharge, against $1,335 and $1,607 in CMS filings. Accurate average changes can coexist with large starting-level errors. The coverage survey uses Census families and the simulation approximates them with households. CMS reporting rules changed during the period. In 2013 the included facilities with reported costs represented 97.6% of eligible discharge volume, rising to 99.6% in 2014 and 99.7% in 2018. Neither sampling margins nor variation across simulation seeds capture all this uncertainty. [Simulated levels](model_levels.json) · [Survey counts, hospital coverage and source hashes](observations.json) · [Measurement definitions](../PROTOCOL.md)

Engine 66e7fb7 generated all 615 state, seed and policy histories. Each started with 30,000 people. The comparison checked identical monthly histories before each intervention and froze four file hashes, including the design, fiscal schedule and forecasts. Commit f5548fc published the predictions before the historical extraction began. Local rescoring reproduced the GitHub aggregate score, state comparisons and results byte for byte. The separate insurer pricing diagnostic uses previously published CMS prices. The national one-year tests use the same engine and measure different forecast horizons. [Public prediction commit](https://github.com/Connoravila1/healthsim/commit/f5548fc) · [Simulation](https://github.com/Connoravila1/healthsim/actions/runs/47030324559) · [Historical extraction and registered scoring](https://github.com/Connoravila1/healthsim/actions/runs/47038269602) · [Manifest](freeze.json) · [National one-year tests](../../annual/frozen-66e7fb7/README.md)

## Did insurers move prices in the right direction?

From 2017 to 2018 HealthSim predicted a $45 average increase in the monthly benchmark silver premium for a 27-year-old. CMS filings showed a $107 increase across the same 29 states. In 2020 the model predicted a $44 increase and observed prices fell by $22. All available state-year changes had a benchmark in every simulation seed. Across 112 state-years the mean absolute error was $57.56 per month against $54.05 for leaving the prior premium unchanged. The model got the direction of 60 of 110 nonzero annual changes right. [All prices and seed estimates](market-premiums.csv) · [CMS Table 3](https://www.cms.gov/cciio/resources/data-resources/downloads/2021qhppremiumschoicereport.pdf)

| Target year | Matched states | Model error per month | Unchanged premium error |
| --- | ---: | ---: | ---: |
| 2018 | 29 | $70.63 | $118.59 |
| 2019 | 29 | $50.51 | $30.07 |
| 2020 | 28 | $66.72 | $33.61 |
| 2021 | 26 | $40.99 | $30.85 |

CMS weights county premiums by plan selections. The simulation uses local population weights for regions with an available plan. The 2017 starting premium was an input, and the CMS comparison table was available during development. This diagnostic measures insurer repricing separately from the eight registered outcomes. GitHub rate-limited the initial cross-run artifact download. The standalone retry checked the state histories against their original hashes and recovered all pricing observations. [Price comparison run](https://github.com/Connoravila1/healthsim/actions/runs/47038511561) · [Comparison method](../market_premiums.py)
