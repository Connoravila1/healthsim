# Why the average marketplace credit missed

The reported credit per enrollee equals the share receiving assistance multiplied by the average credit per assisted enrollee. The change from February 2020 to February 2022 can therefore be split exactly into changes in that share and in the average award. The calculation uses the mean of the two endpoint awards to value the share change and the mean of the two shares to value the award change. Each simulated result is calculated by seed before averaging. Results use revision `430ae26` and the already opened CMS tables. [Released forecasts](forecast.json) · [CMS source values and reports](../../administrative/observations.json)

| Market and path | Paid enrollment change | Assisted, 2020 | Assisted, 2022 | Award per assisted enrollee, 2020 | Award, 2022 | Gross premium change per enrollee | Credit change from share | Credit change from award |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| OR · Observed | +1.3% | 74.2% | 79.5% | $452.72 | $491.48 | $+36.97 | $+25.20 | $+29.78 |
| OR · Model | -11.9% | 73.4% | 83.5% | $515.85 | $554.44 | $+51.93 | $+54.23 | $+30.24 |
| OR · Enhanced credits switched off | -34.9% | 73.4% | 69.6% | $515.85 | $562.56 | $+49.32 | $-20.28 | $+33.31 |
| WA · Observed | +4.3% | 61.4% | 70.1% | $394.48 | $420.54 | $+6.25 | $+35.39 | $+17.12 |
| WA · Model | -17.4% | 68.8% | 81.6% | $525.27 | $570.94 | $+84.50 | $+69.92 | $+34.54 |
| WA · Enhanced credits switched off | -37.8% | 68.8% | 66.2% | $525.27 | $603.80 | $+91.85 | $-14.89 | $+53.04 |

In Oregon the model reproduced the change in the average award per assisted enrollee to within one dollar, but started from an award about $63 too high and predicted nearly twice the observed growth in the assisted share. In Washington both the assisted share and awards rose too fast. Despite a larger paid enrollment with enhanced credits than under the model’s reform-off path, the simulated rolls shrank in both states while the observed rolls grew. The change in who takes out and keeps a paid policy is a separate test of insurer pricing and household choice. The accounting split identifies contributions to the errors and cannot establish their causes.
