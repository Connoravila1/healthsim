# calibration/

Real, sourced figures for calibrating healthsim's current-US baseline to 2019 and validating it out of sample on
2020 to 2023. Every number was read from the cited publication or its data tables during assembly (a few judgment
bands and proxies are flagged `UNVERIFIED` in the target's `note`). Figures are as published by each source in
2025-2026 and will differ slightly from older vintages (for example CMS revised 2019 national health spending per
capita from $11,582 to $11,487; both are recorded).

| file | what it is for |
|---|---|
| [Annual US forecasts](annual/README.md) | Rolling one-year predictions from an origin and a specified policy and economic outlook. |
| `targets_2019.toml` | The calibration set. Fit parameters so a baseline run's first measured year (2019) lands inside each target's band. |
| `targets_2020_2023.toml` | The validation set. Never use to fit. Run the frozen model through `scenarios/history/us_2019_2023.toml` and score years 1 to 4. |
| `policy_defaults_check.md` | Audit of the policy constants in code and params against IRS, CMS and HHS values for 2019 and for 2026. |
| `../data/macro/us_2015_2024.csv`, `us_2017_2024.csv` | Real monthly macro path (see `../data/macro/us_2015_2024.md`, built by `build_us_path.py`). |
| `../scenarios/history/us_2019_2023.toml` | Real policy and macro history for 2019 to 2023. |

## Target file format

```toml
[[target]]
id, metric, year, value, low, high, tolerance | abs_tolerance, source, note
```

* `metric` is a `YearMetrics` field name when one exists, otherwise `derived:<name>` (defined below).
* `value` is the best single estimate; `low` and `high` bound disagreement between sources or the published margin of error.
* `tolerance` is a relative pass band around `value`; `abs_tolerance` is used instead for rates near zero, for changes
  and for small counts. A sensible pass rule: simulated mean within `[value*(1-tol), value*(1+tol)]` **or** inside
  `[low, high]`. Report both.
* `year` is the calendar year. Measured year k of the history scenario is calendar 2019 + k.
* Units: money for a `YearMetrics` field is **cents** (as in `YearMetrics`, for example `spending_per_capita`);
  money for a `derived:*_usd*` metric is **US dollars**; rates and shares are fractions; death rates are per 100,000;
  infant mortality per 1,000 live births.
* The simulation runs a scaled population (default 100,000 people). Counts that are national (deaths, COVID deaths,
  hospitals, rural closures) must be rescaled by `sim_population / US_population` (US resident population 2019:
  328.25 million, the population implied by NCHS's crude death rate; NHE uses 331.3 million, which includes overseas
  military and civilians). Per-capita and rate targets need no rescaling.

## Calibrate then validate protocol

1. **Calibrate on 2019** (`targets_2019.toml`). Run `scenarios/history/us_2019_2023.toml` (or a baseline with 2019 policy and
   the 2019 macro state), compare measured year 0. Fit using the approximate-Bayesian or Bayesian-optimisation approach of
   DESIGN.md section 11. Group the targets by block (spending, coverage, employer, prices, deaths, financial strain, supply);
   weight blocks so that no block of near-identical targets (the 11 age-specific death rates, the 6 income bands) dominates.
   Prefer the PHC-basis payer shares to the total-NHE-basis shares, which are informational only.
2. **Freeze all parameters** (write the fitted parameter set to a file and hash it).
3. **Validate out of sample on 2020 to 2023** (`targets_2020_2023.toml`) with the same frozen parameters and the history
   scenario: real macro path, March-2020 pandemic shock, employer-mandate indexing, price transparency (2021),
   No Surprises Act (2022). Score only the levels and changes listed, with the policy changes the schema can express. Do not retune
   after looking. Expected qualitative results to check first: spending jump in 2020 driven by public programs
   (Medicaid and public health) while private insurance and out-of-pocket fall; unemployment-driven ESI dip in 2020; uninsured
   rate roughly flat to slightly falling through 2023; Medicaid enrollment rising monotonically under continuous enrollment.
4. **Later natural experiment: Medicaid expansion 2014 to 2016** (difference in differences). Run a 2012 start scenario (not yet
   built) with expansion in the states that adopted it on 1 January 2014 versus the same seeds without it; compare
   uninsured rate, Medicaid enrollment, uncompensated care and (long term) mortality with Miller, Johnson and Wherry (2021)
   as listed in DESIGN.md section 11. This needs a state-level expansion switch that the policy schema does not have.
5. Record for each target the pass/fail, the simulated mean and its band across seeds, and the source disagreement band,
   so a failure within source disagreement is distinguished from a real miss.

## Derived metric definitions (`derived:<name>`)

Needed from the runner; everything below is computed from `YearMetrics` and `GroupMetrics` for one measured year unless noted.

| name | definition |
|---|---|
| `disability_prevalence_18_64` | Share of people aged 18-64 in the work-limiting disability state at year end (`dis.prevalence_18_64`). |
| `medicare_under65_share` | People under 65 holding Medicare at year end over the whole population (`cov.medicare_under65`). |
| `ssi_recipients_share` | People receiving SSI in the last month of the year, all ages, over the population (`ssi.recipients_share`). |
| `medicaid_disabled_share`, `medicaid_disabled_spend_per_enrollee_usd` | People in the disability state who hold Medicaid at year end over the population; Medicaid's payments for their care of the year per such person. The sim has no waiver, residential or personal care beyond the home health and long-term care lines, so the spending is far below the MACPAC figure. |
| `service_per_capita_usd_<group>` | Billed spending of delivered care on the service lines of an NHE category (`hospital`, `physician_clinical`, `prescription_drugs`, `dental`, `home_health`, `nursing_care`) per person, all payers. |
| `nhe_per_capita_usd` | `(spending_total + admin_costs.total() + government public-health spending) / population` in dollars. If public health is not modelled, state so; targets mark it informational. |
| `nhe_total_usd_bn`, `nhe_share_of_gdp`, `nhe_growth_rate` | Informational aggregates; the sim has no GDP in its output. |
| `nhe_share_{private_insurance, medicare, medicaid, out_of_pocket, other}` | Share of NHE (includes investment, public health, administration). Informational. |
| `phc_share_out_of_pocket` | `spending_by_payer.out_of_pocket / spending_total`. |
| `phc_share_private_insurance` | `spending_by_payer.private_insurance / spending_total`. |
| `phc_share_public_total` | `spending_by_payer.public / spending_total`; real value is Medicare + Medicaid + other health insurance programs (VA, DoD, CHIP). |
| `phc_share_medicare`, `phc_share_medicaid`, `phc_share_other_health_programs` | Only computable if the sim splits `public` by program; otherwise compare their sum to `phc_share_public_total`. |
| `phc_share_other_third_party` | Roughly `(charity + uncompensated) / spending_total` plus public health and worksite programs. Loose. |
| `insurer_admin_share_of_nhe` | `admin_costs.insurer_admin / (spending_total + admin_costs.total())`. Do **not** use `admin_share`, which also contains provider billing cost. |
| `spending_share_top_{1,5,10}pct`, `spending_share_bottom_50pct` | Rank persons by annual spending in the year; share of total spending of the top 1%, 5%, 10%, and of the bottom 50%. Needs person-level annual spending output. |
| `uninsured_rate_age_{0_18,19_64,65_plus}` | Year-end uninsured count / population within the age band (`GroupMetrics` by age). |
| `uninsured_rate_fpl_{lt100, lt138, 100_199, 200_299, 300_399, ge400}` | Same, by household income as a percentage of the poverty level of the household (poverty guideline of the same year). |
| `uninsured_rate_change_vs_2019` | `uninsured_rate(year) - uninsured_rate(2019)`, in the same simulation run. |
| `coverage_share_{employer, medicaid, medicare, direct_purchase}` | Share of people holding that source at year end. Real values overlap (dual eligibles, Medigap); say whether the sim counts primary or any coverage. Direct purchase includes marketplace and Medigap in the ACS. |
| `marketplace_enrollment_share` | People on marketplace plans (subsidised or not) at year end / population. |
| `medicare_enrollment_share`, `medicaid_chip_enrollment_share` | People enrolled / population. |
| `medicaid_chip_enrollment_index_2019` | `medicaid_chip_enrollment_share(year) * population(year) / (same in 2019)` or simply the ratio of enrollment counts (headcount, not share). |
| `medicaid_chip_enrollment_growth_feb2020_to_apr2023` | `(enrollment at March 2023 - enrollment at February 2020) / enrollment at February 2020`; needs monthly or point-in-time enrollment. |
| `medicaid_expansion_jurisdictions` | Number of the 51 jurisdictions with Medicaid expansion in force; only if the schema ever models state expansion. |
| `esi_offer_rate_{3_9, 3_49, 50_199, 200_plus, firms_overall}` | Share of employers offering coverage in the size band; `esi_offer_rate_by_size` is indexed Micro (<10), Small (10-49), Mid (50-199), Large (200-999), Jumbo (1000+). KFF excludes firms under 3 workers, so use firm sizes 3 and up for comparison. |
| `esi_avg_premium_{single,family}_usd`, `esi_worker_contribution_{single,family}_usd` | Mean annual premium and worker contribution in dollars per covered worker by coverage tier. The sim must report tier (single versus family) to compare. |
| `esi_worker_premium_share_{single,family,nhe}` | Worker contribution / total premium, by tier or in total. `worker_premium_contributions / (worker_premium_contributions + employer premium contribution)` for the total. |
| `self_funded_share_of_covered_workers` | Enrollment-weighted share of covered workers in self-funded plans. The sim's `self_funded_share` is the share of offering employers, a firm count, so convert before comparing. |
| `hdhp_savings_option_share_of_covered_workers` | Share of covered workers in a high-deductible plan with a savings option. |
| `esi_avg_deductible_single_usd` | Average general annual deductible, single coverage, among covered workers with one. |
| `esi_enrollment_index_2019` | ESI enrollment headcount / the 2019 headcount. |
| `marketplace_benchmark_premium_monthly_usd` | Second-lowest-cost silver premium for a 40-year-old, average across rating areas, dollars per month, before credits. |
| `marketplace_avg_premium_after_aptc_monthly_usd` | Mean monthly premium paid by marketplace enrollees after the advance premium tax credit. |
| `private_to_medicare_hospital_price_ratio` | Mean private-payer price / Medicare price for hospital services, volume weighted. |
| `crude_death_rate_per_100k` | `deaths_total / mean population * 100000`. |
| `age_adjusted_death_rate_per_100k` | Direct standardisation of the sim's age-specific rates to the 2000 US standard population (the weights used by NCHS). |
| `death_rate_per_100k_age_*` | Deaths in the age band / mean population of the band * 100000. Bands: under 1, 1-4, 5-14, 15-24, 25-34, 35-44, 45-54, 55-64, 65-74, 75-84, 85+. |
| `infant_mortality_per_1000_births` | Deaths before age 1 per 1,000 births (requires a births output). |
| `deaths_ratio_to_2019` | `deaths_total(year) / deaths_total(2019)` normalised to the same population. |
| `covid19_underlying_cause_deaths` | Deaths whose underlying cause is COVID-19 in the pandemic shock model, scaled to the US (x 328.25M / sim population). |
| `medical_debt_collections_prevalence` | Share of adults (with credit records) with any medical debt in collections at year end. |
| `medical_debt_collections_outstanding_usd_per_capita` | `medical_debt_outstanding / population` in dollars, counting only debt that has gone to collections. |
| `medical_bankruptcies_per_100k` | `medical_bankruptcies / population * 100000`. The real value is contested (see below). |
| `hospitals_total`, `community_hospitals`, `community_hospital_beds_per_1000`, `physicians_patient_care_per_10k`, `rural_hospital_closures_per_year` | Supply targets; map the sim's `provider_count` and capacity outputs, rescaled. |
| `elective_volume_change_spring_2020` | Change in delivered elective/preventive episodes in the months the pandemic shock suspends them, versus the same months a year earlier. |
| `government_public_health_activities_usd_bn`, `non_medical_insurance_usd_bn`, `nhe_growth_*` | Informational NHE components for the 2020 spending-jump decomposition. |

## Known definitional mismatches between sim metrics and real statistics

1. **Spending**: `spending_total` is the price of care delivered, which maps to NHE *personal health care* ($9,676 per person in 2019), not
   total NHE ($11,487 per person; includes administration, net cost of insurance, public health, research and structures).
   `admin_costs` is "in addition" in the sim; in NHE, provider billing cost sits inside hospital and physician spending, and
   only government administration and the net cost of insurance are separate.
2. **Payers**: `PayerSplit` has one `public` bucket (Medicare + Medicaid + other programs), and `charity`/`uncompensated` buckets
   that NHE folds into "other third party payers" and into hospital revenue net of uncompensated care. Compare sums.
3. **Uninsured**: CPS ASEC counts people uninsured the whole calendar year (8.0% in 2019); ACS and NHIS count uninsured at the
   time of interview (9.2% and 10.3% in 2019); NHE's own estimate is 9.6%. The sim's `uninsured_rate` is a year-end gauge, so
   point-in-time sources are the better match, but the three sources differ by 2 to 3 points and also disagree on the sign of the 2020 change
   (CPS up 0.6 points, NHIS down 0.6). The 2023 value is 8.0% (CPS ASEC, Census P60-284) and 7.6% (NHIS); the 7.7% in the brief that
   commissioned this work was not found in either source.
4. **Age bands**: the sim's age 0-18 versus NHIS 0-17 and Census under 19; 19-64 versus NHIS 18-64. ACS point-in-time rates by age for 2019
   other than children were not retrieved.
5. **Self-funding**: KFF reports 61% of covered *workers* in self-funded plans; the sim's `self_funded_share` counts *employers*.
   No firm-level KFF number was found, and the params file's size-specific initial self-funded shares are unverified.
6. **ESI offer**: KFF surveys firms with 3 or more employees; the sim's Micro band includes firms under 3.
   KFF's firm-size categories (3-9, 10-24, 25-49, 50-199, 200-999, 1,000+) match the sim's bands except that the 10-49 rate is only
   given for 25-49 (77%) and 3-49 (54%).
7. **Mortality**: NCHS counts deaths by residents; population is Census estimates. The sim's age structure must be calibrated first or
   the crude death rate will miss for composition reasons. "Under 1" mortality is per 100,000 persons aged under 1, not per live birth.
8. **Excess deaths**: not provided as a target. The only verified series is observed deaths versus 2019 (`deaths_ratio_to_2019`), which includes
   population growth and ageing. A CDC/NCHS or peer-reviewed excess-death series was not obtained (search results: Bor et al., JAMA Health
   Forum, gives excess deaths relative to peer countries, a different concept; an OUP table gives 655,735 for March 2020 to February 2021
   and 586,505 for March 2021 to February 2022 but its authors were not identified). `deaths_attributable_to_forgone_care` is model-based and has no
   real analogue.
9. **Medical bankruptcy is contested**: Himmelstein et al. (AJPH 2019) find 66.5% of bankruptcies cite medical bills or illness-related income
   loss (about 530,000 a year, 162 per 100,000); Dobkin et al. (AER 2018), using hospital admissions linked to credit reports, find under 5%
   (about 4%, about 31,000 a year, 9 per 100,000). The target is the range, with a deliberately wide tolerance; the sim's attribution
   rule for `medical_bankruptcies` must be stated.
10. **Medical debt**: credit-report medical collections (17.8% of adults, June 2020, Kluender et al.; $81B to $140B outstanding)
    exclude unpaid bills not in collections and bills on payment plans. The 2019 prevalence is proxied by the June 2020 value.
11. **Medicaid enrollment**: NHE counts (72.9M Medicaid + 7.2M CHIP in 2019, average over the year) exceed the CMS point-in-time counts (about 71M in
    February 2020). Use the index and growth targets for validation, and the share range for calibration.
12. **Marketplace**: OEP plan selections (11.4M for 2019) exceed effectuated enrollment (about 9.7 to 9.8M). Net premiums after credits cover plan
    selectors, not all enrollees.
13. **Prices**: RAND private-to-Medicare ratios are for employer-sponsored plans, inpatient plus outpatient hospital, from claims of
    participating plans (mix shifts caused the 2018 to 2020 fall from 247% to 224%). No 2019 value is published.
14. **Spending concentration**: MEPS covers the civilian non-institutionalised population (the sim includes everyone) and underrepresents very
    high spenders; MEPS 2019: top 1% 20.7%, top 5% 48.8%, top 10% 65.0%, bottom 50% 3.0%.
15. **Macro**: `avg_unemployment_rate` targets reproduce the exogenous input, so they check the macro file, not the model.

## Policy changes the history scenario cannot express (schema gaps)

The scenario encodes what `Policy` and `PolicyPatch` can: employer-mandate penalty and affordability indexing (2019 to 2023), hospital
price transparency (`prices.posted_prices` false until 1 Jan 2021) and the No Surprises Act
(`prices.surprise_billing_protection` false until 1 Jan 2022), plus a Pandemic shock in March 2020. Not expressible, with the simulation month
(0 = January 2017) and the params key where one exists:

| change | date | month | gap |
|---|---|---|---|
| Individual mandate penalty $0 | 1 Jan 2019 | 24 | No field; `coverage.aca.mandate_penalty` is a static param already 0. 2019 starts after repeal, so the initial state is correct; only needed for 2014 to 2018 runs. |
| ARPA enhanced premium credits (no 400% FPL cliff, 8.5% cap) | April 2021 (law signed 11 March 2021); extended by the IRA through 2025 | 51 | `coverage.aca.enhanced_subsidies` is a static 0/1 param, not time-varying; there is no `[[policy.changes]]` field. Add a field (for example `coverage.aca_enhanced = true` in `PublicCoverage::CurrentUs`) so a patch can turn it on. |
| Medicaid continuous enrollment (FFCRA) | from March 2020; ended 1 April 2023 | 38 to 75 | No field. `coverage.medicaid.procedural_loss_monthly` (0.006) is a static param; a patch would set it to about 0 in months 38 to 74 and restore it after. |
| Medicaid expansion in additional states | ID, UT, NE 2020; OK, MO 2021; SD, NC 2023 | 36 to 83 | `coverage.medicaid.expansion_share` is static and the sim has no states (20 synthetic regions). |
| Medicaid unwinding | April 2023 onward | 75 | Same as continuous enrollment. |
| FFCRA 6.2-point Medicaid FMAP increase | from 2020-Q1 | 36 to 83 | No state finance. Affects the 2020 federal versus state split only. |
| State surprise-billing laws, Provider Relief Fund and PPP | before 2022; 2020 to 2021 | n/a | No fields. Provider Relief Fund explains part of the 2020 public-health spending jump (not itemised in the NHE tables used). |
| Telehealth expansion, HDHP telehealth safe harbour, insulin cap | 2020 to 2023 | n/a | Not modelled. |

The history scenario uses `start_year = 2019` (a field the runner agent is adding to `Scenario`; until it exists the scenario fails
to load because `Scenario` denies unknown fields). Months are counted from January 2017 (month 0) because the scenario uses two
warm-up years before measured 2019; the macro CSV for that scenario is `data/macro/us_2017_2024.csv`.
