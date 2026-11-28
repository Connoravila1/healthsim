# Policy defaults check

Checked against IRS revenue procedures (downloaded and read from irs.gov/pub/irs-drop), the IRS employer shared
responsibility page, and HHS/ASPE poverty guidelines. Nothing in `crates/` or `params/` was edited. "Latest year"
means 2026 (today is November 2026); the code was built around 2025 values, so both are shown.

Files examined: `crates/hs-core/src/policy.rs` (`EmployerRules::default`, `HsaRules`, `Policy::current_us`),
`params/us_policy.toml`, `params/coverage/coverage_aca.toml`, `params/coverage/coverage_public.toml`,
`params/coverage/coverage_employer.toml`.

## 1. Employer mandate (IRC 4980H) in `EmployerRules::default()`

Code: 50 FTE threshold, 30 hours, `penalty_per_fte` = $2,900, `affordability_pct` = 9.02% (documented as "2025 ACA values").

| Year | 4980H(a) payment per FTE (correct) | Code | Affordability / required contribution % (correct) | Code |
|---|---|---|---|---|
| 2019 | $2,500 | $2,900 WRONG for 2019 | 9.86% (Rev. Proc. 2018-34) | 9.02% WRONG for 2019 |
| 2020 | $2,570 | | 9.78% (Rev. Proc. 2019-29) | |
| 2021 | $2,700 | | 9.83% (Rev. Proc. 2020-36) | |
| 2022 | $2,750 | | 9.61% (Rev. Proc. 2021-36) | |
| 2023 | $2,880 | | 9.12% (Rev. Proc. 2022-34) | |
| 2024 | $2,970 | | 8.39% (Rev. Proc. 2023-29) | |
| 2025 | $2,900 (see note) | $2,900 ok | 9.02% (Rev. Proc. 2024-35) | 9.02% ok |
| 2026 | $3,340 (Rev. Proc. 2025-26) | stale | 9.96% (Rev. Proc. 2025-25) | stale |

Sources: IRS "Employer Shared Responsibility Provisions" page (2019 to 2024 amounts; the $2,000 base indexed);
Rev. Proc. 2025-26 section 2 for 2026 ($2,000 x 1.6726771319 = $3,340; the $3,000 amount becomes $5,010).
Note on 2025: the IRS page read did not list 2025; $2,900 is consistent with the 2026 revenue procedure and with the
code author's value but was not read directly from a 2025 IRS document. The 4980H(b) ("second type") amounts are
$3,750 (2019), $3,860, $4,060, $4,120, $4,320, $4,460 (2024); the code models only one penalty per FTE.
Also worth knowing: the 4980H(a) amount is assessed on all full-time employees minus the first 30, not on every FTE.
The code's "per FTE" simplification should be documented if it is not applied net of 30.
`scenarios/history/us_2019_2023.toml` sets the correct 2019 to 2023 values.

Statutory constants that are correct: 50 FTE threshold and 30 hours (IRC 4980H), COBRA 18 months with 2% admin
fee (ERISA 601 to 608; 102% of premium), dependent coverage to age 26 (PHSA 2714), Medicare at 65.

## 2. Poverty guidelines (`coverage.fpl.single_dollars`, `coverage.fpl.per_additional_dollars`)

Code: $15,650 and $5,500, labelled HHS 2025. Correct for 2025. For history, use (48 contiguous states; ASPE "Prior HHS
poverty guidelines and Federal Register references"):

| Guideline year | 1 person | 4 persons | Add per person (4-person minus 1-person, over 3) |
|---|---|---|---|
| 2019 | $12,490 | $25,750 | $4,420 |
| 2020 | $12,760 | $26,200 | $4,480 |
| 2021 | $12,880 | $26,500 | $4,540 |
| 2022 | $13,590 | $27,750 | $4,720 |
| 2023 | $14,580 | $30,000 | $5,140 |
| 2024 | $15,060 | $31,200 | $5,380 |
| 2025 | $15,650 | $32,150 | $5,500 |

The code scales the 2025 level by `cpi_level`, so 2019-calibration runs need the base level set to $12,490 (or a deflator
of about 0.80). Marketplace credits for coverage year Y actually use the guidelines of year Y-1 (e.g. 2019 coverage used
the 2018 guidelines, $12,140 for one person: not read here), so a one-year lag is correct for the credit calculation.
The per-additional value is an exact average; the true schedule adds the same amount per person within a year.

## 3. Medicaid thresholds (`coverage.medicaid.*`)

* `adult_fpl_expansion` = 1.38: correct (133% plus the 5% income disregard = 138% FPL; ACA 2001(a), 42 CFR 435.119).
* `expansion_share` = 0.8: not a statute. Jurisdictions that had expanded: 34 at end of 2019 (33 states plus DC; KFF
  state indicator) of 51 = 0.67; 41 by end of 2023 = 0.80. So 0.8 is the 2023 value; for a 2019 start use 0.67
  (population-weighted share was larger: most large states except TX, FL, GA expanded; not computed).
* `parent_fpl_non_expansion` = 0.41, `child_fpl` = 2.55, `aged_disabled_fpl` = 0.75: not checked (state-level medians; the
  KFF/CMS median values were not retrieved). Treat as UNVERIFIED.

## 4. ACA premium credits (`coverage.aca.pct_orig_*`, `fpl_orig_*`, `pct_enh_*`, `fpl_enh_*`)

Code's "original" table is 2.10%, 3.14%, 4.19%, 6.60%, 8.44%, 9.96%, 9.96% at 100/133/150/200/250/300/400% FPL.
That is the **2026** table (Rev. Proc. 2025-25), not the 2019 table. 2019 (Rev. Proc. 2018-34):

| FPL band | 2019 initial to final % of income | Code (2026) |
|---|---|---|
| under 133% | 2.08 to 2.08 | 2.10 |
| 133 to under 150 | 3.11 to 4.15 | 3.14 to 4.19 |
| 150 to under 200 | 4.15 to 6.54 | 4.19 to 6.60 |
| 200 to under 250 | 6.54 to 8.36 | 6.60 to 8.44 |
| 250 to under 300 | 8.36 to 9.86 | 8.44 to 9.96 |
| 300 to 400 | 9.86 to 9.86 | 9.96 |

The 2019 to 2026 differences are small (0.02 to 0.10 points); the earlier code values for a 2019 calibration are not
a material error but should be flagged. 2020 and 2021 final (300 to 400%) values: 9.78% and 9.83% (same as the employer
affordability threshold); 2022 original table 9.61%.

The 400% FPL cliff (no credit above 400% FPL) existed from 2014 to 2020 and again from 2026 absent an extension; the code
models it correctly by ending the original table at 4.0 x FPL. ARPA (signed 11 March 2021) removed the cliff and set
the maximum contribution at 8.5% of income for 2021 and 2022; the Inflation Reduction Act (August 2022) extended this
through 2025. The code's enhanced table (0%, 0%, 2%, 4%, 6%, 8.5%, 8.5% at 100/150/200/250/300/400/>400% FPL) matches the ARPA
schedule (0% up to 150% FPL; 8.5% from 400%). `coverage.aca.enhanced_subsidies` is a static 0/1 switch, so it cannot
turn on in April 2021: a 2019 to 2023 history run needs a timeline field (see README). Whether Congress extended the
enhanced credits beyond 2025 was not established here (search results stopped at 2025): UNVERIFIED for 2026.

`coverage.aca.mandate_penalty` = 0 is correct from 2019 (TCJA 2017 set the individual mandate penalty to $0 after
2018; the 2016 to 2018 values were $695 per adult or 2.5% of income). The code has no way to model the 2014 to 2018 penalty
by year; relevant only for the 2014 to 2016 Medicaid-expansion natural experiment.

## 5. HSA and HDHP limits (`params/us_policy.toml`, `coverage.aca.hdhp_min_deductible`)

Code: 2025 self-only $4,300, family $8,550; HDHP minimum deductible $1,650. Correct for 2025 (Rev. Proc. 2024-25).
All values below were read from the revenue procedures; 2020 was not retrievable (Rev. Proc. 2019-25 returned 404; not
filled from memory).

| Year | HSA self-only | HSA family | HDHP min deductible self / family | HDHP max out-of-pocket self / family |
|---|---|---|---|---|
| 2019 (Rev. Proc. 2018-30) | $3,500 | $7,000 | $1,350 / $2,700 | $6,750 / $13,500 |
| 2020 | not retrieved | not retrieved | not retrieved | not retrieved |
| 2021 (Rev. Proc. 2020-32) | $3,600 | $7,200 | $1,400 / $2,800 | $7,000 / $14,000 |
| 2022 (Rev. Proc. 2021-25) | $3,650 | $7,300 | $1,400 / $2,800 | $7,050 / $14,100 |
| 2023 (Rev. Proc. 2022-24) | $3,850 | $7,750 | $1,500 / $3,000 | $7,500 / $15,000 |
| 2024 (Rev. Proc. 2023-23) | $4,150 | $8,300 | $1,600 / $3,200 | $8,050 / $16,100 |
| 2025 (Rev. Proc. 2024-25) | $4,300 | $8,550 | $1,650 / $3,300 | $8,300 / $16,600 |
| 2026 (Rev. Proc. 2025-19) | $4,400 | $8,750 | $1,700 / $3,400 (search summary) | $8,500 / $17,000 (search summary) |

The model reads only the 2025 limits (via `us_policy.hsa_contribution_limit_*_2025`); for a 2019 start, `limit_multiplier`
in `HsaRules` can scale them (2019 / 2025 = 0.814 self-only, 0.819 family), but that scales the policy in all years.
Parameter names carrying "_2025" make the year explicit; a historical run should add year-indexed values.

## 6. Other values noticed

* `coverage.esi.*` initial offer rates, self-funded shares, worker premium shares and `coverage.esi.hdhp_share` cite
  "KFF EHBS 2024". The 29% HDHP/SO share is the **2023** KFF value (verified; the 2019 value was 30%), and the source
  string says 2024. The size-specific offer rates and self-funded shares are labelled "figures recalled" in the params
  file itself and were not verified here. For a 2019 calibration they should be the 2019 KFF values (offer: 3-9 workers
  47%, 25-49 77%, 50-199 93%, 200+ 99%; premium shares single 18%, family 30%; self-funded 61% of covered workers);
  see `calibration/targets_2019.toml`. `coverage.esi.initial_single_share` = 0.83 and `initial_family_share` = 0.71
  imply worker contributions of 17% and 29% (KFF 2024, not verified; KFF 2019 is 18% and 30%).
* `coverage.aca.catastrophic_min_deductible` = 8,500 is not an IRS or CMS constant to verify as read; treat as UNVERIFIED.
* `Policy::default().prices.posted_prices = true` and `surprise_billing_protection = true` are 2022+ law. For 2019 they
  were false; the history scenario sets them accordingly.
