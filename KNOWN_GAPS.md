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
* **Price index.** The index is now chained (same providers, month to month) so openings and closures do not
  move it. What is left is real: list prices of overloaded service lines rise 10-25% a year.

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
