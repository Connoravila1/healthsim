# Out-of-sample test of the ACA, 2012 to 2019

Question: does a model calibrated on the world before the ACA's coverage provisions predict what happened after they took effect, when the law is applied
year by year as it was actually implemented (including the later rollbacks)? A model that passes has some claim on the policy counterfactuals it is used for;
a model that fails shows where its structure is missing something.

The [December 2026 replay and matched control](RESULT-2026-12-02.md) compare the current model with the previous version and a constant-coverage forecast.

Files:

- `scenarios/history/us_2012_2019_aca.toml`: the scenario (month 0 = January 2010, two warm-up years, measured 2012 to 2019, historical macro path
  `data/macro/us_2010_2024.csv`, pre-ACA initial policy, dated changes).
- `calibration/aca/targets_2012_2013.toml`: calibration targets (55 targets).
- `calibration/aca/targets_2014_2019.toml`: out-of-sample targets (193 targets).
- `calibration/aca/timeline.md`: dated, sourced timeline of every ACA provision and change, with what the model can and cannot express.

## Protocol

1. **Calibrate on 2012 and 2013 only.** Run the scenario, compare measured years 0 and 1 to `targets_2012_2013.toml`, and adjust parameters (within their stated
   bounds, using the existing calibration machinery) to fit those targets. Do not look at `targets_2014_2019.toml` while doing this. The window is pre-ACA
   (reform in force only through the warm-up provisions: rescission ban, MLR floor, dependent coverage to 26), so it identifies the pre-reform market: uninsured
   rates, coverage by source, employer offer and take-up, NHE levels and payer shares.
2. **Freeze.** Record the parameter set (a hash of the effective `ParamSet`) and the seed. Nothing changes after this point. The scenario's policy path, from
   month 48, is the only difference between calibration and test, and it is fixed by the law as enacted and implemented (the scenario file is committed before
   the test).
3. **Run 2014 to 2019** with the frozen parameters, 50 runs per the scenario. Do not retune, and do not edit the policy path to improve the fit; if a policy
   input is believed wrong, record the change and rerun the whole protocol from step 1.
4. **Score** against `targets_2014_2019.toml` with the same scoring as `calibration/README.md`: each target has a value, a low-high range from the sources, and a
   tolerance (relative) or abs_tolerance (absolute). Report the fraction of targets inside the range, the fraction inside tolerance, and the signed error by
   family. Families: uninsured by age and income band; coverage by source; marketplace enrollment and benchmark premium; Medicaid; ESI offer, take-up and
   premiums; NHE per capita, growth and payer shares; mortality. Treat the targets whose note starts "UNVERIFIED" as informational and exclude them from the headline
   score (17 in total, listed below).
5. **Expansion-state difference in differences.** Compare residents of states that expanded in January 2014 with residents of states that had not expanded by December 2019.
   Assign households once using 2010 Census state weights. Exclude intervening adopters from both groups. Compute for each year the uninsured rate of each group
   and the DiD relative to 2013, and compare with the `did_*` targets in `targets_2014_2019.toml` (ACS state-table DiD from this work, and the Miller, Johnson
   and Wherry estimates for ages 55 to 64 with low education). The state groups are available for all-ages and under-65 coverage. The education-linked mortality cohort is still unavailable; mortality differences of 0.13 percentage points need a very large population to detect.
   Report both the difference in the level and in the change.

Why this order matters: ex-post fitting of 2014 to 2019 would show that the model can reproduce the history, not that it can predict it. The out-of-sample
claim is only as good as the discipline of steps 2 and 3.

### Bounded pre-reform fit and matched control

The `fit-aca` option in the calibration workflow runs through December 2013. It varies four parameters within their existing bounds, screens 20 combinations using 10,000 people, and confirms four candidates using two runs of 30,000 people. The fitting criterion is the number of scored 2012–2013 targets passed, with model discrepancy breaking ties. For this exercise, adopt the winning combination only if it passes more targets at confirmation size than the same model with the starting values. Apply any selected values to the historical scenario before running the policy comparison. The `fit` and `calibrate` commands exclude informational targets from their headline scores.

The `aca` and `all` workflow options run the historical scenario alongside a control with federal policy changes, dated parameter changes and state Medicaid rules held at their December 2013 settings. Both paths use the observed macro series and matched random seeds. The control keeps provisions already in force by 2013. The artifact contains both trajectories and their within-seed differences.

```sh
healthsim-cli compare scenarios/history/us_2012_2019_aca.toml --freeze-after 2013 --people 30000 --runs 3 --out paired.json
```

### Definitions that matter when scoring

- **Uninsured rate.** CPS ASEC counts people uninsured the entire year (lowest); ACS and NHIS count uninsured at the time of interview; NHE counts enrollment.
  The sim's `uninsured_rate` is a year-end or point-in-time measure and is closest to ACS. Targets use the ACS value with the other sources as bounds. The CPS
  redesign in 2014 lowered the 2013 CPS rate from about 14.5% (traditional questions, UNVERIFIED) to 13.3-13.4%, so the 2012 CPS value (15.4%, traditional
  questions) is not comparable with the 2013 and later CPS values. The 2017 CPS values were restated downward (P60-267) so 2016 to 2017 CPS changes include a break.
- **Income bands.** CPS income-to-poverty bands are by poverty universe (all ages). The 2012 CPS income-band table was not retrieved, so FPL targets begin in 2013.
- **Marketplace enrollment.** NHE effectuated average enrollment (value) against open-enrollment plan selections (high).
- **Medicaid enrollment.** NHE (Medicaid plus CHIP) counts people enrolled at any time and exceeds the ACS point-in-time share by 2 to 4 points; the target value
  is the midpoint.

## Provisions the model cannot express, ranked by expected effect on the 2014 to 2019 comparison

Rank is a judgment on how much each would move the headline targets (uninsured rate, marketplace enrollment, premiums, Medicaid), not a measured quantity.

| Rank | Provision | Years | Why it matters | Feature the model would need |
|---|---|---|---|---|
| 2 | Temporary federal reinsurance, risk corridors and co-op failures | 2014 to 2017 | Masked adverse selection and underpricing until 2017, so the 2014 to 2016 benchmark premiums ($273, $276, $299) and the 2017 to 2018 jump ($359 to $481) are partly three-R and exit effects. | Federal transfers keyed to eligible claims and plan losses, and co-op-specific financing. The model already settles a simplified permanent risk-adjustment pool monthly and allows insolvent carriers to fail. |
| 3 | State rules for loading unreimbursed CSR costs after October 2017 | 2018 on | Where issuers allocate the cost affects silver premiums, tax credits and the prices of other tiers after assistance. | The model now books federal payments before October and insurer liability thereafter. It prices silver plans from observed claims. States differ in which plans regulators allowed issuers to use to recover the cost. [Financing and historical test](../policy_holdout/development/README.md) |
| 4 | Transitional ("keep your plan") policy | 2014 to 2017+ | Kept large numbers of people in pre-ACA risk-rated plans, so the individual market's risk pool changed more slowly than the model's switch on 2014-01-01. | A share of old-rule plans with an expiry schedule. |
| 5 | Mandate penalty as a percent of income, exemptions, and enforcement | 2014 to 2018 | The flat part understates the penalty for middle- and high-income uninsured people, and enforcement was loosened in 2017. | Percent-of-income penalty with floor and cap, hardship exemptions, and a collection rate. |
| 6 | Open-enrollment window length, navigators and advertising | 2014 to 2019 | The shortened window (2018) and navigator and advertising cuts (2018 plan year) reduced enrollment among the eligible; the model has a once-a-year choice with no friction. | An enrollment window and an information or friction parameter on choice. |
| 7 | Dependent coverage to 26, dated | 2010 | Hard-coded on; the pre-ACA baseline already includes it, so no counterfactual. | A policy field for the dependent age limit. |
| 8 | Medicaid work requirements | 2018 to 2019 | Small (Arkansas; vacated 2019). | A work-hours eligibility condition and compliance probability. |
| 9 | Section 1332 state reinsurance waivers | 2017 plan year on | Lowered benchmark premiums by 5% to 30% in states using them (UNVERIFIED); they follow the same mechanism as rank 2. | A regional reinsurance parameter. |
| 10 | Association health plans | 2018 to 2019 | Small take-up and vacated in 2019. | A pooled small-group product outside small-group rules. |
| 11 | Pre-existing Condition Insurance Plan (high-risk pool) | 2010 to 2014 | Small (about 100,000 people, UNVERIFIED) but removes the sickest from the individual market. | A subsidised high-risk pool with caps. |
| 12 | Tobacco rating, geographic rating areas, state-specific benchmark selection, family glitch, 4980H(b) per-credit employer penalty, 70% employer offer threshold in 2015 | 2014 on | Second-order for the aggregate targets. | Rating factors beyond age; rating areas; the 4980H(b) per-credit payment. |

## What is expressed, and how

See `timeline.md` section 8 and the comments in the scenario file. In short: the pre-ACA policy is set at month 0; guaranteed issue, modified community
rating, essential benefits, the catastrophic-plan restriction, premium tax credits and cost-sharing reductions turn on at month 48; the mandate penalty path
($95, $325, $695, $695, $695, $0) uses `param_schedule`; state Medicaid rules come from `data/states/policy_events.csv`; the employer mandate comes in at month 60
(100 or more FTEs) and month 72 (50 or more FTEs) with indexed amounts from the IRS; the short-term plan restriction is on from month 84 and off from month 105; the
applicable-percentage table is scheduled from the IRS revenue procedures.

## Target counts

- `targets_2012_2013.toml`: 55 targets, of which 6 are UNVERIFIED (two age-adjusted death rates and four employment-to-population ratios).
- `targets_2014_2019.toml`: 193 targets, of which 11 are UNVERIFIED (age-adjusted death rate 2014 to 2018; KFF employer survey 2014 and 2015 offer rates and premiums, where the
  report files could not be retrieved).
- Everything else is read from a primary source in this work: Census P60 reports (2012 to 2019) and Health Insurance Historical Tables (ACS HIC-4/5/6),
  NHIS Early Release 2012 to 2015 (2018 adults), CMS NHE tables 01, 06, 21, 22, KFF Employer Health Benefits Surveys 2012, 2013, 2016 to 2019, KFF benchmark
  premium series, CMS effectuated enrollment, Miller, Johnson and Wherry (NBER WP 26081) Table I.

No medical-debt or bankruptcy series by year could be verified for 2012 to 2018; `calibration/targets_2019.toml` has the 2019 anchors (themselves partly UNVERIFIED).
Sommers and co-authors' expansion estimates were not re-read in this pass, so no Sommers targets are included.

## State Medicaid assumptions

The historical scenario applies each state's eligibility rules in the month they take effect. It uses the highest child Medicaid/CHIP limit and the working-parent limit as proxies for their age and family categories. Pre-2011 childless-adult limits include estimates carried backward from 2011. Survey snapshots can lag legal changes. For the expansion pathway the implementation month takes precedence. SSI, disability and long-term care retain their own eligibility routes.

Households draw a state independently of income, age and provider region. A newly formed household gets a new draw. State income distributions, interstate moves and cross-border care are uncalibrated. The expansion-state comparison conditions on actual adoption dates. This makes the exercise a historical simulation conditional on policy and the observed macro path. The 2014–2019 targets have informed model development and are no longer a blind holdout.

Exchange issuers that offer an individual plan file silver and gold options in the areas they serve. Missing tiers incur the model's product launch cost. The standard spending distribution determines the cost sharing needed to reach 70% or 80% actuarial value, and the insurer prices each plan. The simulation uses a two-percentage-point tolerance and approximates an exchange service area by a provider region throughout the period. Existing comprehensive contracts are generally listed on the exchange by default. This limits what the model can infer about an issuer's decision to sell only off-exchange. [2014 issuer participation standard](https://www.govinfo.gov/content/pkg/CFR-2014-title45-vol1/pdf/CFR-2014-title45-vol1-sec156-200.pdf)
