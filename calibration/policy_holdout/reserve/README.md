# Second held-back panel

The frozen model met 2 of 8 error limits. A forecast of zero differential change had a lower normalized mean absolute error in all three reforms. Arkansas–Mississippi and Ohio–North Carolina received equal weight. All 60 matched simulation outputs included the registered initial sample and had identical histories before their policy branches diverged. The simulation used commit 2a9b0a3, which contains the model behavior selected at fa26d0c. All eight predictions were published before observation extraction. [Model selection](../PROTOCOL.md) · [Public forecast commit](https://github.com/Connoravila1/healthsim/commit/32117e9) · [Simulation](https://github.com/Connoravila1/healthsim/actions/runs/47023633296) · [Observed data extraction](https://github.com/Connoravila1/healthsim/actions/runs/47025306126)

| Exposed minus comparison change | Forecast | Observed | Error limit | Observed pre-period change |
| --- | ---: | ---: | ---: | ---: |
| Expansion, 2014 low-income uninsured | −17.06 pp | −4.57 pp | 2 pp | −1.02 pp |
| Expansion, 2014 uncompensated hospital cost per discharge | −$178 | −$422 | $250 | +$245 |
| Expansion, 2018 low-income uninsured | −20.62 pp | −10.18 pp | 2 pp | −1.02 pp |
| Expansion, 2018 uncompensated hospital cost per discharge | −$456 | −$882 | $250 | +$245 |
| Enhanced credits, 2022 uninsured | −4.61 pp | −1.54 pp | 1.5 pp | +0.53 pp |
| Enhanced credits, 2022 direct purchase | +1.24 pp | +0.02 pp | 1.5 pp | −0.67 pp |
| Unwinding, 2023 Medicaid | −1.05 pp | +1.12 pp | 2 pp | +0.64 pp |
| Unwinding, 2023 uninsured | −1.41 pp | +1.59 pp | 2 pp | −1.85 pp |

The model and zero-change benchmark had normalized mean absolute errors of 3.54 and 3.15 on expansion, 1.43 and 0.52 on enhanced credits, and 1.29 and 0.68 on unwinding. All pre-period contrasts were inside the registered limits. The survey's 90% sampling margins on the two enhanced-credit estimates were 2.11 and 2.26 points, both larger than the 1.5-point error limit. The survey includes directly purchased supplemental coverage. Hospital cost reports have fiscal reporting and accounting differences. Overlapping policy changes and economic shocks limit causal attribution. [Full results and margins](results.csv) · [Scoring summary](score.json) · [Source data and reporting counts](observations.json)

The model put 51.3% of low-income Ohio adults in the uninsured group in 2013, against 30.9% in the ACS. Its corresponding Medicaid share was 22.7%, against 38.9%. It therefore entered expansion with a much larger population available to gain coverage. In 2014 the simulated uninsured share reached 27.6%, against 22.6% observed. This starting error helps explain the exaggerated decline. In the 2023 comparison, ending continuous enrollment raised the simulated uninsured differential by 0.83 points relative to leaving the policy in place. The full historical path still predicted the wrong direction. The distinction matters when applying the model to a new policy. [Simulated starting levels](model_levels.json) · [Policy and counterfactual forecasts](predictions.csv)

Further runs on either of the two opened panels count as development. The original independent results remain available for both panels. [First held-back panel](../panel/README.md)
