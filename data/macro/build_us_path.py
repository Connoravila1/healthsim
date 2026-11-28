#!/usr/bin/env python3
"""Build monthly US macro paths for healthsim's PathMacro from raw FRED/Yahoo downloads.

Usage:  python3 build_us_path.py            (reads raw/, writes us_2015_2024.csv and us_2017_2024.csv)
        python3 build_us_path.py --fetch    (re-downloads the raw files first)

Transformations (all rates are fractions, never percents):
  unemployment_rate        UNRATE / 100 (monthly, seasonally adjusted)
  wage_growth              year-over-year change of CES0500000003 (avg hourly earnings, private, all employees)
  cpi_inflation            year-over-year change of CPIAUCSL
  medical_price_inflation  year-over-year change of CPIMEDSL (CPI medical care)
  policy_rate              FEDFUNDS / 100 (effective rate, monthly average)
  yield_10y                monthly average of DGS10 / 100 (blank days skipped)
  equity_return            year-over-year change of the S&P 500 month-end close (price only, no dividends).
                           Source: Yahoo Finance ^GSPC monthly, because FRED's SP500 starts 2016-11 (licence)
  house_price_return       year-over-year change of CSUSHPINSA (Case-Shiller national, not seasonally adjusted)
  gdp_growth               annualised quarterly growth of GDPC1, (q/q)^4 - 1, held constant across the quarter's three months
  credit_spread            BAA10Y / 100 (Moody's Baa minus 10y Treasury), monthly average of daily values
  regime                   see regime_for(): NBER recession months (USREC=1) = recession, 2020-03..2020-04 = crisis,
                           the 12 months after the trough month = recovery, everything else = expansion
Year-over-year (trailing 12 month) changes are used for the "annualised" columns: they are smooth and
need no seasonal adjustment; a month's value therefore lags turning points by up to a year.
"""
import csv, json, sys, datetime, urllib.request
from pathlib import Path
from collections import defaultdict

HERE = Path(__file__).resolve().parent
RAW = HERE / "raw"
FRED = ["UNRATE", "CPIAUCSL", "CPIMEDSL", "FEDFUNDS", "DGS10", "CSUSHPINSA", "GDPC1", "BAA10Y", "CES0500000003", "USREC"]
YAHOO = "https://query1.finance.yahoo.com/v8/finance/chart/%5EGSPC?period1=1380000000&period2=1790000000&interval=1mo"

def fetch():
    RAW.mkdir(exist_ok=True)
    for s in FRED:
        urllib.request.urlretrieve(f"https://fred.stlouisfed.org/graph/fredgraph.csv?id={s}", RAW / f"{s}.csv")
    req = urllib.request.Request(YAHOO, headers={"User-Agent": "Mozilla/5.0"})
    (RAW / "SP500_yahoo_monthly.json").write_bytes(urllib.request.urlopen(req).read())

def ym(s):  # "2019-03-01" -> (2019, 3)
    return int(s[:4]), int(s[5:7])

def read_series(name):
    out = defaultdict(list)
    with open(RAW / f"{name}.csv") as f:
        for row in csv.reader(f):
            if row[0] == "observation_date" or row[1] in ("", "."):
                continue
            out[ym(row[0])].append(float(row[1]))
    return {k: sum(v) / len(v) for k, v in out.items()}  # monthly mean (daily series averaged)

def prev(k, n):
    y, m = k
    t = y * 12 + (m - 1) - n
    return (t // 12, t % 12 + 1)

def yoy(series):
    return {k: series[k] / series[prev(k, 12)] - 1 for k in series if prev(k, 12) in series}

def quarterly_growth(gdp):
    out = {}
    for (y, m), v in gdp.items():
        p = prev((y, m), 3)
        if p in gdp:
            g = (v / gdp[p]) ** 4 - 1
            for d in range(3):
                out[(y, m + d)] = g
    return out

def main():
    if "--fetch" in sys.argv:
        fetch()
    un = read_series("UNRATE"); cpi = yoy(read_series("CPIAUCSL")); med = yoy(read_series("CPIMEDSL"))
    ff = read_series("FEDFUNDS"); y10 = read_series("DGS10"); hp = yoy(read_series("CSUSHPINSA"))
    gdp = quarterly_growth(read_series("GDPC1")); spr = read_series("BAA10Y")
    wage = yoy(read_series("CES0500000003")); rec = read_series("USREC")
    d = json.load(open(RAW / "SP500_yahoo_monthly.json"))["chart"]["result"][0]
    eq = {}
    for t, c in zip(d["timestamp"], d["indicators"]["quote"][0]["close"]):
        dt = datetime.datetime.fromtimestamp(t, datetime.timezone.utc)
        if c is not None:
            eq[(dt.year, dt.month)] = c
    eq = yoy(eq)

    months = [(y, m) for y in range(2015, 2025) for m in range(1, 13)]
    # regime
    rec_months = [k for k in sorted(rec) if rec[k] >= 0.5]
    trough = {}  # last month of each NBER recession run
    for k in rec_months:
        if prev(k, -1) not in rec_months:
            trough[k] = True
    recovery = set()
    for k in trough:
        for i in range(1, 13):
            recovery.add(prev(k, -i))
    crisis = {(2020, 3), (2020, 4)}
    def regime_for(k):
        if k in crisis: return "crisis"
        if k in rec_months: return "recession"
        if k in recovery: return "recovery"
        return "expansion"

    cols = ["date", "unemployment_rate", "wage_growth", "cpi_inflation", "medical_price_inflation", "policy_rate",
            "yield_10y", "equity_return", "house_price_return", "gdp_growth", "credit_spread", "regime"]
    rows = []
    for k in months:
        rows.append([f"{k[0]}-{k[1]:02d}", un[k] / 100, wage[k], cpi[k], med[k], ff[k] / 100, y10[k] / 100,
                     eq[k], hp[k], gdp[k], spr[k] / 100, regime_for(k)])
    def write(name, sel):
        with open(HERE / name, "w", newline="") as f:
            w = csv.writer(f)
            w.writerow(cols)
            for r in sel:
                w.writerow([r[0]] + [f"{x:.6f}" if isinstance(x, float) else x for x in r[1:]])
    write("us_2015_2024.csv", rows)
    write("us_2017_2024.csv", [r for r in rows if r[0] >= "2017-01"])
    print("wrote", len(rows), "rows")

if __name__ == "__main__":
    main()
