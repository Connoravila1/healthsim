# Known gaps

What the simulation does not do, or does only roughly, as of the first end-to-end build. Nothing here is hidden
tuning; each item is a simplification or a defect that is known and not yet fixed. Items marked **(defect)** make
results wrong, the rest are deliberate simplifications.

## Model results that are currently off

* **(defect) Uninsured share about 50-60% against about 9% in 2019.** Workers offered employer coverage take it up
  at about 15%; children are about 52% insured. Under investigation in hs-coverage (choice and affordability).
* **(defect) Spending per person about $1,100 (3,000 people) to $2,300 (20,000 people) against about $9,700.**
  Decomposition (20,000 people, insured patients): potential spending if every need were delivered at the observed
  prices is about $7,000 per person-year; actual is about $2,200. Delivery refuses about a third of needs, mostly
  for capacity (queue longer than the allowed window): primary care utilisation is 2.3 times capacity, lab 1.9,
  rehabilitation 1.9, telehealth 3.0, while inpatient care sits at 0.2-0.6. The health model's need rates per
  service line and delivery's seeded capacity per service line are not on the same scale. Prices per unit
  and the units per need are in the right range (see the decomposition in the integration report).
* **(defect) Capacity scales badly with the sample size.** At 3,000 people spending per person is a third of the
  20,000-person figure because a region of 150 people holds one or two provider agents.
* **Price index.** The index is chained (same providers, month to month) so openings and closures do not
  move it. Over a 20-year run it still reports about 7% a year on average (primary care 10%, specialist visits 8%),
  while the capacity-weighted mean private rate of all providers grows 2-3% a year for most lines and 6% for
  primary care and telehealth (clinician wage scarcity). The providers that stay in the sample grow their rates
  about 10% a year in the annual pairs but only about 6% over their whole life, which points at fast-rising
  providers that later close and are replaced by new ones at lower rates. Not resolved; the index is a reported
  series and does not feed spending.

## Disabled people, post-acute care, hospice and dental care (added to close the public-spending gap)

* **Spending is still below NHE.** Spending per person is about $8,000 (30,000 people, 2019 calibration) against
  $9,676 of personal health care. The gap is public money: Medicare pays about 20% of spending against 23%,
  Medicaid about 4% against 17%, and people 65 and over cost about $13,000 a year against about $22,000. Outpatient
  physician and clinical services are about $1,100 a person against $2,382 in the NHE, while retail drugs run
  about $1,550 against about $1,020. The needs generated for older people do not carry the volume of procedures,
  tests and outpatient hospital care that Medicare pays for, and drugs are priced above the NHE basis.
* **Medicaid long-term services and supports are mostly missing.** Medicaid pays for care in the model but not for
  waiver home- and community-based services, residential and personal care, which are about half of Medicaid
  spending on people with disabilities. Medicaid pays about $2,200 a year per enrollee in the disability state
  against about $20,000 in the MACPAC data.
* **The disability state is a stand-in for SSA-level disability.** It starts from exogenous onset and exit
  hazards and from health-driven exits from work; its prevalence (about 6% of ages 18-64 with the health onsets)
  runs a little above the SSA-based 5.7%, while SSI recipients (1.9%) run below the 2.5% of the population.
* **Dental stand-alone plans pay but do not charge premiums**, and their claims are not booked to an insurer. Rider
  shares by plan type are set from NADP survey shares, not fitted. Dental annual maximums apply to private plans
  only. Medicare Advantage dental uses the same design as private plans.
* **Hospice does not displace other care** of a dying person, and eligibility is a threshold on the monthly death
  hazard, not a physician's prognosis. Home health is not limited to the homebound, and durable medical equipment
  is folded into home health visits.
* **A few people keep the disability flag past 65** (about 0.1% of those aged 65 and over).

## Long-run behaviour (checked by `crates/hs-sim/tests/long_run.rs`)

* **Mortality is too high.** Deaths run about 1.2% of the population in year 0 (the US had 0.87% in 2019) and
  age-adjusted rates are about 30% above NCHS 2019 (929 against 715 per 100,000), most of it at ages 35 to 74.
  With net immigration at 0.27% a year and births at about 1.0%, the 20-year population still falls about 0.2% a
  year instead of growing 0.5%. Mortality needs its own calibration pass in hs-health.
* **Insurers consolidate to one or two firms in a 20,000-person sample** (six at the start). Failures are
  endogenous (underpriced products, thin capital); entry of start-up insurers does not keep up. Coverage stays
  stable because employers are re-homed on a failure and carriers must keep their last group product.
* **Clinician wage scarcity** drives primary care and telehealth unit costs up 5-6% a year for 20 years
  (`delivery.workforce.wage_scarcity_response`, cap 12%); entrants respond slowly. Other lines grow 2-3%.

## Model simplifications reported by the component crates

* **Capitation is not risk-adjusted.** Capitated plans are paid a flat amount per member, so they gain from
  selecting healthy people and lose from sick ones.
* **Lender capital is not updated by repayments or discharges.** `Coverage::lender_repaid` and `lender_accrue`
  exist but nothing calls them; medical credit lenders never run out of capital and never earn on loans.
* **Diagnosis-trigger cash indemnity is never paid.** Contracts that pay a lump sum on a diagnosis are sold and
  priced but the payment event is not wired to the health model.
* **Delivery: small practices lose money.** Independent small practices often run at a loss in the seeded state and
  close in the first years (being reworked in hs-delivery).
* **Health under-models causes of death at 85 and over.** Age-specific mortality above 85 relies on the general
  hazard, not on cause-specific models (dementia, frailty, falls).

## Runner and integration

* **Entrepreneurship and job change are wired but not validated.** Founding of providers, insurers, ministries,
  advisers, information firms and lenders follows rules in `params/market/market.toml`; nobody has checked the
  rates against data. Job-change offers evaluate a share of workers each year.
* **LLM deciders.** Care-seeking can be driven by an outside decider (tested with a function decider, batched
  through `LlmDecider::decide_many`). The Python service path has not been exercised in the runner.
* **Policy changes at a fork.** `World::set_policy_timeline` swaps the timeline at a month boundary; components
  that cache policy (coverage, delivery) pick it up through their change hooks, but only a change of the whole
  timeline is supported, not an edit of dated changes after the fact.
* **Dated parameters.** Delivery, coverage and the market re-read their parameters on a dated change; hs-health and
  hs-population do not (their parameters do not change in any current scenario). Parameters whose `[low, high]`
  range is one point (poverty guidelines, applicable-percentage tables) cannot be scheduled until the range is
  widened.
* **Regions.** Care is local to a region; with a small sample and 20 regions each region has few people and
  very few providers. Use fewer regions for samples under 20,000.
* **Sample scaling of enterprise dollar figures.** Fixed costs, capital floors, launch and licence costs and adviser
  capital are multiplied by sample size over represented population. Other absolute amounts in the parameter files
  (for example the carrier reinsurance attachment) are not scaled.
* **Money-conservation checks** cover care episodes (billed = written off + payer split, every collection part
  sums), not premiums, taxes and enterprise capital. Those are checked inside hs-coverage's own tests.
* **Search.** The policy space has 12 dimensions with discrete levels; the surrogate model is an extension point
  with no implementation. Robustness uses draws where each parameter is replaced with probability 0.15 by a
  uniform draw from its `[low, high]`, not all at once.
* **Calibration report.** Sixty-odd `derived:` targets are not computable (marketplace premiums, ESI premiums by
  tier, hospital counts, spending concentration, age-specific death rates, COVID deaths) and are reported as
  "not computed". Uninsured shares by age use the sim's age groups (0-17 and 65+), not the survey bands.
