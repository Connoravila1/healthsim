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
