# Frozen historical policy comparisons

The county and national forecasts use engine `90f1036`. Both forecasts were published before extracting hospital financial amounts or household insurance responses. The registrations specify the people, facilities, dates, tolerances, comparison policies and scoring rules. [County protocol](PROTOCOL.md) · [Household protocol](COVERAGE_PROTOCOL.md) · [Published forecast freeze](https://github.com/Connoravila1/healthsim/tree/efe9f4c/calibration/policy_holdout/local)

## Hospital unpaid care in Fresno and Kern

The model missed both registered limits of $250 per discharge. In 2014 it got the direction wrong. In 2018 it got the direction right and understated the decline by $562. The table shows Fresno's change minus Kern's change in nominal charity and bad-debt cost per inpatient discharge. It uses every one of the 52 registered audited financial reports.

| Change | Forecast | Observed | Absolute error | Expansion switched off | Extrapolate pretrend |
| --- | ---: | ---: | ---: | ---: | ---: |
| 2012–2013, before statewide expansion | +$228 | +$594 | $366 | +$228 | |
| 2013–2014 | −$125 | +$365 | $490 | −$273 | +$594 |
| 2013–2018 | −$226 | −$789 | $562 | −$722 | +$2,968 |

Mean error over the two policy comparisons was $526, against $577 for zero differential change and $353 with expansion switched off. The pre-expansion divergence of $594 exceeded the $250 limit for interpreting this comparison causally. Fresno's observed costs went from $2,239 per discharge in 2013 to $2,291 in 2014 and $1,201 in 2018. Kern went from $928 to $615 and $678. The model already put 2013 costs at $5,258 in Fresno and $4,937 in Kern. Within Fresno, individual hospitals' 2013–2014 changes ranged from a $2,206 decline to a $1,552 increase. The model uses synthetic providers in each county and county totals over each real hospital's reporting window. [Facility amounts, rates and source hashes](hospital_results.json) · [Predicted levels and all seeds](forecast.json) · [Hosted simulations](https://github.com/Connoravila1/healthsim/actions/runs/47196653765)

## December insurance coverage

One of six household contrasts met its point-error tolerance. None met its uncertainty criterion. Two were clear misses even after allowing for survey uncertainty. The remaining four were inconclusive by that criterion. In every reform, predicting zero differential change had a smaller mean normalized point error than the frozen historical forecast. All figures below are percentage points. The observation margin is the conservative 90% bound from the Census replicate weights.

| Contrast | Forecast | Observed | Absolute error | Limit | Observation margin | Policy off |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Expansion, uninsured, 2013–14 | −13.18 | −0.40 | 12.77 | 2.0 | ±4.53 | +2.24 |
| Expansion, uninsured, 2013–18 | −8.97 | −6.71 | 2.27 | 2.0 | ±5.30 | +4.76 |
| Enhanced credits, uninsured, 2019–22 | +2.24 | −1.07 | 3.32 | 1.5 | ±5.16 | +3.40 |
| Enhanced credits, direct purchase, 2019–22 | −6.66 | −0.27 | 6.39 | 1.5 | ±4.87 | −7.39 |
| Unwinding, Medicaid, 2022–23 | +2.10 | −2.03 | 4.13 | 2.0 | ±4.62 | −2.06 |
| Unwinding, uninsured, 2022–23 | −0.34 | +1.40 | 1.75 | 2.0 | ±4.03 | −0.53 |

In the survey, low-income uninsurance fell about 11 points in **both** state groups from December 2013 to December 2014. The model started both groups too high and predicted declines of about 20 points in the expansion states and 7 points in comparison states. For premium credits, the model started older adults' direct-purchase coverage at 15.7% and reduced it to 1.0%. The survey recorded 9.1% and 8.2%. For unwinding, the model predicted that Medicaid coverage would drop more among the comparison-income group than among low-income adults. The survey registered a larger drop for low-income adults. These comparisons use different populations, dates and weights from the statewide ACS tests. [Registered definitions](COVERAGE_PROTOCOL.md) · [Predicted December group counts](coverage_forecast.json) · [Survey estimates, errors, pretrends and source hashes](coverage_results.json)

The preperiod direct-purchase differential for credits moved 4.48 points in 2017–19. The preperiod uninsurance differential for unwinding moved −2.77 points in 2021–22. Both exceed their corresponding point tolerances. Normalized mean errors for the historical path, zero forecast and policy-off path were 3.76, 1.78 and 3.53 for expansion, 3.24, 0.45 and 3.86 for credits, and 1.47, 0.86 and 0.49 for unwinding. The 2019 release's replicate file used the two common identifiers SSUID and PNUM for December 2018. The unique one-to-one join recovered every selected person, and the largest difference between the full and zeroth replicate weights was about one millionth of a person across all eight years. [Original survey run](https://github.com/Connoravila1/healthsim/actions/runs/47204529899) · [2018 file-key repair and extraction](https://github.com/Connoravila1/healthsim/actions/runs/47205330094)

Across the six household and two hospital outcomes, one of eight met its point tolerance. The survey and hospital observations are open development evidence for subsequent revisions. The three-reform confirmation goal remains unmet.

## Development replay of hospital financial returns

The registered hospital forecast used production cost at each encounter and divided the county's total by admissions. HCAI uses each hospital's full established charges before discounts in its cost-to-charge denominator. The simulation's provider books recorded the negotiated bill after discounts as gross charges. The comparison also gave synthetic hospitals weights proportional to their admissions, whereas the observed filings gave every selected hospital equal weight. These differences can affect both levels and changes. [HCAI field definitions and glossary](https://data.chhs.ca.gov/dataset/ea0c8ca9-023e-46a3-b95b-b9d4ab8ec195/resource/842c8bcb-bfac-4aa9-9de8-b11eb049f6de/download/hafdselectedfiledoc2004.pdf)

The development replay records full chargemaster charges, costs of hospital operations, charity, bad debt and inpatient episodes for each synthetic hospital. For each real facility's four reporting windows, include simulated hospitals present throughout all four windows with positive annual gross charges and admissions each time. For each of those simulated hospitals, apply its own annual cost-to-charge ratio to its charity and bad debt. Give the hospitals equal weight and average over the actual reporting schedules for that county. Include the earlier encounter-based estimate from the same run for comparison. The simulator has no nonpatient food sales or other operating sales. Its public appropriations stay outside that category, as they do in HCAI's chart of accounts. Inpatient episodes proxy discharges. Each real hospital's individual revenue, patient counts and write-offs remain observations. This replay uses already opened data. [Facility accounting and aggregation](../hospital_filings.py)

At `7bf8cdc` the synthetic hospital filings predicted a 2013–14 Fresno-minus-Kern change of +$53 per discharge against +$365 observed. For 2013–18 they predicted −$308 against −$789. Both missed the original $250 margin. Applying the former encounter method to exactly the same simulation gave −$112 and −$67. The new calculation improved the direction and size of the first estimate and reduced the second error. Individual simulation seeds still disagreed on direction in both comparisons. Requiring the same synthetic hospitals to have measurable filings under both policy paths gave +$18 and −$315, and the two paths then gave identical pre-expansion results. The 2012–13 observed divergence of +$594 still exceeds the $250 pretrend limit. [Levels, comparisons, seeds and hospital membership](../development/county_filings_7bf8cdc.json) · [Hosted histories](https://github.com/Connoravila1/healthsim/actions/runs/47207126150)
