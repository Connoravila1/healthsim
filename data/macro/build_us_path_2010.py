#!/usr/bin/env python3
"""Extend the real monthly US macro path back to 2010 (for the 2012-2019 ACA out-of-sample scenario).

Same columns, sources and definitions as build_us_path.py (this script imports its helpers and follows its main()),
but the output covers 2010-01 .. 2024-12 and is written to us_2010_2024.csv only; us_2015_2024.csv and
us_2017_2024.csv are untouched. FRED raw files in raw/ are the ones build_us_path.py already fetched (UNRATE, CPIAUCSL,
CPIMEDSL, FEDFUNDS, DGS10, CSUSHPINSA, GDPC1, BAA10Y, CES0500000003, USREC all start before 2010).
The only extra raw file is raw/SP500_yahoo_monthly_2009.json (same Yahoo Finance ^GSPC monthly query with period1 =
2009-01-01 instead of 2013-09, so that the year-over-year equity return exists from 2010-01); where both Yahoo files
cover a month the older file's value is used so that 2015-2024 rows are identical to us_2015_2024.csv.
Run:  python3 build_us_path_2010.py [--fetch-sp500]
"""
import csv, json, sys, datetime, urllib.request
import build_us_path as b

YAHOO_2009 = "https://query1.finance.yahoo.com/v8/finance/chart/%5EGSPC?period1=1230768000&period2=1790000000&interval=1mo"

def load_sp500(path):
    d = json.load(open(path))["chart"]["result"][0]
    out = {}
    for t, c in zip(d["timestamp"], d["indicators"]["quote"][0]["close"]):
        dt = datetime.datetime.fromtimestamp(t, datetime.timezone.utc)
        if c is not None:
            out[(dt.year, dt.month)] = c
    return out

def main():
    new = b.RAW / "SP500_yahoo_monthly_2009.json"
    if "--fetch-sp500" in sys.argv:
        req = urllib.request.Request(YAHOO_2009, headers={"User-Agent": "Mozilla/5.0"})
        new.write_bytes(urllib.request.urlopen(req).read())
    un = b.read_series("UNRATE"); cpi = b.yoy(b.read_series("CPIAUCSL")); med = b.yoy(b.read_series("CPIMEDSL"))
    ff = b.read_series("FEDFUNDS"); y10 = b.read_series("DGS10"); hp = b.yoy(b.read_series("CSUSHPINSA"))
    gdp = b.quarterly_growth(b.read_series("GDPC1")); spr = b.read_series("BAA10Y")
    wage = b.yoy(b.read_series("CES0500000003")); rec = b.read_series("USREC")
    eq_level = load_sp500(new)
    eq_level.update(load_sp500(b.RAW / "SP500_yahoo_monthly.json"))
    eq = b.yoy(eq_level)

    months = [(y, m) for y in range(2010, 2025) for m in range(1, 13)]
    rec_months = [k for k in sorted(rec) if rec[k] >= 0.5]
    trough = {k: True for k in rec_months if b.prev(k, -1) not in rec_months}
    recovery = set()
    for k in trough:
        for i in range(1, 13):
            recovery.add(b.prev(k, -i))
    crisis = {(2020, 3), (2020, 4)}
    def regime_for(k):
        if k in crisis: return "crisis"
        if k in rec_months: return "recession"
        if k in recovery: return "recovery"
        return "expansion"
    cols = ["date", "unemployment_rate", "wage_growth", "cpi_inflation", "medical_price_inflation", "policy_rate",
            "yield_10y", "equity_return", "house_price_return", "gdp_growth", "credit_spread", "regime"]
    with open(b.HERE / "us_2010_2024.csv", "w", newline="") as f:
        w = csv.writer(f); w.writerow(cols)
        for k in months:
            r = [f"{k[0]}-{k[1]:02d}", un[k] / 100, wage[k], cpi[k], med[k], ff[k] / 100, y10[k] / 100,
                 eq[k], hp[k], gdp[k], spr[k] / 100, regime_for(k)]
            w.writerow([r[0]] + [f"{x:.6f}" if isinstance(x, float) else x for x in r[1:]])
    print("wrote", len(months), "rows to us_2010_2024.csv")

if __name__ == "__main__":
    main()
