# Coverage before the California expansion

The original policy contrast compares the annual low-income uninsured rate in Stanislaus minus San Joaquin. Both counties eventually expanded Medi-Cal. San Joaquin offered an earlier county program. These levels show where the relative forecast error developed, using the three-seed historical mean from revision `430ae26` and the observed Census SAHIE series. [Monthly simulation and annual levels](forecast.json) · [Registered observations](../../administrative/observations.json)

| Year | Stanislaus observed | Stanislaus simulated | San Joaquin observed | San Joaquin simulated |
|---|---:|---:|---:|---:|
| 2010 | 39.4% | 58.1% | 40.3% | 59.8% |
| 2012 | 39.3% | 51.5% | 41.4% | 48.4% |
| 2013 | 40.0% | 50.4% | 38.4% | 37.1% |
| 2014 | 24.7% | 28.9% | 27.3% | 24.6% |
| 2018 | 12.4% | 16.6% | 15.2% | 15.4% |

The first simulated year put about 19 percentage points too many low-income adults outside coverage in each county. By 2013 the San Joaquin level was within 1.4 points, while Stanislaus remained over 10 points too high. Thus part of the 2014 and 2018 error was present before statewide expansion. The counties already differed in their trajectories, and the observed program contrast cannot identify which unmeasured county factors moved coverage.

As a development diagnostic, enumerate covered residents who currently qualify solely through a county’s early adult demonstration. Use the dated income limit, residence, age and regular eligibility rules. Compare the modeled San Joaquin count to the California Legislative Analyst’s estimate of about 1,500 enrolled in October 2012 and the state evaluation’s December 2012 count of 1,753. Use the county's origin population to scale the simulated count. These administrative rolls cover ages 19–64. The broader SAHIE denominator includes age 18. A count of residents meeting the rule on a given date can differ from a certification-period roll. Keep this comparison separate from the fixed policy-effect score. [October 2012 enrollment](https://lao.ca.gov/analysis/2013/health/ACA/medi-cal-expansion-021913.aspx) · [December 2012 enrollment, Appendix B Exhibit 3](https://www.dhcs.ca.gov/wp-content/uploads/2025/10/AppendixCLIHP.pdf#page=44)

The insurer market-size correction at `c116170` left early San Joaquin program enrollment at 12,170 in October 2012 and 13,679 in December. The comparator values are about 1,500 and 1,753. The Stanislaus-minus-San Joaquin low-income uninsurance changes were −8.40 percentage points through 2014 and −13.09 through 2018, against observed −4.20 and −4.40. One seed yielded complete records for all ten named hospitals under historical policy, and none supplied all ten with expansion switched off. These open-data replays changed just the insurer cost denominator relative to the previous county model. [Seed results, inputs and trajectory hashes](county_cost_scale_c116170.json) · [Hosted run](https://github.com/Connoravila1/healthsim/actions/runs/47561355326)
