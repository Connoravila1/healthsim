# Life table and population data (retrieved 2026-11-27)

## Source substitution: NCHS 2019, not SSA
The SSA Office of the Chief Actuary pages (e.g. https://www.ssa.gov/oact/STATS/table4c6_2019_TR2022.html,
https://www.ssa.gov/oact/HistEst/PerLifeTables/2019/PerLifeTables2019.html) returned HTTP 403 (Akamai
Access Denied) to both curl and WebFetch, so `ssa_2019_period.csv` was NOT produced. Search snippets
suggest the SSA TR2022 2019 male age-0 qx is 0.006081 (NCHS: 0.006080), so the two are close.
Fall back used: CDC/NCHS "United States Life Tables, 2019" (Arias & Xu, NVSR vol 70 no 19, March 22, 2022):
- https://www.cdc.gov/nchs/data/nvsr/nvsr70/nvsr70-19.pdf (saved as `raw/nvsr70-19.pdf`, text in `raw/nvsr70-19.txt`)
- Table 2 (males) and Table 3 (females) qx.

`nchs_2019_period.csv` (`age,sex,qx`): ages 0-100, M/F. Age 100 means "100 and over" with qx = 1.0
(NCHS terminal row). SSA's table runs to 119; NCHS does not. The 2018 table was not fetched.
To get the SSA file, download it in a browser and replace/add `ssa_2019_period.csv`.

## Population
`../population/us_2019_age_sex.csv` (`age,sex,population`): Census Vintage 2019 resident population,
July 1, 2019, single year of age 0-99 plus 100+ (age 100 = 100+, top-coded), from
https://www2.census.gov/programs-surveys/popest/tables/2010-2019/national/asrh/nc-est2019-syasexn.xlsx
(NC-EST2019-SYASEXN, released June 2020; raw copy in `../population/raw/`). Total 328,239,523.
The NC-EST2019-AGESEX-RES csv path was not available (404), so this equivalent table was used.

## Sanity check (`python3 check_crude.py`)
Implied crude rate = sum(pop x qx)/sum(pop) x 100k = **900.1 per 100k** (2.95M deaths) vs NCHS 869.7 (+3.5%).
Most of the gap is the 100+ row: 100,322 people x qx 1.0 adds ~30 per 100k. Excluding the 100+ group,
the implied rate is 869.8 per 100k (ages 0-99 only), within 0.01% of NCHS. A residual gap is expected anyway,
since period qx applied to the mid-year population is only approximate.
