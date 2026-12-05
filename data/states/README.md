# data/states/

The historical ACA scenario reads dated expansion, parent, childless adult and CHIP rules from this directory. Each household draws a state using April 2010 resident population. The other rules are reference data.
All sources were retrieved on **2026-11-27** (the KFF pages say "as of November 2026"; the KFF eligibility series
runs to January 2026).

| file | content |
|---|---|
| `population_2010.csv` | State and DC resident weights for the ACA history, 308,745,538 in total. [2010 Census, Table 2](https://www2.census.gov/programs-surveys/decennial/tables/2010/2010-apportionment/apport2010-table2.pdf) |
| `states.csv` | 50 states + DC: FIPS, postal code, name, Census region and division, 2019 population (Vintage 2019), 2025 population (Vintage 2025, the latest Census release; a 2026 estimate is not published yet), percent rural (Census 2020), plus the rural counts used |
| `policy_events.csv` | 2,291 rows, one per dated rule change plus a 2006-01-01 starting row per state and rule |
| `market_areas.csv` | proposed grouping of the 51 jurisdictions into 24 market areas |
| `medicaid_mco_enrollment.csv` | KFF/CMS counts of comprehensive-MCO and PCCM enrollees by state, 2003-2024 (supports `medicaid_managed_care_share` before 2016) |

## Checks

* Sum of the 51 `pop_2019_vintage2019` values = 328,239,523 = the total of `data/population/us_2019_age_sex.csv`.
* `pct_rural_2020` is computed from the Census 2020 urban/rural county file (rural population / total population per state;
  national definition: area outside urban areas of 2,500+ people). DC is 0.0; Vermont 64.9, Maine 61.4 are highest.
* Medicaid expansion: 41 jurisdictions with a date in `policy_events.csv`, matching KFF "Adopted: 41 states (incl. DC)".

## Format of `policy_events.csv`

`state,effective_date,rule,value,unit,source,evidence,note`

* **Reading it:** for a state and rule, the value on a date is the `value` of the latest row with `effective_date <=` that date.
  Every state has a `2006-01-01` row for every rule (two caveats below), so the table determines each state's rules on any date from 2006.
* `source` is a code defined in the source table below.
* `evidence` grades:
  * `measured`: read in this session from the cited primary or authoritative table or page (KFF state-indicator data, the CMS 1332 page,
    NCSL, the NBER paper's Table 1, the Kelly 2005 and AMA 2017 tables).
  * `estimated`: derived from a secondary source or search-result snippet, deduced, or measured with a date that is only approximate
    (for example a CMS approval date standing in for an effective date, or a KFF snapshot date standing in for the true change date).
  * `unverified`: from memory or an unconfirmed source. Do not use for calibration without checking.
* **Snapshot dating (KFF eligibility series).** KFF surveys eligibility at fixed dates (July 2005, July 2006, Jan 2008, Jan 2009,
  Dec 2009, Jan 2011 ... Jan 2026). A row's date is the snapshot where the new value first appears; the real change happened between
  the previous snapshot and that date. For 2006-01-01 the July 2005 snapshot is carried forward.
* From January 2014 the KFF limits are MAGI-based and include a 5-point income disregard, so the expansion limit reads 138 (133 + 5).
  Values are percent of the federal poverty level (FPL).
* **Future-dated rows** exist and are flagged in the note: the federal work-requirement date (2027-01-01), the 2027 marketplace plan year,
  a Tennessee CON phase-out (2030) and two 2027 state subsidy programs.
* Blank `value` rows exist only for `medicaid_managed_care_share` on 2006-01-01 (see gaps).

## Rule definitions

| rule | value and unit | definition |
|---|---|---|
| `medicaid_expansion` | 0/1 | ACA adult expansion implemented (implementation date, not vote date; KFF). Georgia Pathways and Wisconsin's 100% FPL waiver are not expansion (0). |
| `medicaid_parent_fpl` | percent FPL | Upper income limit for working parents in a family of 3 (KFF/Georgetown CCF survey). In expansion states from 2014 this is 138. |
| `medicaid_childless_adult_fpl` | percent FPL | Upper limit for full-benefit Medicaid for non-parent adults. 0 = not covered. |
| `medicaid_pregnancy_fpl` | percent FPL | Highest limit for pregnant women under Medicaid, CHIP or the unborn-child option. |
| `chip_child_fpl` | percent FPL | Highest income limit for children under Medicaid or CHIP. Tennessee had "No Upper Limit" in 2000 and 2002 (outside the window). |
| `medicaid_postpartum_months` | months | 2 = federal 60-day minimum (all states 2006). 12 = 12-month extension. Dates are mostly CMS state-plan-amendment (SPA) approval dates (`estimated`); the true effective date can be earlier. |
| `medicaid_work_requirement` | 0/1 | Work or community-engagement condition actually in effect (AR 2018-06 to 2019-03; NH and IN briefly, `unverified`; GA Pathways 2023; NE 2026-05). Federal H.R.1 (2025) rows dated 2027-01-01 are scheduled, not in effect. |
| `state_individual_mandate` | 0/1 | State law requiring coverage with an enforced penalty. Vermont (reporting duty, no penalty) is coded 0. |
| `state_based_exchange` | 0/1 | KFF marketplace type by plan year: 1 = State-based Marketplace; 0 = federal exchange or State-based Marketplace on the federal platform (labelled in the note). The Massachusetts Connector is 1 from 2007-05-01. |
| `reinsurance_waiver_1332` | 0/1 | A CMS-approved section 1332 waiver with pass-through funding is in effect; for 16 states this is a reinsurance program (`estimated`). Idaho, Nevada and Washington waivers are coded 1 but their component was not verified (`unverified`; Washington's is probably subsidies, not reinsurance). New York (Essential Plan) and Hawaii waivers are not reinsurance and are 0. Attachment and coinsurance are in notes only for Colorado and Georgia. |
| `state_premium_subsidy` | 0/1 | State-funded add-on to federal marketplace credits. Existence in 2026 is `measured` by KFF; start dates are from memory (`unverified`). |
| `short_term_plan_max_months` | months | 12 = no stricter state limit (federal default); 3 or 6 = state limit; 0 = ban or de facto ban. Dates are "in force by" the 2024-09-20 healthinsurance.org snapshot (`estimated`), not the enactment date. |
| `surprise_billing_protection_state` | none / partial / comprehensive | Georgetown CHIR/Commonwealth Fund standard: comprehensive = emergency and in-network-facility settings, HMOs and PPOs, balance billing prohibited, and a payment standard or dispute process. Dates are enactment years where effective dates were not retrieved. The federal No Surprises Act applies from 2022-01-01. |
| `certificate_of_need` | 0/1 | State has a CON program (narrow programs count 1; Arizona, Minnesota and Wisconsin count 0 despite similar processes). Counts of service categories only in notes (Mercatus 2020: HI 28, NC 27, DC 25; FL 9 to 6 in 2021). |
| `np_full_practice_authority` | 0/1 | Nurse practitioners can practice and prescribe without physician oversight (NBER WP 28192 Table 1, McMichael and Markowitz); transition-to-practice hours in notes. Complete through 2022 only. |
| `malpractice_noneconomic_cap` | USD | Cap on noneconomic damages in med-mal cases; 0 = none. States whose cap is on total damages show 0 with the total in the note. Struck-down caps become 0 on the decision date. |
| `medicaid_managed_care_share` | 0-1 | Share of Medicaid enrollees in comprehensive risk-based managed care (KFF/CMS, July 1 snapshot). N/A in KFF is read as 0 (`estimated`). |
| `public_option` | 0/1 | A state-designed public option plan sold on the marketplace: WA 2021, CO 2023, NV 2026. |
| `community_rating_pre_aca` | 0/1 | Guaranteed issue with community rating in the individual market before 2014 (KFF: ME, MA, NJ, NY, VT); set to 0 on 2014-01-01 when ACA rules replace it. |
| `massachusetts_reform_*` | see unit | Four MA-only rows: `commonwealth_care` (max eligibility, percent FPL), `connector` (0/1), `merged_market` (0/1), `employer_fair_share` (0/1). |

## Sources (retrieved 2026-11-27)

| code | source and URL |
|---|---|
| KFF_PARENTS | KFF, Medicaid Income Eligibility Limits for Parents, Jan 2002-Jan 2026. https://www.kff.org/medicaid/state-indicator/medicaid-income-eligibility-limits-for-parents/ (data embedded in the page; survey by KFF with CBPP 2003-09 and Georgetown CCF 2011-26) |
| KFF_OTHER_ADULTS | https://www.kff.org/medicaid/state-indicator/medicaid-income-eligibility-limits-for-other-adults/ (Jan 2011-Jan 2026) |
| KFF_PREGNANT | https://www.kff.org/medicaid/state-indicator/medicaid-and-chip-income-eligibility-limits-for-pregnant-women/ (Apr 2003-Jan 2026) |
| KFF_CHILDREN | https://www.kff.org/medicaid/state-indicator/medicaidchip-upper-income-eligibility-limits-for-children/ (Oct 2000-Jan 2026) |
| KFF_EXPANSION | KFF, Status of State Action on the Medicaid Expansion Decision, as of Nov 2026. https://www.kff.org/medicaid/state-indicator/state-activity-around-expanding-medicaid-under-the-affordable-care-act/ |
| KFF_MARKET | KFF, State Health Insurance Marketplace Types, 2014-2027. https://www.kff.org/affordable-care-act/state-indicator/state-health-insurance-marketplace-types/ |
| KFF_MCO, KFF_MC_PLAN_TYPE, KFF_MCO_COUNTS | KFF, Total Medicaid MCO Enrollment (2016-2024 percent of Medicaid enrollment) https://www.kff.org/medicaid/state-indicator/total-medicaid-mco-enrollment/ ; Medicaid Enrollment in Managed Care by Plan Type (2003-2024 counts) https://www.kff.org/medicaid/state-indicator/enrollment-by-medicaid-mc-plan-type/ ; underlying CMS Medicaid Managed Care Enrollment Reports |
| KFF_POSTPARTUM | KFF, Medicaid Postpartum Coverage Extension Tracker (as of 2026-07-15), state table from the page's Datawrapper chart. https://www.kff.org/medicaid/medicaid-postpartum-coverage-extension-tracker/ |
| CMS_1332 | CMS, Section 1332 State Innovation Waivers (full page read). https://www.cms.gov/marketplace/states/section-1332-state-innovation-waivers ; KFF, Tracking Section 1332 State Innovation Waivers https://www.kff.org/affordable-care-act/tracking-section-1332-state-innovation-waivers/ (older; CO and GA design) |
| NCSL_CON | NCSL, Certificate of Need State Laws (updated 2025-04-29). https://www.ncsl.org/health/certificate-of-need-state-laws |
| MERCATUS_40YR | Mercatus Center, 40 Years of Certificate-of-Need Laws Across America. https://www.mercatus.org/research/data-visualizations/40-years-certificate-need-laws-across-america ; Mercatus, The State of CON Laws in 2020 (search snippet) https://www.mercatus.org/publications/healthcare/con-laws-2020-about-update |
| HFMA_2026 | HFMA, Certificate of need legislation 2026. https://www.hfma.org/fast-finance/certificate-of-need-legislation-2026-states/ |
| NBER_NP | McMichael and Markowitz, Toward a Uniform Classification of Nurse Practitioner Scope of Practice Laws, NBER WP 28192 (rev. Mar 2023), Table 1. https://www.nber.org/system/files/working_papers/w28192/w28192.pdf . AANP's practice-environment map (https://www.aanp.org/advocacy/state/state-practice-environment, updated 05/2026) could not be read (interactive); CHCF Jul 2022 fact sheet (https://www.chcf.org/wp-content/uploads/2022/08/NPTTPFactSheetJuly22.pdf) says 30 states plus DC allow independent NP practice. |
| MELLO_KELLY_2005 | Kelly (JLME, Fall 2005 symposium, with Mello), Table I, Damages Caps Laws and Constitutional Challenges, current as of April 2005. https://law.stanford.edu/wp-content/uploads/2015/06/Mello_Are-Medical-Malpractice-Damages-Caps-Constitutional-An-Overview-of-State-Litigation.pdf |
| AMA_CAPS_2017 | AMA, Constitutional Challenges to State Caps on Non-economic Damages (2017). https://ama-assn.org/media/14451/download |
| CF_HOADLEY | Hoadley, Lucia, Kona, States Are Taking New Steps to Protect Consumers from Balance Billing (Commonwealth Fund, 2019-07-31) https://www.commonwealthfund.org/sites/default/files/2019-08/To_the_Point_Hoadley_State_Balance-billing_Protections_073119_PDF.pdf ; Georgetown CCF, Hybrid approach ... (2021-04-16) https://ccf.georgetown.edu/2021/04/16/hybrid-approach-to-resolving-payment-disputes-breaks-legislative-stalemates-over-balance-billing-how-will-the-no-surprises-act-affect-these-new-state-laws/ ; Commonwealth Fund state map 2020-11-30 (https://www.commonwealthfund.org/sites/default/files/2020-12/Hoadley_balance_billing_state_map_11302020.pdf; colors not machine readable, only counts: 17 comprehensive, 15 partial); NCSL snapshot https://www.ncsl.org/research/health/health-policy-snapshot-protecting-consumers-from-surprise-medical-billing.aspx |
| HEALTHINSURANCE_ORG_STLDI | healthinsurance.org, Short-term health insurance limits (2024-09-20). https://www.healthinsurance.org/blog/short-term-health-insurance-limits/ ; Georgetown CHIR/SHVS short-term plan material was found but not read. |
| MANDATE_SEARCH | Search results on state mandates (healthinsurance.org, Brookings/Levitis Oct 2018 https://www.brookings.edu/wp-content/uploads/2018/10/Levitis_State-Individual-Mandates_10.29.18.pdf; the PDF text could not be extracted). |
| KFF_SUBSIDY | KFF, State-Based Efforts Will Provide Limited Relief from Enhanced Tax Credit Expiration. https://www.kff.org/affordable-care-act/state-based-efforts-will-provide-limited-relief-from-enhanced-tax-credit-expiration/ (names programs; no start years) |
| KFF_PREACA | KFF, Pre-existing Conditions and Medical Underwriting in the Individual Insurance Market Prior to the ACA (2013: ME, MA, NJ, NY, VT). https://kff.org/affordable-care-act/issue-brief/pre-existing-conditions-and-medical-underwriting-in-the-individual-insurance-market-prior-to-the-aca/ |
| MA_CH58_IMPL | Massachusetts Chapter 58 implementation reports (mass.gov search snippets): signed 2006-04-12; Commonwealth Care 2006-10-01; 100-300% FPL 2007-01-01; Commonwealth Choice 2007-05-01; mandate 2007-07-01. e.g. https://www.mass.gov/doc/070412-chapt58-update6doc/download |
| KFF_WORKREQ_SEARCH | KFF Medicaid work requirements tracker (search snippets: H.R.1 start 2027-01-01, Nebraska 2026-05-01, Georgia since 2023). https://www.kff.org/medicaid/medicaid-work-requirements-tracker-overview/ |
| PUBLICOPTION_SEARCH | NCSL, NPR, Nation's Health, Becker's (search snippets). https://www.ncsl.org/health/health-insurance-marketplaces-state-approaches-to-access-and-affordability |
| TIMELINE_MD | `calibration/aca/timeline.md` (Arkansas work requirement dates; marked UNVERIFIED there) |
| FED_60DAY, FED_STLDI | federal statute and rules (general knowledge; the federal STLDI changes are also in `calibration/aca/timeline.md`) |
| MEMORY | recalled without a source; every such row is `unverified` |
| Census | Population: https://www2.census.gov/programs-surveys/popest/datasets/2010-2019/national/totals/nst-est2019-alldata.csv and .../2020-2025/state/totals/NST-EST2025-ALLDATA.csv . Rural: https://www2.census.gov/geo/docs/reference/ua/2020_UA_COUNTY.xlsx (county urban/rural population summed to states) |

## Coverage

All 23 rules have a 2006-01-01 row for all 51 jurisdictions except the four MA-only rows.
"Complete" means the series is dated and graded from the sources above for all 51; it does not mean the dates are exact.

| rule | rows | measured | estimated | unverified | states | latest date | completeness |
|---|---|---|---|---|---|---|---|
| `medicaid_parent_fpl` | 414 | 414 | 0 | 0 | 51 | 2026-01-01 | complete 2005-2026, snapshot-dated |
| `medicaid_pregnancy_fpl` | 141 | 141 | 0 | 0 | 51 | 2026-01-01 | complete 2005-2026, snapshot-dated |
| `chip_child_fpl` | 149 | 149 | 0 | 0 | 51 | 2025-01-01 | complete 2005-2026, snapshot-dated |
| `medicaid_expansion` | 92 | 92 | 0 | 0 | 51 | 2023-12-01 | complete 2014-2026 (KFF Nov 2026) |
| `medicaid_childless_adult_fpl` | 104 | 53 | 0 | 51 | 51 | 2026-01-01 | complete 2011-2026; 2006-2010 unverified carry-back |
| `state_based_exchange` | 92 | 91 | 1 | 0 | 51 | 2027-01-01 | complete 2014-2027 |
| `medicaid_managed_care_share` | 459 | 325 | 83 | 51 (blank) | 51 | 2024-07-01 | share only 2016-2022 and 2024 (no 2023); counts for 2003-2024 in `medicaid_mco_enrollment.csv` |
| `reinsurance_waiver_1332` | 70 | 51 | 16 | 3 | 51 | 2026-01-01 | complete 2017-2026 for waiver existence; component verified for none |
| `certificate_of_need` | 57 | 0 | 55 | 2 | 51 | 2030-01-01 | 2006 and 2020s snapshot (NCSL 2025 measured but graded estimated for the 2006 inference); repeal dates partial |
| `np_full_practice_authority` | 73 | 70 | 3 | 0 | 51 | 2023-01-01 | complete 1998-2022 (NBER); 2023-2026 changes not covered |
| `malpractice_noneconomic_cap` | 58 | 51 | 3 | 4 | 51 | 2017-06-08 | April 2005 table complete; changes after 2005 only for IL, GA, MO, FL, UT, WI (some unverified) |
| `medicaid_postpartum_months` | 101 | 3 | 95 | 3 | 51 | 2026-07-15 | complete 2006-2026; approval-date dating; FL, NJ, VA starts unverified (upper bound) |
| `medicaid_work_requirement` | 99 | 0 | 95 | 4 | 51 | 2027-01-01 | AR, GA, NE dated; NH and IN `unverified`; KY, MI, UT etc. never in effect (not coded); 2027 federal rows scheduled |
| `state_individual_mandate` | 57 | 0 | 57 | 0 | 51 | 2020-01-01 | complete (7 jurisdictions), penalty amounts not retrieved |
| `state_premium_subsidy` | 63 | 0 | 51 | 12 | 51 | 2027-01-01 | existence 2026 measured; start dates unverified |
| `short_term_plan_max_months` | 70 | 0 | 69 | 1 | 51 | 2024-09-01 | single 2024-09 snapshot; no history |
| `surprise_billing_protection_state` | 74 | 0 | 69 | 5 | 51 | 2022-01-01 | 18 comprehensive states by 2021 (names partly inferred); partial states mostly not identified |
| `public_option` | 54 | 0 | 54 | 0 | 51 | 2026-01-01 | complete (3 states) |
| `community_rating_pre_aca` | 56 | 0 | 56 | 0 | 51 | 2014-01-01 | complete from the 2013 KFF snapshot, assumed back to 2006 |
| `massachusetts_reform_*` (4 rules) | 8 | 0 | 5 | 3 | 1 | 2007-07-01 | MA only |

Totals: 2,291 rows; 1,440 measured, 712 estimated, 139 unverified.

## Known gaps (largest first)

1. **Surprise billing:** the state classification is the weakest rule. The Commonwealth Fund map is an image; only counts (9 comprehensive at end-2018, 13 in 2019,
   17 on 2020-11-30, 18 in April 2021; 25 states with any protection at end-2018, 33 by 2021) and a few named states were read. Nine end-2018 comprehensive states are partly inferred (CA, FL, IL, NH, OR from memory). The 15 or so partial states are mostly unidentified.
   Effective dates are enactment years.
2. **Short-term plans:** one 2024 snapshot; no history before it; legal limits for CT, HI, ME, MN, NH and RI not found. The 2018 federal rule and state responses are national in the calibration timeline, not here.
3. **State premium subsidies and individual mandates:** start years and penalty amounts are from memory or search snippets. The Brookings/Levitis PDF (best source for mandates) could not be text-extracted.
4. **Managed care share before 2016:** KFF publishes counts only (in `medicaid_mco_enrollment.csv`); the denominator was not retrieved. The 2006 rows are blank. 2023 is missing from KFF.
5. **Childless-adult limits 2006-2010:** carried back from January 2011 without evidence.
6. **CON:** NCSL is a 2025 snapshot; repeal dates for WI (2011 is from memory) and the 2000s-2010s narrowing events (FL 2019, SC 2023, MT 2021) are approximate; service-category counts only for HI, NC, DC and FL.
7. **Postpartum:** dates are SPA approval dates, which differ from effective dates (FL, NJ, VA coded at the 2026-07-15 upper bound). Arkansas has not extended coverage (confirmed in search snippets, 2026).
8. **NP scope:** 2023-2026 changes (e.g. Kansas effective date, California phase 2026, any new states) not verified; AANP's own map could not be read. Full practice authority hides transition-to-practice hours.
9. **Malpractice:** the Kelly/Mello table is April 2005; Illinois, Maryland and Wisconsin 2006 values are adjusted from other sources; cap indexation (CO, MD, MI, MO, UT, WV, ID) is not modelled; total-damages states (IN, LA, NE, NM, VA) are 0 with the total in the note.
10. **1332 waivers:** reinsurance attachment/coinsurance parameters are given only for Colorado (original) and Georgia. Pre-2017 state reinsurance (Maine 2012-18, Idaho etc.) is not coded. Idaho, Nevada and Washington waiver components not verified.
11. **Work requirements:** the federal H.R.1 rows are scheduled assumptions; state early-start and exemption status after 2026-05 not tracked. NH and IN rows are from memory.
12. **Public options and mandates for the District of Columbia/territories:** territories are out of scope.
13. **No state-level history** for: pre-ACA high-risk pools, Medicaid FMAP, early expansions (DC 2010, CA/CO/MN/NJ/WA/CT 2010-2013 via waivers), Medicaid dental/immigrant coverage, reinsurance before 2017, state employer mandates (HI Prepaid Health Care Act, MA fair share), Essential Plan/BHP (NY 2015, MN, OR), CHIP unborn-child option, 1115 waivers other than work requirements and postpartum.

## Market areas

`market_areas.csv` proposes 24 areas for hospital and insurer markets (states, rationale, 2019 and 2025 population, population-weighted rural share). It is a judgment-based proposal from general
knowledge of cross-border care patterns, **not computed from data**; it was not checked against Dartmouth HRR/HSA crosswalks, Medicare hospital-flow data or insurer filings.
Boundary metro areas that straddle two groups (Cincinnati-Northern Kentucky, St. Louis, Memphis, Chattanooga, Las Vegas, Sioux City, Quad Cities) are noted in the rationale; the simulation can
let providers sit in the state of their location and allow cross-area patient flow. Largest areas: NYNJCT (about 32 million), CA, TX, FL; smallest: AK, HI, NNE, Northern Rockies, Dakotas-Nebraska.
Validation suggestion: compute the share of Medicare hospitalizations that cross each proposed area boundary from the Dartmouth Atlas or CMS Hospital Service Area files and merge areas where more than about 10 percent of patients cross.

The historical marketplace uses the HHS guideline published before open enrollment for each plan year from 2014 through 2024. The table provides the eight published household sizes separately for the contiguous states and DC, Alaska, and Hawaii. The 2016 values for large households followed a special adjustment. A historical information cutoff limits which guidelines the model can use. Outside this table it uses the scenario's inflation-indexed poverty parameters. Household composition is a proxy for the tax filing unit. [IRS eligibility and timing](https://www.irs.gov/affordable-care-act/individuals-and-families/questions-and-answers-on-the-premium-tax-credit) · [HHS data API](https://aspe.hhs.gov/topics/poverty-economic-mobility/poverty-guidelines/poverty-guidelines-api) · [HHS 2016 computation and larger-household increments](https://aspe.hhs.gov/computations-2016-poverty-guidelines)

Individual medical coverage in fixed-state historical runs uses the CMS age curve from the start of the 2014 rating rules. The 2018 table gives single-year factors from age 14 to 64, with constant tails. The 2014–2017 child band and the DC, Massachusetts, Minnesota and Utah variations follow the earlier table. New York and Vermont use uniform single-person rates. The small-group-only New Jersey column is kept for provenance. The model anchors relative rates at age 40 and uses the same curve for filed opening premiums, product quotes, and tax-credit benchmarks. Small-group composite billing and the special family tiers in New York and Vermont remain approximations. [Earlier factors](https://www.cms.gov/cciio/programs-and-initiatives/health-insurance-market-reforms/downloads/2017-state-specific-age-curve-variations-8-9-2013.pdf) · [2018 factors](https://www.cms.gov/cciio/programs-and-initiatives/health-insurance-market-reforms/downloads/statespecagecrv053117.pdf) · [State rating rules](https://www.cms.gov/marketplace/private-health-insurance/market-rating-reforms)

Named historical county delivery markets use the total resident population available at the January simulation origin. The July 2008 estimates for Fresno, Kern and Cook were released March 19, 2009. The source column is `POPESTIMATE2008`, matched to state and county FIPS. The downloaded CSV SHA-256 is `dba7c058b904957872711b66aa27dd9922fc4edd7c54169c8c3f2918055fc58d`. For origins from 2012 the bundled data also include the 2010 Census count. [County inputs](county_markets.csv) · [Vintage 2008 population estimates](https://www2.census.gov/programs-surveys/popest/datasets/2000-2008/counties/totals/co-est2008-alldata.csv) · [Release information](https://www2.census.gov/programs-surveys/popest/technical-documentation/file-layouts/2000-2008/co-est2008-alldata.pdf)

The Stanislaus and San Joaquin histories use the same Census vintages. San Joaquin's early county health program began June 2012 at 80% of poverty and increased to 133% in August 2013. Both county paths include these early rules. Stanislaus did not operate the program. In the model the income limits set eligibility. The implementation has no county-specific enrollment cap. [Legislative Analyst's county table](https://lao.ca.gov/analysis/2013/health/ACA/medi-cal-expansion-021913.aspx) · [DHCS demonstration dates](https://www.dhcs.ca.gov/provgovpart/Documents/Waiver%20Renewal/AppendixCDY9AnnualReport.pdf#page=19) · [2000 rural population](https://www2.census.gov/library/publications/2003/dec/phc-3-6.pdf#page=44) · [2010 rural population](https://www2.census.gov/geo/pdfs/reference/ua/County_Rural_Lookup_v4.pdf#page=8)

Historical income-based Medicaid uses the bundled HHS poverty guidelines in California from April 2014, with the 2013 table for January–March 2014 and January updates from 2015. The Washington guideline changes in April. The documented Oregon series starts in 2017 and changes in March. The exchange uses the previous year's guideline. The simulator falls back to its configurable price-indexed guideline where the dated state schedule or published dollar value is unavailable at the scenario's policy cutoff. [California 2014](https://www.dhcs.ca.gov/fa/wp-content/uploads/2025/10/c14-04.pdf) · [California 2015](https://www.cdss.ca.gov/shd/res/pdf/ParaRegs-Medi-Cal-MAGI.pdf#page=40) · [California 2018](https://www.dhcs.ca.gov/hm/wp-content/uploads/2025/10/c18-03.pdf) · [Oregon 2017](https://records.sos.state.or.us/ORSOSWebDrawer/Record/6848562/File/document#page=8) · [Oregon 2023](https://www.oregon.gov/oha/HSD/OHP/Policies/200-Changes-010125.PDF#page=54) · [Washington MAGI standards](https://www.hca.wa.gov/free-or-low-cost-health-care/i-help-others-apply-and-access-apple-health/program-standard-income-and-resources)

For the 30 general hospitals in the four opening California county rosters, the September 2009 release also supplies 28 gross long-term debt balances, including three reported zeros. The two hospitals without financial returns use the model's opening debt estimate. The source column is `TOT_LTDEBT`, including current maturities and capital leases. The combined extraction with the existing opening cash and service fields has SHA-256 `722c43c6367ba637c4dfc33ed4f21a67b41a2c9df93db53673352cc7684d29f1`. Principal enters the simulation at the same scale as the hospital's cash. [Pre-2012 HCAI archive](https://data.chhs.ca.gov/dataset/pre-2012-hospital-annual-financial-data-selected-data-pivot-tables)

The September 2009 selected-file export supplies depreciation, leases and general-service expenses for the same 28 financial reporters. These constrain an incumbent's modeled monthly occupancy cost after scaling by its filing duration and simulated catchment. General services includes additional departments and payroll. Adding it in full provides a conservative upper estimate. Retiring capacity retires a proportional share of the opening plant, while expansion incurs current replacement cost. The 30 facilities and all previous source fields were verified against the earlier extraction. SHA-256 of the state CSV export is `3394082cdfd2d477bbdbeaf55a6e6c03a36419fe798b4b44f5850e75e87522bc`. [Official statewide export](https://data.chhs.ca.gov/datastore/dump/43d9e2f2-a283-425d-8954-6f9cfc6d694b)
