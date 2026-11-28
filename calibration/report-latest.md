# Calibration report 20261128-081938

Scenario `us_2019_2023`, 2 runs of 30000 people. 23 of 75 computed targets pass; 0 not computed; 6 not modelled.

A target passes when the mean over runs is within its `tolerance` (relative) or `abs_tolerance`, or inside `[low, high]`.

| id | metric | year | target | band | simulated (mean) | p5 to p95 | result |
|---|---|---|---|---|---|---|---|
| spending_per_capita_phc_2019 | spending_per_capita | 2019 | 967600 | 940000 to 995000 | 674470 | 671028 to 677913 | FAIL |
| nhe_per_capita_2019 | derived:nhe_per_capita_usd | 2019 | 11487 | 11487 to 11582 | 7740 | 7706 to 7773 | FAIL |
| nhe_total_2019_usd_bn | derived:nhe_total_usd_bn | 2019 | 3805 | 3795 to 3805 | not modelled |  | not modelled (the population is scaled, so only per-capita spending is comparable (see nhe_per_capita_usd)) |
| nhe_gdp_share_2019 | derived:nhe_share_of_gdp | 2019 | 0.1770 | 0.1770 to 0.1770 | not modelled |  | not modelled (no GDP level is modelled) |
| phc_share_out_of_pocket_2019 | derived:phc_share_out_of_pocket | 2019 | 0.1310 | 0.1271 to 0.1349 | 0.1851 | 0.1837 to 0.1865 | FAIL |
| phc_share_private_insurance_2019 | derived:phc_share_private_insurance | 2019 | 0.3260 | 0.3162 to 0.3358 | 0.5170 | 0.5099 to 0.5240 | FAIL |
| phc_share_medicare_2019 | derived:phc_share_medicare | 2019 | 0.2340 | 0.2270 to 0.2410 | 0.1569 | 0.1557 to 0.1582 | FAIL |
| phc_share_medicaid_2019 | derived:phc_share_medicaid | 2019 | 0.1720 | 0.1668 to 0.1772 | 0.0374 | 0.0364 to 0.0385 | FAIL |
| phc_share_other_health_programs_2019 | derived:phc_share_other_health_programs | 2019 | 0.0430 | 0.0417 to 0.0443 | 0.0205 | 0.0204 to 0.0206 | FAIL |
| phc_share_other_third_party_2019 | derived:phc_share_other_third_party | 2019 | 0.0940 | 0.0912 to 0.0968 | 0.0831 | 0.0770 to 0.0892 | FAIL |
| phc_share_public_total_2019 | derived:phc_share_public_total | 2019 | 0.4490 | 0.4350 to 0.4600 | 0.2148 | 0.2125 to 0.2172 | FAIL |
| nhe_share_private_insurance_2019 | derived:nhe_share_private_insurance | 2019 | 0.3100 | 0.3007 to 0.3193 | 0.5495 | 0.5434 to 0.5555 | FAIL |
| nhe_share_medicare_2019 | derived:nhe_share_medicare | 2019 | 0.2120 | 0.2056 to 0.2184 | 0.1464 | 0.1453 to 0.1474 | FAIL |
| nhe_share_medicaid_2019 | derived:nhe_share_medicaid | 2019 | 0.1620 | 0.1571 to 0.1669 | 0.0349 | 0.0340 to 0.0358 | FAIL |
| nhe_share_out_of_pocket_2019 | derived:nhe_share_out_of_pocket | 2019 | 0.1100 | 0.1067 to 0.1133 | 0.1727 | 0.1712 to 0.1741 | FAIL |
| nhe_share_other_2019 | derived:nhe_share_other | 2019 | 0.2060 | 0.1998 to 0.2122 | 0.0966 | 0.0910 to 0.1022 | FAIL |
| insurer_admin_share_nhe_2019 | derived:insurer_admin_share_of_nhe | 2019 | 0.0770 | 0.0640 to 0.0770 | 0.0628 | 0.0619 to 0.0637 | FAIL |
| spending_share_top_1pct_2019 | derived:spending_share_top_1pct | 2019 | 0.2070 | 0.1970 to 0.2170 | 0.2203 | 0.2194 to 0.2212 | pass |
| spending_share_top_5pct_2019 | derived:spending_share_top_5pct | 2019 | 0.4880 | 0.4640 to 0.5120 | 0.5429 | 0.5406 to 0.5453 | pass |
| spending_share_top_10pct_2019 | derived:spending_share_top_10pct | 2019 | 0.6500 | 0.6170 to 0.6830 | 0.7059 | 0.7048 to 0.7070 | pass |
| spending_share_bottom_50pct_2019 | derived:spending_share_bottom_50pct | 2019 | 0.0300 | 0.0280 to 0.0320 | 0.0437 | 0.0433 to 0.0441 | FAIL |
| uninsured_rate_2019 | uninsured_rate | 2019 | 0.0920 | 0.0800 to 0.1030 | 0.1125 | 0.1078 to 0.1173 | FAIL |
| uninsured_rate_age_0_18_2019 | derived:uninsured_rate_age_0_18 | 2019 | 0.0550 | 0.0510 to 0.0570 | 0.0833 | 0.0794 to 0.0872 | FAIL |
| uninsured_rate_age_19_64_2019 | derived:uninsured_rate_age_19_64 | 2019 | 0.1300 | 0.1110 to 0.1470 | 0.1431 | 0.1387 to 0.1475 | pass |
| uninsured_rate_age_65plus_2019 | derived:uninsured_rate_age_65_plus | 2019 | 0.0100 | 0.0090 to 0.0110 | 0.0000 | 0.0000 to 0.0000 | FAIL |
| uninsured_rate_fpl_lt100_2019 | derived:uninsured_rate_fpl_lt100 | 2019 | 0.1590 | 0.1510 to 0.1670 | 0.1931 | 0.1919 to 0.1942 | FAIL |
| uninsured_rate_fpl_lt138_2019 | derived:uninsured_rate_fpl_lt138 | 2019 | 0.1540 | 0.1480 to 0.1600 | 0.1676 | 0.1673 to 0.1679 | pass |
| uninsured_rate_fpl_100_199_2019 | derived:uninsured_rate_fpl_100_199 | 2019 | 0.1410 | 0.1350 to 0.1470 | 0.1022 | 0.0983 to 0.1061 | FAIL |
| uninsured_rate_fpl_200_299_2019 | derived:uninsured_rate_fpl_200_299 | 2019 | 0.1100 | 0.1050 to 0.1150 | 0.1305 | 0.1173 to 0.1438 | pass |
| uninsured_rate_fpl_300_399_2019 | derived:uninsured_rate_fpl_300_399 | 2019 | 0.0830 | 0.0780 to 0.0880 | 0.1344 | 0.1258 to 0.1430 | FAIL |
| uninsured_rate_fpl_ge400_2019 | derived:uninsured_rate_fpl_ge400 | 2019 | 0.0300 | 0.0280 to 0.0320 | 0.0786 | 0.0757 to 0.0814 | FAIL |
| coverage_share_employer_2019 | derived:coverage_share_employer | 2019 | 0.5540 | 0.5540 to 0.5640 | 0.5427 | 0.5412 to 0.5442 | pass |
| coverage_share_medicaid_2019 | derived:coverage_share_medicaid | 2019 | 0.1980 | 0.1720 to 0.1980 | 0.1424 | 0.1409 to 0.1438 | FAIL |
| coverage_share_medicare_2019 | derived:coverage_share_medicare | 2019 | 0.1810 | 0.1810 to 0.1810 | 0.1766 | 0.1764 to 0.1769 | pass |
| coverage_share_direct_purchase_2019 | derived:coverage_share_direct_purchase | 2019 | 0.1310 | 0.1020 to 0.1310 | 0.1598 | 0.1484 to 0.1713 | FAIL |
| marketplace_share_2019 | derived:marketplace_enrollment_share | 2019 | 0.0300 | 0.0290 to 0.0340 | 0.1229 | 0.1148 to 0.1310 | FAIL |
| medicare_share_2019 | derived:medicare_enrollment_share | 2019 | 0.1820 | 0.1810 to 0.1820 | 0.1766 | 0.1764 to 0.1769 | pass |
| medicaid_chip_share_2019 | derived:medicaid_chip_enrollment_share | 2019 | 0.2300 | 0.2160 to 0.2420 | 0.1424 | 0.1409 to 0.1438 | FAIL |
| medicaid_expansion_states_2019 | derived:medicaid_expansion_jurisdictions | 2019 | 34.0 | 33.0 to 34.0 | 33.9 | 33.9 to 34.0 | pass |
| esi_offer_firms_overall_2019 | derived:esi_offer_rate_firms_overall | 2019 | 0.5700 | 0.5700 to 0.5700 | 0.4838 | 0.4631 to 0.5045 | FAIL |
| esi_offer_3_9_2019 | derived:esi_offer_rate_3_9 | 2019 | 0.4700 | 0.4700 to 0.4700 | 0.4189 | 0.3877 to 0.4500 | FAIL |
| esi_offer_3_49_2019 | derived:esi_offer_rate_3_49 | 2019 | 0.5400 | 0.5400 to 0.5400 | 0.4448 | 0.4194 to 0.4703 | FAIL |
| esi_offer_50_199_2019 | derived:esi_offer_rate_50_199 | 2019 | 0.9300 | 0.9300 to 0.9300 | 0.8365 | 0.8181 to 0.8550 | FAIL |
| esi_offer_200plus_2019 | derived:esi_offer_rate_200_plus | 2019 | 0.9900 | 0.9900 to 0.9900 | 0.9996 | 0.9993 to 1.0000 | pass |
| esi_worker_offer_2019 | esi_worker_offer_rate | 2019 | 0.7200 | 0.7000 to 0.9000 | 0.6583 | 0.6524 to 0.6641 | pass |
| esi_takeup_2019 | esi_takeup_rate | 2019 | 0.7600 | 0.7300 to 0.7900 | 0.8086 | 0.8054 to 0.8117 | pass |
| esi_premium_single_2019 | derived:esi_avg_premium_single_usd | 2019 | 7188 | 7188 to 7188 | 4837 | 4749 to 4924 | FAIL |
| esi_premium_family_2019 | derived:esi_avg_premium_family_usd | 2019 | 20576 | 20576 to 20576 | 11967 | 11534 to 12399 | FAIL |
| esi_worker_contrib_single_2019 | derived:esi_worker_contribution_single_usd | 2019 | 1242 | 1242 to 1242 | 867.9 | 852.0 to 883.9 | FAIL |
| esi_worker_contrib_family_2019 | derived:esi_worker_contribution_family_usd | 2019 | 6015 | 6015 to 6015 | 3562 | 3432 to 3692 | FAIL |
| esi_worker_share_single_2019 | derived:esi_worker_premium_share_single | 2019 | 0.1800 | 0.1700 to 0.1900 | 0.1794 | 0.1794 to 0.1795 | pass |
| esi_worker_share_family_2019 | derived:esi_worker_premium_share_family | 2019 | 0.3000 | 0.2900 to 0.3100 | 0.2977 | 0.2976 to 0.2977 | pass |
| esi_worker_share_nhe_2019 | derived:esi_worker_premium_share_nhe | 2019 | 0.2700 | 0.2700 to 0.2700 | 0.2713 | 0.2703 to 0.2723 | pass |
| esi_self_funded_covered_workers_2019 | derived:self_funded_share_of_covered_workers | 2019 | 0.6100 | 0.6100 to 0.6100 | 0.8429 | 0.8411 to 0.8447 | FAIL |
| esi_hdhp_so_2019 | derived:hdhp_savings_option_share_of_covered_workers | 2019 | 0.3000 | 0.3000 to 0.3000 | 0.2523 | 0.2523 to 0.2523 | FAIL |
| esi_ave_deductible_2019 | derived:esi_avg_deductible_single_usd | 2019 | 1655 | 1655 to 1655 | 1644 | 1634 to 1653 | pass |
| benchmark_premium_2019 | derived:marketplace_benchmark_premium_monthly_usd | 2019 | 478.0 | 478.0 to 478.0 | 648.3 | 642.4 to 654.1 | FAIL |
| private_medicare_price_ratio_2019 | derived:private_to_medicare_hospital_price_ratio | 2019 | 2.4700 | 2.2400 to 2.5200 | 2.3252 | 2.3068 to 2.3437 | pass |
| crude_death_rate_2019 | derived:crude_death_rate_per_100k | 2019 | 869.7 | 869.7 to 869.7 | 1131 | 1106 to 1156 | FAIL |
| age_adj_death_rate_2019 | derived:age_adjusted_death_rate_per_100k | 2019 | 715.2 | 715.2 to 715.2 | 914.3 | 900.5 to 928.1 | FAIL |
| death_rate_age_under1_2019 | derived:death_rate_per_100k_age_under1 | 2019 | 553.0 | 536.4 to 569.6 | 1048 | 779.0 to 1317 | FAIL |
| death_rate_age_1_4_2019 | derived:death_rate_per_100k_age_1_4 | 2019 | 23.3 | 22.6 to 24.0 | 110.2 | 11.0 to 209.4 | FAIL |
| death_rate_age_5_14_2019 | derived:death_rate_per_100k_age_5_14 | 2019 | 13.4 | 13.0 to 13.8 | 26.5 | 2.6539 to 50.4 | FAIL |
| death_rate_age_15_24_2019 | derived:death_rate_per_100k_age_15_24 | 2019 | 69.7 | 67.6 to 71.8 | 127.7 | 104.8 to 150.6 | FAIL |
| death_rate_age_25_34_2019 | derived:death_rate_per_100k_age_25_34 | 2019 | 128.8 | 124.9 to 132.7 | 294.8 | 262.4 to 327.1 | FAIL |
| death_rate_age_35_44_2019 | derived:death_rate_per_100k_age_35_44 | 2019 | 199.2 | 193.2 to 205.2 | 266.7 | 255.2 to 278.3 | FAIL |
| death_rate_age_45_54_2019 | derived:death_rate_per_100k_age_45_54 | 2019 | 392.4 | 380.6 to 404.2 | 645.8 | 634.0 to 657.5 | FAIL |
| death_rate_age_55_64_2019 | derived:death_rate_per_100k_age_55_64 | 2019 | 883.3 | 856.8 to 909.8 | 1211 | 1180 to 1242 | FAIL |
| death_rate_age_65_74_2019 | derived:death_rate_per_100k_age_65_74 | 2019 | 1765 | 1712 to 1818 | 2421 | 2291 to 2551 | FAIL |
| death_rate_age_75_84_2019 | derived:death_rate_per_100k_age_75_84 | 2019 | 4308 | 4179 to 4438 | 4780 | 4627 to 4933 | pass |
| death_rate_age_85plus_2019 | derived:death_rate_per_100k_age_85plus | 2019 | 13229 | 12832 to 13626 | 14307 | 13662 to 14953 | pass |
| infant_mortality_2019 | derived:infant_mortality_per_1000_births | 2019 | 5.5800 | 5.5800 to 5.5800 | 10.4 | 7.7276 to 13.0 | FAIL |
| medical_debt_prevalence_2019 | derived:medical_debt_collections_prevalence | 2019 | 0.1800 | 0.1500 to 0.2200 | 0.1942 | 0.1928 to 0.1956 | pass |
| medical_debt_outstanding_2019 | derived:medical_debt_collections_outstanding_usd_per_capita | 2019 | 300.0 | 247.0 to 427.0 | 531.7 | 519.9 to 543.6 | FAIL |
| medical_bankruptcy_2019 | derived:medical_bankruptcies_per_100k | 2019 | 50.0 | 9.0000 to 162.0 | 185.5 | 173.5 to 197.5 | FAIL |
| hospitals_total_2019 | derived:hospitals_total | 2019 | 6090 | 6090 to 6090 | not modelled |  | not modelled (no federal, psychiatric or long-term hospital types) |
| hospitals_community_2019 | derived:community_hospitals | 2019 | 5141 | 5141 to 5141 | 5396 | 5006 to 5786 | pass |
| hospital_beds_per_1000_2019 | derived:community_hospital_beds_per_1000 | 2019 | 2.4000 | 2.4000 to 2.4000 | not modelled |  | not modelled (capacity is in resource units, not staffed beds) |
| physicians_per_10k_2019 | derived:physicians_patient_care_per_10k | 2019 | 28.2 | 27.0 to 29.0 | not modelled |  | not modelled (no physician headcount: capacity is in resource units) |
| rural_closures_2019 | derived:rural_hospital_closures_per_year | 2019 | 17.0 | 10.0 to 17.0 | not modelled |  | not modelled (exits are not tracked by rural status) |
| unemployment_2019 | avg_unemployment_rate | 2019 | 0.0368 | 0.0368 to 0.0370 | 0.0367 | 0.0367 to 0.0367 | pass |

Sources:

* `spending_per_capita_phc_2019`: CMS Office of the Actuary, National Health Expenditure Accounts historical tables (nhe-tables.zip, CY1960-2024 release of Dec 2025), Table 06 (personal health care by source of funds) and Table 01 (PHC $3,205.3B; $9,676 per capita)
* `nhe_per_capita_2019`: CMS Office of the Actuary, National Health Expenditure Accounts historical tables (nhe-tables.zip, CY1960-2024 release of Dec 2025), Table 01 (revised: $11,487); original Dec 2020 release $11,582 (CMS press release 2020-12-16)
* `nhe_total_2019_usd_bn`: CMS Office of the Actuary, National Health Expenditure Accounts historical tables (nhe-tables.zip, CY1960-2024 release of Dec 2025), Table 01; CDC Health, United States lists $3,795B for 2019 (older vintage)
* `nhe_gdp_share_2019`: CMS Office of the Actuary, National Health Expenditure Accounts historical tables (nhe-tables.zip, CY1960-2024 release of Dec 2025), Table 01
* `phc_share_out_of_pocket_2019`: CMS Office of the Actuary, National Health Expenditure Accounts historical tables (nhe-tables.zip, CY1960-2024 release of Dec 2025), Table 06 (personal health care by source of funds), 2019 percent distribution, Out of pocket
* `phc_share_private_insurance_2019`: CMS Office of the Actuary, National Health Expenditure Accounts historical tables (nhe-tables.zip, CY1960-2024 release of Dec 2025), Table 06 (personal health care by source of funds), 2019 percent distribution, Private health insurance
* `phc_share_medicare_2019`: CMS Office of the Actuary, National Health Expenditure Accounts historical tables (nhe-tables.zip, CY1960-2024 release of Dec 2025), Table 06 (personal health care by source of funds), 2019 percent distribution, Medicare
* `phc_share_medicaid_2019`: CMS Office of the Actuary, National Health Expenditure Accounts historical tables (nhe-tables.zip, CY1960-2024 release of Dec 2025), Table 06 (personal health care by source of funds), 2019 percent distribution, Medicaid (federal + state)
* `phc_share_other_health_programs_2019`: CMS Office of the Actuary, National Health Expenditure Accounts historical tables (nhe-tables.zip, CY1960-2024 release of Dec 2025), Table 06 (personal health care by source of funds), 2019 percent distribution, Other health insurance programs (CHIP, DoD, VA)
* `phc_share_other_third_party_2019`: CMS Office of the Actuary, National Health Expenditure Accounts historical tables (nhe-tables.zip, CY1960-2024 release of Dec 2025), Table 06 (personal health care by source of funds), 2019 percent distribution, Other third party payers and programs (worksite, philanthropy, other public programs)
* `phc_share_public_total_2019`: CMS Office of the Actuary, National Health Expenditure Accounts historical tables (nhe-tables.zip, CY1960-2024 release of Dec 2025), Table 06 (personal health care by source of funds): Medicare 23.4% + Medicaid 17.2% + other health insurance programs 4.3%
* `nhe_share_private_insurance_2019`: CMS Office of the Actuary, National Health Expenditure Accounts historical tables (nhe-tables.zip, CY1960-2024 release of Dec 2025), Table 03, 2019: Private Health Insurance $1,179.3B over NHE $3,805.1B
* `nhe_share_medicare_2019`: CMS Office of the Actuary, National Health Expenditure Accounts historical tables (nhe-tables.zip, CY1960-2024 release of Dec 2025), Table 03, 2019: Medicare $805.2B over NHE $3,805.1B
* `nhe_share_medicaid_2019`: CMS Office of the Actuary, National Health Expenditure Accounts historical tables (nhe-tables.zip, CY1960-2024 release of Dec 2025), Table 03, 2019: Medicaid $615.4B over NHE $3,805.1B
* `nhe_share_out_of_pocket_2019`: CMS Office of the Actuary, National Health Expenditure Accounts historical tables (nhe-tables.zip, CY1960-2024 release of Dec 2025), Table 03, 2019: Out of pocket $420.4B over NHE $3,805.1B
* `nhe_share_other_2019`: CMS Office of the Actuary, National Health Expenditure Accounts historical tables (nhe-tables.zip, CY1960-2024 release of Dec 2025), Table 03, 2019: All other: other health insurance programs $145.0B + other third party and public health $441.4B + investment $198.3B over NHE $3,805.1B
* `insurer_admin_share_nhe_2019`: CMS Office of the Actuary, National Health Expenditure Accounts historical tables (nhe-tables.zip, CY1960-2024 release of Dec 2025), Table 01 (Government Administration and Non-Medical Insurance $293.0B of $3,805.1B) and Table 02 (Government Administration $48.4B; Non-Medical Insurance $244.6B)
* `spending_share_top_1pct_2019`: AHRQ MEPS Statistical Brief #540 (Mitchell, Feb 2022), 2019 Full Year Consolidated File, Figure 1
* `spending_share_top_5pct_2019`: AHRQ MEPS Statistical Brief #540 (Mitchell, Feb 2022), 2019 Full Year Consolidated File, Figure 1
* `spending_share_top_10pct_2019`: AHRQ MEPS Statistical Brief #540 (Mitchell, Feb 2022), 2019 Full Year Consolidated File, Figure 1
* `spending_share_bottom_50pct_2019`: AHRQ MEPS Statistical Brief #540 (Mitchell, Feb 2022), 2019 Full Year Consolidated File, Figure 1
* `uninsured_rate_2019`: Census, Health Insurance Coverage in the United States: 2019 (P60-271), Table 1 (ACS, coverage at time of interview) = 9.2%; CPS ASEC 8.0% (low); NHIS 10.3% (high, NCHS NHIS Early Release, Health Insurance Coverage 2023 (June 2024), Table I (uninsured at time of interview, 2019 post-redesign weights))
* `uninsured_rate_age_0_18_2019`: Census P60-271 text: ACS children under 19 uninsured at interview 5.7%; CPS ASEC under 19 uninsured all year 5.2%; NHIS 0-17 5.1% (Table I of NHIS ER 2023)
* `uninsured_rate_age_19_64_2019`: Census P60-271 text and Table A-1: CPS ASEC adults 19-64 uninsured all year 11.1%; NHIS adults 18-64 uninsured at interview 14.7% (NHIS ER 2023 Table I)
* `uninsured_rate_age_65plus_2019`: Census P60-271 text: 1.1% of adults 65+ uninsured all year (CPS); NHIS 65+ 0.9% (NHIS ER 2023 Table I)
* `uninsured_rate_fpl_lt100_2019`: Census P60-271, Table A-1 (CPS ASEC): below 100% of poverty, any-health-insurance rate 84.1%, so uninsured all year 15.9% (all ages, poverty universe)
* `uninsured_rate_fpl_lt138_2019`: Census P60-271, Table A-1 (CPS ASEC): below 138% of poverty, any-health-insurance rate 84.6%, so uninsured all year 15.4% (all ages, poverty universe)
* `uninsured_rate_fpl_100_199_2019`: Census P60-271, Table A-1 (CPS ASEC): 100-199% of poverty, any-health-insurance rate 85.9%, so uninsured all year 14.1% (all ages, poverty universe)
* `uninsured_rate_fpl_200_299_2019`: Census P60-271, Table A-1 (CPS ASEC): 200-299% of poverty, any-health-insurance rate 89.0%, so uninsured all year 11.0% (all ages, poverty universe)
* `uninsured_rate_fpl_300_399_2019`: Census P60-271, Table A-1 (CPS ASEC): 300-399% of poverty, any-health-insurance rate 91.7%, so uninsured all year 8.3% (all ages, poverty universe)
* `uninsured_rate_fpl_ge400_2019`: Census P60-271, Table A-1 (CPS ASEC): at or above 400% of poverty, any-health-insurance rate 97.0%, so uninsured all year 3.0% (all ages, poverty universe)
* `coverage_share_employer_2019`: Census P60-271 Table 1: ACS employment-based 55.4%; CPS any-time 56.4%
* `coverage_share_medicaid_2019`: Census P60-271 Table 1: ACS Medicaid 19.8%; CPS any-time 17.2%
* `coverage_share_medicare_2019`: Census P60-271 Table 1: ACS Medicare 18.1%; CPS any-time 18.1%
* `coverage_share_direct_purchase_2019`: Census P60-271 Table 1: ACS direct purchase 13.1% (includes marketplace and Medigap); CPS any-time 10.2%
* `marketplace_share_2019`: NHE Table 22: marketplace enrollees 9.8M of 331.3M (2.96%); Census CPS Table 1: 9.7M = 3.0%; CMS 2019 open enrollment plan selections 11.4M (3.4%), CMS Health Insurance Exchanges 2023 Open Enrollment Report Figure 1
* `medicare_share_2019`: CMS Office of the Actuary, National Health Expenditure Accounts historical tables (nhe-tables.zip, CY1960-2024 release of Dec 2025), Table 22: Medicare 60.2M of 331.3M; Census ACS 18.1%
* `medicaid_chip_share_2019`: NHE Table 22: Medicaid 72.9M + CHIP 7.2M = 80.1M of 331.3M (24.2%); KFF Medicaid Enrollment and Unwinding Tracker: about 71M in Feb 2020 (21.6% of 328M); Census ACS Medicaid 19.8%
* `medicaid_expansion_states_2019`: KFF, Status of State Medicaid Expansion Decisions (state indicator): 34 jurisdictions (33 states plus DC) had expanded as of end of 2019 (Maine and Virginia effective 2019); Census P60-271: 32 states plus DC as of Jan 1, 2019
* `esi_offer_firms_overall_2019`: KFF Employer Health Benefits Survey 2019 (full report; sections 1, 2, 6, 7, 10), Section 2: 57% of firms with 3+ workers offer
* `esi_offer_3_9_2019`: KFF Employer Health Benefits Survey 2019 (full report; sections 1, 2, 6, 7, 10), Section 2, Figure 2.3: 47% of firms with 3-9 workers
* `esi_offer_3_49_2019`: KFF Employer Health Benefits Survey 2019 (full report; sections 1, 2, 6, 7, 10), Section 2: 54% of firms with 3-49 workers (25-49 workers: 77%)
* `esi_offer_50_199_2019`: KFF Employer Health Benefits Survey 2019 (full report; sections 1, 2, 6, 7, 10), Section 2: 93% of firms with 50-199 workers
* `esi_offer_200plus_2019`: KFF Employer Health Benefits Survey 2019 (full report; sections 1, 2, 6, 7, 10), Section 2: 99% of firms with 200+ workers
* `esi_worker_offer_2019`: KFF Employer Health Benefits Survey 2019 (full report; sections 1, 2, 6, 7, 10), Section 2/3: 90% of workers are at a firm that offers; 80% of workers at offering firms are eligible (0.90 x 0.80 = 0.72)
* `esi_takeup_2019`: KFF Employer Health Benefits Survey 2019 (full report; sections 1, 2, 6, 7, 10), Section 3: 76% of eligible workers enroll in their firm's plan
* `esi_premium_single_2019`: KFF Employer Health Benefits Survey 2019 (full report; sections 1, 2, 6, 7, 10), Section 1: average annual single premium $7,188
* `esi_premium_family_2019`: KFF Employer Health Benefits Survey 2019 (full report; sections 1, 2, 6, 7, 10), Section 1: average annual family premium $20,576
* `esi_worker_contrib_single_2019`: KFF Employer Health Benefits Survey 2019 (full report; sections 1, 2, 6, 7, 10), Section 6: single $1,242 (18% of premium)
* `esi_worker_contrib_family_2019`: KFF Employer Health Benefits Survey 2019 (full report; sections 1, 2, 6, 7, 10), Section 6: family $6,015 (30% of premium)
* `esi_worker_share_single_2019`: KFF Employer Health Benefits Survey 2019 (full report; sections 1, 2, 6, 7, 10), Section 6: 18% of single premium
* `esi_worker_share_family_2019`: KFF Employer Health Benefits Survey 2019 (full report; sections 1, 2, 6, 7, 10), Section 6: 30% of family premium
* `esi_worker_share_nhe_2019`: CMS Office of the Actuary, National Health Expenditure Accounts historical tables (nhe-tables.zip, CY1960-2024 release of Dec 2025), Table 24: employee contribution $283.9B of employer-sponsored premiums $1,050.3B (27.0%); employer share 73.0%
* `esi_self_funded_covered_workers_2019`: KFF Employer Health Benefits Survey 2019 (full report; sections 1, 2, 6, 7, 10), Section 10: 61% of covered workers in partially or fully self-funded plans (17% in firms with 3-199 workers; 80% in firms with 200+)
* `esi_hdhp_so_2019`: KFF Employer Health Benefits Survey 2019 (full report; sections 1, 2, 6, 7, 10), Section 8: 30% of covered workers in an HDHP/SO
* `esi_ave_deductible_2019`: KFF Employer Health Benefits Survey 2019 (full report; sections 1, 2, 6, 7, 10), Section 7: average general annual deductible for single coverage $1,655 (among the 82% of covered workers with one)
* `benchmark_premium_2019`: KFF, Average Marketplace Benchmark Premiums (state indicator): US average second-lowest-cost silver plan, 40-year-old, 2019 = $478/month ($481 in 2018)
* `private_medicare_price_ratio_2019`: RAND, Prices Paid to Hospitals by Private Health Plans (RRA1144-1, Round 4): 247% of Medicare in 2018 (Round 3), 224% in 2020 overall, 252% in 2020 among contributors common to both rounds
* `crude_death_rate_2019`: NCHS NVSR 70(8): 2,854,838 deaths, crude death rate 869.7 per 100,000
* `age_adj_death_rate_2019`: NCHS NVSR 70(8): age-adjusted 715.2 per 100,000 (2000 US standard population)
* `death_rate_age_under1_2019`: NCHS, Deaths: Final Data for 2019, NVSR 70(8), Table 2, total both sexes, age under1
* `death_rate_age_1_4_2019`: NCHS, Deaths: Final Data for 2019, NVSR 70(8), Table 2, total both sexes, age 1-4
* `death_rate_age_5_14_2019`: NCHS, Deaths: Final Data for 2019, NVSR 70(8), Table 2, total both sexes, age 5-14
* `death_rate_age_15_24_2019`: NCHS, Deaths: Final Data for 2019, NVSR 70(8), Table 2, total both sexes, age 15-24
* `death_rate_age_25_34_2019`: NCHS, Deaths: Final Data for 2019, NVSR 70(8), Table 2, total both sexes, age 25-34
* `death_rate_age_35_44_2019`: NCHS, Deaths: Final Data for 2019, NVSR 70(8), Table 2, total both sexes, age 35-44
* `death_rate_age_45_54_2019`: NCHS, Deaths: Final Data for 2019, NVSR 70(8), Table 2, total both sexes, age 45-54
* `death_rate_age_55_64_2019`: NCHS, Deaths: Final Data for 2019, NVSR 70(8), Table 2, total both sexes, age 55-64
* `death_rate_age_65_74_2019`: NCHS, Deaths: Final Data for 2019, NVSR 70(8), Table 2, total both sexes, age 65-74
* `death_rate_age_75_84_2019`: NCHS, Deaths: Final Data for 2019, NVSR 70(8), Table 2, total both sexes, age 75-84
* `death_rate_age_85plus_2019`: NCHS, Deaths: Final Data for 2019, NVSR 70(8), Table 2, total both sexes, age 85+
* `infant_mortality_2019`: NCHS NVSR 70(8): 5.58 infant deaths per 1,000 live births
* `medical_debt_prevalence_2019`: Kluender et al., 'Medical Debt in the United States, 2009-2020', JAMA 2021: 17.8% of individuals with medical debt in collections on credit reports in June 2020 (TransUnion 10% panel); CFPB, Medical Debt Burden in the United States (Mar 2022): 58% of collection tradelines are medical
* `medical_debt_outstanding_2019`: CFPB, Medical Debt Burden in the United States (Mar 2022), footnote 10: estimates of medical debt in collections range from $81B (Health Affairs 2018, CFPB Consumer Credit Panel) to $88B (CFPB, June 2021) to over $140B (Kluender et al. JAMA, June 2020); per capita on 328M residents: $247 to $427
* `medical_bankruptcy_2019`: Contested. Dobkin, Finkelstein, Kluender, Notowidigdo, AER 2018 'The Economic Consequences of Hospital Admissions': hospital admissions explain under 5% of bankruptcies (about 4% of 774,940 total 2019 filings, uscourts.gov = about 31,000 = 9 per 100,000 residents). Himmelstein, Lawless, Thorne, Foohey, Woolhandler, AJPH 2019 'Medical Bankruptcy: Still Common Despite the ACA': 66.5% of filers cite medical expenses or illness-related work loss = about 530,000 a year = 162 per 100,000
* `hospitals_total_2019`: AHA Fast Facts on U.S. Hospitals 2021 (2019 AHA Annual Survey): 6,090 hospitals
* `hospitals_community_2019`: AHA Fast Facts on U.S. Hospitals 2021 (2019 AHA Annual Survey): 5,141 community hospitals (1,805 rural, 3,336 urban)
* `hospital_beds_per_1000_2019`: AHA Fast Facts on U.S. Hospitals 2021 (2019 AHA Annual Survey): 787,995 staffed beds in community hospitals, divided by 328.25M residents (population implied by NCHS crude death rate)
* `physicians_per_10k_2019`: AMA Physician Masterfile via NCHS Health, United States 2020-2021, Table DocSt: 28.2 professionally active physicians in patient care per 10,000 residents in 2019
* `rural_closures_2019`: Sheps Center, Rural Hospital Closures (rural hospital closures and conversions since 2010): 17 in 2019 (10 complete closures, 7 converted)
* `unemployment_2019`: BLS Current Population Survey series LNS14000000 (via FRED UNRATE), mean of the twelve 2019 monthly values = 3.675%; BLS release gives 3.7%

Not modelled (the model cannot produce the metric):

* `nhe_total_2019_usd_bn`: the population is scaled, so only per-capita spending is comparable (see nhe_per_capita_usd)
* `nhe_gdp_share_2019`: no GDP level is modelled
* `hospitals_total_2019`: no federal, psychiatric or long-term hospital types
* `hospital_beds_per_1000_2019`: capacity is in resource units, not staffed beds
* `physicians_per_10k_2019`: no physician headcount: capacity is in resource units
* `rural_closures_2019`: exits are not tracked by rural status
