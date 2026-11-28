#!/usr/bin/env python3
"""Implied crude death rate = sum(pop * qx) / sum(pop) * 100k vs NCHS 2019 (869.7)."""
import csv, os
here = os.path.dirname(os.path.abspath(__file__))
def load(p, col):
    with open(p) as f:
        return {(int(r['age']), r['sex']): float(r[col]) for r in csv.DictReader(f)}
pop = load(os.path.join(here, '..', 'population', 'us_2019_age_sex.csv'), 'population')
qx = load(os.path.join(here, 'nchs_2019_period.csv'), 'qx')
deaths = sum(pop[k] * qx[k] for k in pop)
tot = sum(pop.values())
rate = deaths / tot * 1e5
print(f'population {tot:,.0f}  implied deaths {deaths:,.0f}')
print(f'implied crude rate {rate:.1f} per 100k vs NCHS 869.7 ({(rate/869.7-1)*100:+.1f}%)')
