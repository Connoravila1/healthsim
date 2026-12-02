"""Build the 2006–2012 income, price, credit and labor scenario from monthly series.

Use build_us_path.py --fetch to populate raw/. Additionally place monthly ^GSPC closes
from January 2005 through December 2009 in raw/SP500_yahoo_monthly_2005.json and FRED
production/nonsupervisory hourly earnings in raw/AHETPI.csv. See calibration/annual/README.md.
"""
import csv
from pathlib import Path

import build_us_path as b
from build_us_path_2010 import load_sp500


def build(raw, output):
    b.RAW = raw
    s = {k: b.read_series(k) for k in b.FRED + ["AHETPI"]}
    wages = b.yoy(s["AHETPI"])
    wages.update(b.yoy(s["CES0500000003"]))
    series = [s["UNRATE"], wages, b.yoy(s["CPIAUCSL"]), b.yoy(s["CPIMEDSL"]),
              s["FEDFUNDS"], s["DGS10"], b.yoy(load_sp500(raw / "SP500_yahoo_monthly_2005.json")),
              b.yoy(s["CSUSHPINSA"]), b.quarterly_growth(s["GDPC1"]), s["BAA10Y"]]
    with (b.HERE / "us_2010_2024.csv").open() as overlap, output.open("w", newline="") as f:
        old = csv.reader(overlap)
        writer = csv.writer(f, lineterminator="\n")
        writer.writerow(next(old))
        for year in range(2006, 2010):
            for month in range(1, 13):
                k = year, month
                rates = [x[k] for x in series]
                for j in (0, 4, 5, 9):
                    rates[j] /= 100
                recession = s["USREC"]
                regime = "expansion"
                if recession[k]:
                    regime = "recession"
                elif any(recession[b.prev(k, i)] for i in range(1, 13)):
                    regime = "recovery"
                writer.writerow([f"{year}-{month:02d}", *(f"{v:.6f}" for v in rates), regime])
        writer.writerows(row for row in old if row[0] <= "2012-12")


if __name__ == "__main__":
    build(b.RAW, b.HERE / "us_2006_2012.csv")
