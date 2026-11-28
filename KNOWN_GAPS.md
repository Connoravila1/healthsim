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

* **Spending is close to NHE in total and by service group, but the payer mix is off.** At 30,000 people spending
  per person is about $9,046 of personal health care against $9,676. By group (dollars per person, model against
  NHE 2019): hospital care about 3,930 (3,620), physician and clinical services about 2,160 (2,380), prescription
  drugs about 1,070 (1,017), dental about 458 (440), home health about 279 (347). The payer mix is
  listed under the 2026-11-28 passes below; the remaining gap is Medicaid, not the total. Physician and clinical services are made of visits, office work (tests and procedures of
  a visit), the professional fees of hospital care and physician-administered drugs; those three additions are
  assumptions graded as such in `params/health/health_professional.toml`, not measurements.
* **Retail drug prices are net of rebates by construction.** Brand and specialty unit costs were lowered about
  40% and 35% so that the line matches the NHE basis (which is net of manufacturer rebates); the model has no rebate
  flow between manufacturers, pharmacy benefit managers and insurers, so patients' coinsurance applies to the net
  price, understating out-of-pocket drug costs. Older people's generic fills (about 25 to 30 a year at 65 and over)
  stay below the roughly 50 claims per Part D enrollee.
* **Medicaid long-term services and supports are in, at about the real total, with a modelling shortcut.** Long-term
  care (care days a month at three dependency levels) stands for nursing-home care, personal care and
  home- and community-based services together. A stable share of people under 65 in the disability state needs it
  (`health.disability.hcbs_share`); frailty thresholds for older people were lowered so that about 40% of people 85
  and over need it. Medicaid pays about $10-11k a year per enrollee in the disability state against $15-26k, and the
  nursing-care group (skilled nursing plus long-term care) is about $790 a person against the $526 of the NHE
  nursing-care category, because the group also holds community services that the NHE counts elsewhere. Custodial
  care is excluded from every private plan. Medicaid managed-care capitation is not modelled: Medicaid pays claims at
  its fee schedule (hospitals at about 0.94 of Medicare through an uplift for supplemental payments), whereas NHE
  counts capitation payments, with their plan administration, as Medicaid.
* **Hospice**: about 48% of deaths at 65 and over are in hospice (NHPCO: about 51%). A death within a
  three-month window is read from the positional death draw (a prognosis), so sudden deaths are not in hospice; the
  earlier hazard threshold alone gave 7%.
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

* **Mortality is too high, and the excess is care gaps, not the baseline.** Crude deaths are about 1.13% of the
  population in year 1 (NCHS 2019: 0.87%); age-adjusted 890 against 715 per 100,000. The all-care baseline
  (`crates/hs-health/examples/mort_age.rs`) is close to the life table; the excess comes from deaths that follow
  gaps in care and forgone care in the integrated world. The gap hazard is scaled by 0.4
  (`health.general.gap_hazard_scale`, an estimate, not fitted to a source). The 2-year warm-up also ages the 2019
  pyramid, which raises the crude rate. Infant deaths are about 2 per 30,000-person run, so the infant targets pass
  or fail by chance. Death rates now use person-years (people alive plus half the deaths) as the denominator.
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

## Scenario comparisons (2026-11-28 financing pass)

What was wrong: single payer was nearly free (its own first-year net spending was taken as already paid for and taxes
reached only savings), and the mandate left about 45% uninsured. Both are fixed (see DESIGN.md, "Financing and scenario
fairness"). What remains, so that comparisons are read with it in mind:

* **No realised moral hazard.** The utilisation multiplier of a plan (`util_mult`) enters the premium an insurer
  charges but not the care delivered: needs come from the health model and only the seek-or-forgo decision responds to
  cost sharing. Universal coverage therefore raises volume only through care that used to be forgone. This is why
  single payer at Medicare rates shows national spending 30% to 40% below the baseline, against about -2% to +2% in
  the CBO 2020 single-payer options as recalled (not verified): the model has the price cut and the administrative
  saving but not the rise in volume that offsets them in those estimates. Likewise `ucc_*` (about -30%).
* **Clinician supply does not respond to pay.** Wages follow macro growth and scarcity; entry, retirement and
  immigration do not depend on what payers reimburse. Single payer reduces capacity only through provider exits and
  contraction (providers about 45% fewer in the first measured year), and waits rise there (primary care about +30%,
  specialists about +15% to +30%, inpatient surgery several times) but fall back as providers re-enter.
* **The reference baseline is the model's own.** `coverage.public.baseline_general_revenue` ($3,700 per person, 2019
  dollars) is the baseline's net public spending in the first measured year at 30,000 people; the model's Medicaid is
  below the real one (about 10% of personal health care against 17%), so the real reference is higher, and VA, DoD and
  public health are not in it. The income exponent of the levy (0.15) and a deficit share of 0 are guesses.
* **Tax relief is not paid in the first 36 months** (the start-up spending ramp would otherwise pay out a tax cut), and
  consumption absorbs most of a levy because households keep their saving rate on take-home pay; the loss of
  consumption is not measured.
* **Insurer markets are fragile at small samples.** In `baseline_us` every seeded carrier fails or is shuttered within
  about 12 years (fraud catches, thin capital) and start-ups replace them only slowly. Under the mandate a guarantee
  fund and the public basic plan keep everyone covered (uninsured 3% in the first measured year, 0.1% at year 19),
  but in the 20-year bundle the private market has dissolved by about year 9 and the public basic plan, which has no
  premium and Medicare-level prices, then covers most people: government spending goes from $3,800 to $8,400 a person
  and total spending from $14,600 (everyone at commercial prices) to $11,700, with primary-care waits of 40 days. Read
  the mandate's long-run rows as the fallback's. The fund's top-ups also hide pricing errors. Medicare and Medicaid do
  not run under the mandate: older and poor people buy subsidised private plans.
* **Spending counts billed but uncollected care.** `free_market` shows spending only about 10% below the baseline with
  58% uninsured because the uninsured are billed the chargemaster and the unpaid part is still spending.
* **The employer exclusion's tax expenditure** is not netted against single payer's financing; wages absorb 40% to 100%
  of the premium employers stop paying (`esi_pass_through_share`).

## Left over from the 2026-11-28 calibration passes

* **Payer shares of personal health care** (30,000 people, 2 runs; NHE 2019 in brackets): Medicare 22.1% (23.4%),
  Medicaid 9.7% (17.2%), private insurance 42.7% (32.6%), households 17.0% (13.1%), other health programs 2.1%
  (4.3%), other third parties 6.4% (9.4%). Spending is now $8,600 a person ($9,676; see below). The three payers that fall short
  (Medicaid, other programs, other third parties) are about $1,200 a person; private insurance and households are
  about $1,000 over. This pass fixed: children holding both Medicaid and a family plan (36% of Medicaid children
  before, about 3% now; Medicaid per enrolled child $1,320 to $1,850), the Medicare deductible and coinsurance
  (a stay now costs the Part A deductible and nothing more; the blended $1,700 deductible and 20% on every service
  is gone, Medicare $8,100 to $9,000 per enrollee), and employer plan deductibles and out-of-pocket maxima.
* **Maternity and newborn care are fixed**: 3.0% of spending (was 6.7%; about 2.5% in NHE-based figures, recalled,
  not verified). Conception is now timed from births per 1,000 women net of blocked time, early losses no longer
  cost a delivery, and newborn intensive care is by risk group (late preterm, heart defect, other anomaly). The
  newborn-care shares are estimates. Because delivery was overstated, total spending fell to $8,600 a person
  (target $9,676, within 8% needs $8,902), and spending per capita now fails.
* **The age profile is still too flat.** Spending of people 65 and over is about $15,000 against about $22,000 (CMS
  age tables scaled to 2019), 19 to 64 about $8,300 and children $2,700. The structural cause is categories the
  model lacks (equipment, other professional services, other residential and personal care: about $1,300 a person,
  mostly for the old), low Part D and low Medicare spending per enrollee. Prices were not changed for this.
  Added: a terminal hospital stay in the last months of life (`health.postacute.end_of_life_*`, probability
  0.25 a month, estimated) and long hospital stays (6% of stays at 5 times the mean, estimated). Together they move
  the top 1% share from 15.6% to 16.5% (target 20.7%); it is not forced further.
* **Long-term care under 65** was lowered by cutting the community-services share of disabled people from 0.35 to
  0.25 (estimate); nursing care is $730 a person against $526.
* **Medicaid per enrollee is still low**: adults about $2,800 (non-disabled) against about $4,500, disabled about
  $11,900 against $20,000 or more, children $1,850 against about $2,900; hospital care is 7% Medicaid against about
  17%. Managed-care capitation does not change the personal health care share (plan administration is outside it),
  so it is not modelled.
* **Employer plan mix.** Employers put about 50% of single workers in the high-deductible plan and 40% in the HMO
  against 30% and about 14% in KFF 2019, so the mean deductible among workers who have one is $2,180 against
  $1,655 (target fails). Deductibles and maxima per plan type are parameters (`coverage.group.*`) and were recalled
  from KFF 2019, not looked up. Individual-market designs still carry 2025 limits.
* **Uninsured people pay about $1,900 each** (MEPS has them near $700); they are billed the chargemaster.
* **Side effects of earlier passes**: the share of spending of the top 1% of people is 16% (target 20.7%) because
  long-term care and hospice spread spending over more people; medical-debt outstanding is above its band.
* **Physician fee components are assumptions.** The units of office work (0.4 per primary care visit, 0.6 per specialist visit) and professional fees of hospital
  care are set to reach the NHE category and are not measured separately.
