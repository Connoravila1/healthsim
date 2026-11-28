# ACA timeline, 2010 to 2019: provisions and changes that affect coverage, premiums or access

Each entry has a date, what happened, its source, and what the model (scenario `scenarios/history/us_2012_2019_aca.toml`)
can and cannot express. "Month" is the simulation month (month 0 = January 2010). Items marked UNVERIFIED are from memory
and were not re-read from a primary source in this pass; treat dates and amounts as approximate.

Source key: FR = Federal Register (read in full for the cited rule); IRS Q&A = IRS, Questions and Answers on Employer Shared
Responsibility Provisions (read); Rev. Proc. = IRS revenue procedures (read for the cited tables); Census = Census Bureau
P60 reports and Health Insurance Historical Tables (read); CMS = CMS effectuated-enrollment tables and NHE tables (read);
KFF = KFF state indicators and Employer Health Benefits Surveys (read, except 2014 and 2015, which could not be retrieved).

## 1. Provisions in force before the measured window (warm-up, 2010 and 2011)

| Date (month) | Provision | Source | Model |
|---|---|---|---|
| 2010-03-23 | ACA enacted (Pub. L. 111-148, amended by 111-152). | statute | n/a |
| 2010-06 to 2014-01 | Pre-Existing Condition Insurance Plan (federal and state high-risk pools; about 100,000 enrolled at the peak). UNVERIFIED enrollment. | HHS | Cannot: no high-risk pool. Nearest knob: `policy.safety_net` = `born_sick_backstop` is a different mechanism (a funded backstop); not used. Feature needed: a subsidised high-risk pool with an enrollment cap and premium ceiling. |
| 2010-09-23 (8) | Dependent coverage to age 26 for children on a parent's plan (grandfathered employer plans had to offer it only if the child had no other employer offer until 2014). Effect 2010-2012: about 2 to 3 million young adults gained coverage (UNVERIFIED magnitude). | statute (PHSA 2714) | Cannot be dated or switched: the age-26 rule is hard-coded (`dependents_of`, age < 26) so it is on for the entire run, including the pre-ACA warm-up. The 2012 to 2013 young-adult uninsured rate will therefore reflect it correctly by accident, but a counterfactual without it is impossible. Feature needed: a policy field `dependent_coverage_age`. |
| 2010-09-23 (8) | Rescissions banned (except fraud); lifetime dollar limits on essential benefits banned; annual limits phased out (restricted until 2014, banned from 2014); under-19 pre-existing condition exclusions banned; preventive services without cost sharing in non-grandfathered plans (plan years starting on or after this date). | statute (PHSA 2704, 2705, 2711, 2712, 2713) | Partly: `insurance.rescission_banned` dated at month 8. Preventive no-cost-sharing and annual/lifetime limits ride on `insurance.essential_benefits`, which the model switches on at 2014-01 (month 48); the 2010 to 2013 dates are not separable. |
| 2011-01-01 (12) | Medical loss ratio floor: 80% (individual and small group), 85% (large group); rebates paid from 2012. | statute (PHSA 2718); 45 CFR 158 | Yes: `insurance.mlr_min` = 0.80 at month 12; the large-group increment is `coverage.rating.large_group_mlr_add`. Rebates are not paid out as a separate cash flow (cannot). |
| 2010 and 2011 | Early Medicaid expansions: several states or the District of Columbia covered adults without children before 2014 (for example through waivers or local programs). UNVERIFIED list. | CMS | Cannot: the model has no state-level history. The scenario sets `expansion_share` = 0 before 2014. |
| 2010 to 2013 | Early Retiree Reinsurance Program (2010 to 2014, $5 billion), Part D donut hole closing, small-employer tax credit (2010), Medicare payment changes. | statute | Cannot (no early-retiree reinsurance; Medicare payment changes out of scope). |

## 2. 2014: the coverage provisions

| Date (month) | Provision | Source | Model |
|---|---|---|---|
| 2013-10-01 (45) | Marketplace open enrollment begins (to 2014-03-31; extended to 2014-04-15 for people who had started). Healthcare.gov failed at launch. Plan selections 2014: 8.02 million. | CMS; KFF (plan selections 8,019,763) | Cannot: no enrollment window or website failure. Plan selection happens at the annual choice. Feature needed: an enrollment-window and friction parameter on the choice model. |
| 2014-01-01 (48) | Guaranteed issue and renewal in the individual and small-group markets; ban on pre-existing-condition exclusions and health-status rating. | statute (PHSA 2701, 2702, 2703) | Yes: `insurance.guaranteed_issue = true` at month 48. |
| 2014-01-01 (48) | Modified community rating: premiums vary only by age (3:1 limit), geography, family size, tobacco (1.5:1). | statute (PHSA 2701) | Yes: `insurance.community_rating = "modified_community"`; the model has the age curve but not tobacco or geographic rating areas (it has 20 regions). |
| 2014-01-01 (48) | Essential health benefits, actuarial value tiers (bronze 60, silver 70, gold 80, platinum 90), out-of-pocket maximums, annual limits banned. | statute (PHSA 2707, ACA 1302) | Yes: `insurance.essential_benefits = true`. The AV tiers are the product menu. |
| 2014-01-01 (48) | Catastrophic plans only for people under 30 or with a hardship exemption. | ACA 1302(e) | Yes: `insurance.catastrophic_plan_restricted = true` (parameter `coverage.aca.catastrophic_max_age` = 30). |
| 2014-01-01 (48) | Premium tax credits (100% to 400% of the federal poverty level; required contribution rises with income); cost-sharing reductions in silver plans for incomes of 100% to 250% of FPL. Credits use the benchmark (second-lowest-cost silver) plan; credits are indexed (applicable percentages). | statute (IRC 36B); Rev. Proc. 2014-37 (2015 table, 2.01% to 9.56%), 2014-62 (2016), 2016-24 (2017), 2017-36 (2018), 2018-34 (2019) | Yes: `policy.coverage.aca_subsidies = true` at month 48; tables set in `param_overrides` (2014, UNVERIFIED) and `param_schedule` (2015 to 2019, from the revenue procedures). Applicable percentage 2014 = 2.0, 3.0-4.0, 4.0-6.3, 6.3-8.05, 8.05-9.5, 9.5%. The FPL used by the model is 2010 guidelines scaled by the model's price level (statutory credits use the prior year's guideline: the model uses the current year's indexed value, a small difference). |
| 2014-01-01 (48) | Marketplaces (federal Healthcare.gov and state-based); standardised metal plans; navigators and assisters (federal navigator grants about $67 million a year, 2014 to 2016, UNVERIFIED amount). | statute (ACA 1311) | Partly: the model has an exchange segment (`on_exchange` products). Marketplaces appear as the individual segment with credits. Navigators: cannot. |
| 2014-01-01 (48) | Individual mandate: penalty for months without minimum essential coverage, the greater of a flat dollar amount per adult (half for a child) or a percentage of household income above the filing threshold. 2014: $95 or 1%; 2015: $325 or 2%; 2016 to 2018: $695 or 2.5%; family cap three times the adult amount (2016 on: $2,085); capped at the national average bronze premium. Exemptions: hardship, income below filing threshold, premium above 8% (8.05% in 2014; 8.13% 2015; 8.16% 2016; 8.16% 2017; 8.05% 2018 UNVERIFIED) of income, no Medicaid offer in non-expansion states (the coverage gap). | statute (IRC 5000A); IRS | Partly: `coverage.aca.mandate_penalty` scheduled $95, $325, $695, $695, $695, $0; the model uses a flat amount times min(2, adults). The percentage-of-income alternative (which exceeds the flat amount for incomes above roughly $27,000 to $37,000) is not modelled, so the simulated penalty is lower than the actual penalty for middle- and high-income uninsured people. Exemptions: not modelled. Feature needed: a percent-of-income penalty with a cap and a filing-threshold floor, and hardship exemptions. |
| 2014-01-01 (48) | Medicaid expansion to 138% of FPL for adults under 65, with a 100% federal match for 2014 to 2016, 95% in 2017, 94% in 2018, 93% in 2019, 90% from 2020. NFIB v. Sebelius (2012-06-28) made the expansion optional. Twenty-five jurisdictions (24 states and DC) expanded on this date. | statute (ACA 2001); NFIB v. Sebelius; KFF | Partly: share of regions in expansion via `coverage.medicaid.expansion_share` (0.53 by mid-2014 as a population share). The model has no states, so state-by-state analysis is impossible; the federal match is not a feature. Feature needed: a state level (or a list of expansion regions by date) and a federal match rate. |
| 2014-01-01 (48) | Employer shared-responsibility payment (originally due 2014): $2,000 per full-time employee (minus the first 30) for employers with 50 or more full-time equivalents that do not offer coverage to 95% of full-time employees and have at least one employee receiving a premium tax credit; $3,000 per employee receiving a credit if coverage is offered but unaffordable or inadequate. Delayed. | IRS Q&A; Treasury Notice 2013-45 (2013-07-02) | Yes (as delayed): initial `employer.mandate = none`. |
| 2014 (year) | "Keep your plan" transitional policy: non-compliant 2013 plans could be renewed through 2014 (extended to 2016, 2017 and later by CMS letters). Large numbers of people kept pre-ACA risk-rated plans. UNVERIFIED dates of extensions. | CMS bulletins (Nov 2013 onward) | Cannot: the model switches all plans to the new rules on 2014-01-01. Feature needed: a share of grandfathered or transitional policies with old rules and an expiry schedule. This probably overstates the 2014 to 2015 individual-market risk pool shock and understates the early premium path. |
| 2014 to 2016 | Three Rs: temporary reinsurance (2014 to 2016, $10B/$6B/$4B, funded by a fee on all private plans), risk corridors (2014 to 2016; insurers were paid only a fraction of the amounts owed for 2014 (about 12.6%, UNVERIFIED) until the Supreme Court's Maine Community Health Options (2020) decision required payment in full), permanent risk adjustment. | statute (ACA 1341, 1342, 1343); CMS reports (read: 2014 reinsurance and 2015 risk corridor summaries) | Cannot: no reinsurance, risk corridor or risk-adjustment transfer. Premiums for 2014 to 2016 reflect the three Rs in reality (they masked some adverse selection and underpricing until 2017). Feature needed: insurer-side transfers keyed to risk scores and a loss-ratio corridor. |
| 2014 to 2016 | Co-op loan program: 23 consumer-oriented and operated plans funded; 18 had closed by the end of 2016 (UNVERIFIED count), cutting choice in several states. | CMS; GAO | Cannot: no entrant or exit schedule for named insurers. Feature needed: scheduled insurer exits by region. |

## 3. 2015 to 2016: the mandate phase-in and premium pressure

| Date (month) | Provision | Source | Model |
|---|---|---|---|
| 2015-01-01 (60) | Employer mandate applies to employers with 100 or more full-time equivalent employees; the 4980H(a) offer threshold is 70% of full-time employees in 2015 (95% from 2016); $2,080 per full-time employee (adjusted $2,000; $3,120 for the 4980H(b) penalty). Affordability: 9.56%. | IRS Q&A; Rev. Proc. 2014-37 | Yes: `employer.mandate` = some, 100 FTE, $2,080, 9.56% at month 60. The 70% transition threshold cannot be expressed (the model uses one offer test). The 30-FTE exclusion and the 4980H(b) per-credit penalty ($3,000 base) are not modelled (single per-FTE amount). |
| 2015-01-01 (60) | Pennsylvania (+ Indiana Feb 1, Alaska Sep 1) expand Medicaid; 30 jurisdictions by the end of 2015. | KFF; ACS state tables | Yes (as population share): `expansion_share` 0.60. |
| 2015-11-01 (70) | Open enrollment 2016: November 1 to January 31. Plan selections 2015: 11.69 million; 2016: 12.68 million (peak). | KFF/CMS | Cannot (no enrollment window). |
| 2015 to 2016 | Large premium increases for 2017 (benchmark +21.7% in the 2017 plan year: $299 to $359) as insurers repriced after the three-R margin and risk-pool surprises; UnitedHealthcare, Aetna and Humana exits announced for 2017. UNVERIFIED insurer-exit details. | KFF benchmark series (read: $273, $276, $299, $359, $481, $478) | Partly: the benchmark premium is an output of the pricing and entry model. Exits are not scheduled. |
| 2016-01-01 (72) | Employer mandate extends to employers with 50 or more full-time equivalents; offer threshold 95%; $2,160; affordability 9.66%. Montana (Jan 1) and Louisiana (Jul 1) expand: 32 jurisdictions. | IRS Q&A; Rev. Proc. 2014-62; KFF | Yes: `employer.mandate` fte_threshold 50, penalty $2,160, 9.66%; expansion share 0.61. |
| 2016 | Mandate penalty is $695 or 2.5% of income, the maximum under the original law. | IRS | Yes (flat only). |
| 2016-10-31 | Final rule: short-term limited-duration insurance limited to less than 3 months (from 2017-01-01), with a notice that the coverage is not minimum essential coverage. | FR 81 (210) pp. 75316-75327 (read) | Yes: `insurance.short_term_restricted = true` at month 84; `coverage.aca.short_term_months` = 3. The model's restriction ends such plans after the stated months for an exposed share (`coverage.aca.short_term_enrollment_share`, default 0.5, an assumption). |

## 4. 2017 to 2019: rollbacks and market stabilisation

| Date (month) | Provision | Source | Model |
|---|---|---|---|
| 2017-01-01 (84) | Employer payment $2,260, affordability 9.69%; short-term plans restricted to under 3 months (above). | IRS Q&A; Rev. Proc. 2016-24; FR 81 | Yes. |
| 2017-01-20 | Executive Order 13765 directs agencies to minimise the ACA's burdens (waivers, fewer enforcement actions); the IRS stopped rejecting returns that omitted a mandate payment (2017-02). UNVERIFIED details. | White House; IRS | Cannot: enforcement intensity is not a parameter. The penalty path is as written; actual compliance with the mandate was lower after 2017 enforcement was loosened. Feature needed: a penalty-collection rate. |
| 2017-04-18 | CMS Market Stabilization final rule: shortens open enrollment for the 2018 benefit year from Nov 1 to Jan 31 to Nov 1 to Dec 15 (HealthCare.gov); tighter special-enrollment verification; broader actuarial-value de minimis range; allowed insurers to require payment of past-due premiums. | FR 82 (73) pp. 18346-18382 (read) | Cannot: no enrollment window. Feature needed: an enrollment-window length that reduces the probability of selecting a plan, plus a special-enrollment gate. |
| 2017-08 (about 91) | Navigator grants cut by 41% (from $62.5 million to $36.8 million) for the 2018 plan year, and CMS advertising and outreach cut by about 90% (to $10 million). UNVERIFIED amounts (recalled from CMS announcements). | CMS | Cannot. Feature needed: an information or friction parameter by year that moves enrollment among the eligible. |
| 2017-10-12 (93) | The administration ended federal payments for cost-sharing reductions (payments stopped after the October 2017 payment). Insurers raised silver plan premiums ("silver loading") for 2018, raising the benchmark and therefore the premium tax credit, making many bronze and gold plans cheaper after credits. Benchmark premium: $359 (2017) to $481 (2018). | HHS; KFF benchmark series (read) | Cannot: CSRs are modelled as a plan-design feature funded by the programme, not as a federal payment to insurers that can stop. Feature needed: an insurer-funded CSR with premium loading on silver plans (so the benchmark and credit rise), and credits computed on the loaded benchmark. This is the single provision most likely to explain a miss in 2018 net premiums and in the gold/bronze mix. |
| 2017-12-22 | Tax Cuts and Jobs Act: individual mandate penalty reduced to $0 for months after 2018-12-31 (the mandate itself remains). | Pub. L. 115-97 section 11081 | Yes: `coverage.aca.mandate_penalty` $0 from 2019 (schedule). Effects on the 2018 plan year (anticipation) cannot be separated. |
| 2018-01-01 (96) | Employer payment $2,320, affordability 9.56%. | IRS Q&A; Rev. Proc. 2017-36 | Yes. |
| 2018-01 to 2019-03 | Medicaid work and community-engagement requirements: CMS guidance (2018-01-11); Kentucky approved (2018-01), Arkansas Works requirement began 2018-06-01 for ages 30-49 (extended to 19-29 from 2019-01-01); about 18,000 people lost coverage by December 2018 (UNVERIFIED count and dates); set aside by a federal court on 2019-03-27 (Gresham v. Azar; UNVERIFIED citation), which the D.C. Circuit affirmed in 2020. | CMS; court records (not re-read) | Cannot: no work-requirement or reporting feature, and Arkansas is a single state. Feature needed: a Medicaid eligibility test with a work-hours condition and a compliance probability. |
| 2018-06-21 | Department of Labor final rule: association health plans (AHPs): expands the definition of "employer" to allow small employers and self-employed people to join across geographic or industry lines; fully-insured AHPs applicable from 2018-09-01, existing self-insured AHPs 2019-01-01, new self-insured 2019-04-01. Vacated in part by a federal court (State of New York v. DOL) on 2019-03-28 (UNVERIFIED citation). Take-up was small. | FR 83 (120) pp. 28912-28964 (read) | Cannot: no association pool. Feature needed: a pooled small-group product that is exempt from small-group rating and essential-benefit rules. |
| 2018-08-03 (effective 2018-10-02, month 105) | Treasury, DoL and HHS final rule: short-term limited-duration insurance may last under 12 months (up to 36 months with renewals). | FR 83 (150) pp. 38212-38243 (read) | Yes: `insurance.short_term_restricted = false` at month 105. |
| 2018-10 | CMS guidance on section 1332 waivers (2018-10-22) loosening the guardrails (state "innovation waivers": reinsurance, state subsidies, plans not meeting ACA standards). UNVERIFIED date. | CMS/Treasury | Cannot. |
| 2017 to 2019 | Section 1332 state reinsurance waivers: Alaska (2017), Minnesota (2018), Oregon (2018), Wisconsin (2019), Maine (2019), Maryland (2019), Colorado (2020), New Jersey (2020, 2019 UNVERIFIED), Delaware, Pennsylvania, Montana and others later. These lowered benchmark premiums by 5% to 30% in the states using them (UNVERIFIED). | CMS | Cannot: no waiver or reinsurance feature. Feature needed: a regional reinsurance parameter that lowers benchmark premiums, with pass-through effects on credits. |
| 2018-11 (open enrollment 2019) | Open enrollment: November 1 to December 15 on HealthCare.gov; plan selections 2019: 11.44 million. | KFF/CMS | Cannot (as above). |
| 2019-01-01 (108) | Employer payment $2,500, affordability 9.86%; individual mandate penalty $0; Virginia and Maine expand (34 jurisdictions). | IRS Q&A; Rev. Proc. 2018-34; KFF | Yes: schedule values 2019. |
| 2018 to 2019 | Medical loss ratio rules: no change in the 80/85% floors; 2019 saw a rule on risk adjustment and MLR for 1332 states (UNVERIFIED). Premium growth from 2017 to 2018 produced MLR rebates of about $0.7 billion to $1 billion a year (UNVERIFIED), reversing the 2014-2016 pattern of underpricing. | CMS | Partly: `insurance.mlr_min` is a constant floor. |

## 5. Medicaid expansion by state (the window's variation)

Effective dates in force by 2019-12-31 (jurisdictions; populations from ACS state tables HIC-4_ACS):

- 2014-01-01 (25 jurisdictions): Arizona, Arkansas, California, Colorado, Connecticut, Delaware, District of Columbia, Hawaii, Illinois, Iowa, Kentucky, Maryland, Massachusetts, Minnesota, Nevada, New Jersey, New Mexico, New York, North Dakota, Ohio, Oregon, Rhode Island, Vermont, Washington, West Virginia.
- 2014-04-01 Michigan; 2014-08-15 New Hampshire; 2015-01-01 Pennsylvania; 2015-02-01 Indiana; 2015-09-01 Alaska; 2016-01-01 Montana; 2016-07-01 Louisiana; 2019-01-01 Virginia and Maine (Maine's expansion was ordered by a ballot initiative in 2017 and delayed; coverage began 2019 with retroactive eligibility, UNVERIFIED).
- After the window: Idaho and Utah (2020-01), Nebraska (2020-10), Oklahoma and Missouri (2021-07), South Dakota (2023-07), North Carolina (2023-12).
- Not expanded through 2019 (ten states excluded the 2020 to 2023 expanders): Alabama, Florida, Georgia, Kansas, Mississippi, South Carolina, Tennessee, Texas, Wisconsin, Wyoming (Wisconsin covers adults to 100% FPL under a waiver; treated as non-expansion here).

Share of the US resident population (ACS) living in expansion jurisdictions, from the ACS state tables (read) and the dates above:

| Year | 1 Jan | 1 Jul | 31 Dec | Jurisdictions at year-end |
|---|---|---|---|---|
| 2012 | 0.0% | 0.0% | 0.0% | 0 |
| 2013 | 0.0% | 0.0% | 0.0% | 0 |
| 2014 | 50.1% | 53.2% | 53.7% | 27 |
| 2015 | 57.5% | 59.6% | 59.8% | 30 |
| 2016 | 60.0% | 61.4% | 61.4% | 32 |
| 2017 | 61.3% | 61.3% | 61.3% | 32 |
| 2018 | 61.1% | 61.1% | 61.1% | 32 |
| 2019 | 63.5% | 63.9% | 63.9% | 34 |

The scenario uses the 1 July values (rounded to 0.53, 0.60, 0.61, 0.61, 0.61, 0.64) as `coverage.medicaid.expansion_share`, which in the model is a share of
regions, with a stable per-household draw so that expansion is nested. The pre-2014 share is zero because the ACA expansion had not occurred (earlier state
adult programs cannot be expressed). The model has 20 synthetic regions, so these shares are approximate (steps of 5%). This is the single largest
approximation: the real policy variation is by state and comes with state differences in demographics, insurer entry and Medicaid generosity (parents' thresholds
before 2014 varied from 17% to over 200% of FPL; the model has one non-expansion parent threshold `coverage.medicaid.parent_fpl_non_expansion`).

## 6. Premium tax credit applicable percentages (required contribution as a share of income)

| Coverage year | Under 133% | 133% to 150% | 150% to 200% | 200% to 250% | 250% to 300% | 300% to 400% | Source |
|---|---|---|---|---|---|---|---|
| 2014 | 2.0 | 3.0 to 4.0 | 4.0 to 6.3 | 6.3 to 8.05 | 8.05 to 9.5 | 9.5 | statute and 2014 Form 8962 instructions (UNVERIFIED; not re-read) |
| 2015 | 2.01 | 3.02 to 4.02 | 4.02 to 6.34 | 6.34 to 8.10 | 8.10 to 9.56 | 9.56 | Rev. Proc. 2014-37 |
| 2016 | 2.03 | 3.05 to 4.07 | 4.07 to 6.41 | 6.41 to 8.18 | 8.18 to 9.66 | 9.66 | Rev. Proc. 2014-62 |
| 2017 | 2.04 | 3.06 to 4.08 | 4.08 to 6.43 | 6.43 to 8.21 | 8.21 to 9.69 | 9.69 | Rev. Proc. 2016-24 |
| 2018 | 2.01 | 3.02 to 4.03 | 4.03 to 6.34 | 6.34 to 8.10 | 8.10 to 9.56 | 9.56 | Rev. Proc. 2017-36 |
| 2019 | 2.08 | 3.11 to 4.15 | 4.15 to 6.54 | 6.54 to 8.36 | 8.36 to 9.86 | 9.86 | Rev. Proc. 2018-34 |

Employer mandate payment per full-time employee (adjusted $2,000, IRS Q&A): 2015 $2,080; 2016 $2,160; 2017 $2,260; 2018 $2,320; 2019 $2,500. The 4980H(b) amount
($3,000 adjusted: $3,120, $3,240, $3,390, $3,480, $3,750) is not modelled.

## 7. Open enrollment periods and plan selections (KFF/CMS)

| Plan year | Enrollment window (HealthCare.gov) | Plan selections (OEP) | Effectuated, average over year (NHE Table 22) |
|---|---|---|---|
| 2014 | 2013-10-01 to 2014-03-31 (extended to 04-15 for some) | 8.02 million | 5.5 million |
| 2015 | 2014-11-15 to 2015-02-15 | 11.69 million | 9.0 million |
| 2016 | 2015-11-01 to 2016-01-31 | 12.68 million | 10.0 million |
| 2017 | 2016-11-01 to 2017-01-31 | 12.22 million | 9.8 million |
| 2018 | 2017-11-01 to 2017-12-15 (shortened by the 2017-04-18 rule) | 11.75 million | 9.9 million |
| 2019 | 2018-11-01 to 2018-12-15 | 11.44 million | 9.8 million |

Windows for 2014, 2015, 2016 and 2017 are from CMS announcements (UNVERIFIED, not re-read); 2018 is from the Market Stabilization rule text (read).

## 8. Summary of expressibility

Expressible (dated policy changes or parameter schedules): guaranteed issue, modified community rating, essential benefits, catastrophic-plan restriction, premium
tax credits and the applicable-percentage path, the mandate penalty (flat part only), the employer mandate and its indexed payment, the MLR floor, rescission ban,
the short-term plan restriction and its reversal, Medicaid expansion as a population share.

Not expressible (ranked, with the feature each would need, in `calibration/aca/README.md`): Medicaid expansion by state, reinsurance and risk corridors, CSR defunding
and silver loading, the percent-of-income mandate penalty and exemptions, the transitional-policy extension, navigator and advertising cuts and the shortened open
enrollment period, Medicaid work requirements, 1332 waivers, association health plans, dependent coverage dating, the PCIP high-risk pool, co-op failures and
other insurer exits.
