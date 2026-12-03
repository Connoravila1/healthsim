# First held-back panel

The frozen model passed 2 of 8 error limits and failed the joint test. Kentucky–Tennessee and West Virginia–Virginia were given equal weight. Predictions were committed and pushed before opening the observations. [Forecast commit](https://github.com/Connoravila1/healthsim/commit/f224437) · [Simulation run](https://github.com/Connoravila1/healthsim/actions/runs/47015823783) · [Observation extraction](https://github.com/Connoravila1/healthsim/actions/runs/47017855004)

| Change from baseline, exposed minus comparison | Forecast | Observed | Error limit | Pre-period change |
| --- | ---: | ---: | ---: | ---: |
| Expansion, 2014 low-income uninsured | −16.74 pp | −12.05 pp | 2 pp | −0.90 pp |
| Expansion, 2014 hospital uncompensated cost per discharge | −$202 | −$805 | $250 | −$1 |
| Expansion, 2018 low-income uninsured | −22.82 pp | −14.56 pp | 2 pp | −0.90 pp |
| Expansion, 2018 hospital uncompensated cost per discharge | −$499 | −$1,118 | $250 | −$1 |
| Enhanced credits, 2022 uninsured | −4.80 pp | +1.26 pp | 1.5 pp | −0.70 pp |
| Enhanced credits, 2022 direct purchase | +2.61 pp | −2.26 pp | 1.5 pp | +2.11 pp |
| Unwinding, 2023 Medicaid | −1.63 pp | −0.05 pp | 2 pp | +0.55 pp |
| Unwinding, 2023 uninsured | +0.63 pp | +1.13 pp | 2 pp | −2.01 pp |

Mean absolute errors in units of each outcome's tolerance were 2.84 versus 5.25 for the zero-change benchmark on expansion, 3.64 versus 1.17 on enhanced credits and 0.52 versus 0.29 on unwinding. Only expansion beat the benchmark. The direct-purchase and unwinding uninsured comparisons exceeded their limits in the pre-period, so causal attribution is unresolved. The credit comparisons measure older adults relative to younger adults. Both groups could receive credits.

The two state pairs also differed substantially. In 2014 the observed hospital contrast was −$406 in Kentucky relative to Tennessee and −$1,204 in West Virginia relative to Virginia. Virginia's cost per discharge increased from $1,306 to $2,041. A hospital's fiscal close, discharges and the changing federal reporting instructions matter for interpreting these movements. The Census and simulated direct-purchase definitions also differ. The observed aggregates include the input URLs, file hashes, facility counts, discharge totals and survey replicate estimates. [Measurement details](../PROTOCOL.md) · [Observed levels](observations.json) · [Results and sampling margins](results.csv) · [Counterfactuals and simulation seed estimates](predictions.csv)

Subsequent revisions may diagnose these misses on this panel. Independent validation uses the registered reserve.
