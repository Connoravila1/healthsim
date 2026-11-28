//! Money and time units.
//!
//! * [`Money`] is an integer number of **cents**; all arithmetic is exact.
//! * [`Month`] counts months since simulation start (month 0 is January of
//!   simulation year 0, including warm-up). [`Year`] and [`AgeMonths`] are
//!   small helpers on top.

use serde::{Deserialize, Serialize};
use std::fmt;
use std::iter::Sum;
use std::ops::{Add, AddAssign, Neg, Sub, SubAssign};

/// Months per year.
pub const MONTHS_PER_YEAR: u32 = 12;

/// An amount of money in whole US cents. Negative values are allowed (debts,
/// refunds, differences).
///
/// The `+`, `-`, `-x` operators and `Sum` **saturate** at `i64::MIN/MAX`
/// instead of panicking or wrapping; use the `checked_*` methods when
/// overflow must be detected. Serialises as a plain integer of cents.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Money(pub i64);

impl Money {
    /// Zero dollars.
    pub const ZERO: Money = Money(0);
    /// Largest representable amount.
    pub const MAX: Money = Money(i64::MAX);
    /// Smallest representable amount.
    pub const MIN: Money = Money(i64::MIN);

    /// From a number of cents.
    #[inline]
    pub const fn from_cents(cents: i64) -> Self {
        Money(cents)
    }
    /// From whole dollars (saturating).
    #[inline]
    pub const fn from_whole_dollars(dollars: i64) -> Self {
        Money(dollars.saturating_mul(100))
    }
    /// From fractional dollars, rounding to the nearest cent (half away from
    /// zero). `NaN` becomes zero; out-of-range values saturate.
    #[inline]
    pub fn from_dollars(dollars: f64) -> Self {
        Money((dollars * 100.0).round() as i64)
    }
    /// The amount in cents.
    #[inline]
    pub const fn cents(self) -> i64 {
        self.0
    }
    /// The amount in dollars as a float (for ratios and reporting only).
    #[inline]
    pub fn dollars(self) -> f64 {
        self.0 as f64 / 100.0
    }
    /// `true` if exactly zero.
    #[inline]
    pub const fn is_zero(self) -> bool {
        self.0 == 0
    }
    /// `true` if below zero.
    #[inline]
    pub const fn is_negative(self) -> bool {
        self.0 < 0
    }
    /// Absolute value (saturating at `MAX` for `MIN`).
    #[inline]
    pub const fn abs(self) -> Money {
        Money(self.0.saturating_abs())
    }
    /// Checked addition.
    #[inline]
    pub const fn checked_add(self, o: Money) -> Option<Money> {
        match self.0.checked_add(o.0) {
            Some(v) => Some(Money(v)),
            None => None,
        }
    }
    /// Checked subtraction.
    #[inline]
    pub const fn checked_sub(self, o: Money) -> Option<Money> {
        match self.0.checked_sub(o.0) {
            Some(v) => Some(Money(v)),
            None => None,
        }
    }
    /// Checked multiplication by an integer count.
    #[inline]
    pub const fn checked_mul(self, k: i64) -> Option<Money> {
        match self.0.checked_mul(k) {
            Some(v) => Some(Money(v)),
            None => None,
        }
    }
    /// Saturating addition.
    #[inline]
    pub const fn saturating_add(self, o: Money) -> Money {
        Money(self.0.saturating_add(o.0))
    }
    /// Saturating subtraction.
    #[inline]
    pub const fn saturating_sub(self, o: Money) -> Money {
        Money(self.0.saturating_sub(o.0))
    }
    /// Saturating multiplication by an integer count.
    #[inline]
    pub const fn saturating_mul(self, k: i64) -> Money {
        Money(self.0.saturating_mul(k))
    }
    /// Multiply by a float factor, rounding to the nearest cent; saturating,
    /// `NaN` gives zero.
    #[inline]
    pub fn mul_f64(self, factor: f64) -> Money {
        Money((self.0 as f64 * factor).round() as i64)
    }
    /// Share of this amount: `self * numerator / denominator` rounded to the
    /// nearest cent using 128-bit intermediates. Zero denominator gives zero.
    pub fn ratio(self, numerator: i64, denominator: i64) -> Money {
        if denominator == 0 {
            return Money::ZERO;
        }
        let n = self.0 as i128 * numerator as i128;
        let d = denominator as i128;
        let q = (2 * n + n.signum() * d.abs() * d.signum()) / (2 * d);
        Money(q.clamp(i64::MIN as i128, i64::MAX as i128) as i64)
    }
    /// Never below zero.
    #[inline]
    pub const fn non_negative(self) -> Money {
        if self.0 < 0 { Money::ZERO } else { self }
    }
    /// The smaller of two amounts.
    #[inline]
    pub fn min(self, o: Money) -> Money {
        Ord::min(self, o)
    }
    /// The larger of two amounts.
    #[inline]
    pub fn max(self, o: Money) -> Money {
        Ord::max(self, o)
    }
    /// Split off up to `limit` of this amount: returns `(taken, remainder)`
    /// with `taken = clamp(self, 0, limit)`. Handy for deductible/OOP-max logic.
    #[inline]
    pub fn take_up_to(self, limit: Money) -> (Money, Money) {
        let taken = self.non_negative().min(limit.non_negative());
        (taken, self.saturating_sub(taken))
    }
}

impl Add for Money {
    type Output = Money;
    #[inline]
    fn add(self, o: Money) -> Money {
        self.saturating_add(o)
    }
}
impl Sub for Money {
    type Output = Money;
    #[inline]
    fn sub(self, o: Money) -> Money {
        self.saturating_sub(o)
    }
}
impl Neg for Money {
    type Output = Money;
    #[inline]
    fn neg(self) -> Money {
        Money(self.0.saturating_neg())
    }
}
impl AddAssign for Money {
    #[inline]
    fn add_assign(&mut self, o: Money) {
        *self = *self + o;
    }
}
impl SubAssign for Money {
    #[inline]
    fn sub_assign(&mut self, o: Money) {
        *self = *self - o;
    }
}
impl Sum for Money {
    fn sum<I: Iterator<Item = Money>>(iter: I) -> Money {
        iter.fold(Money::ZERO, |a, b| a + b)
    }
}
impl<'a> Sum<&'a Money> for Money {
    fn sum<I: Iterator<Item = &'a Money>>(iter: I) -> Money {
        iter.fold(Money::ZERO, |a, b| a + *b)
    }
}

impl fmt::Display for Money {
    /// `$1,234.56`, or `-$1,234.56` for negative amounts.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let abs = self.0.unsigned_abs();
        let (dollars, cents) = (abs / 100, abs % 100);
        let digits = dollars.to_string();
        let mut grouped = String::with_capacity(digits.len() + digits.len() / 3);
        for (i, c) in digits.chars().enumerate() {
            if i > 0 && (digits.len() - i) % 3 == 0 {
                grouped.push(',');
            }
            grouped.push(c);
        }
        let sign = if self.0 < 0 { "-" } else { "" };
        write!(f, "{sign}${grouped}.{cents:02}")
    }
}

/// Simulation time: months since the start of the simulation (month 0 =
/// January of year 0; the warm-up period is part of the timeline).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Month(pub u32);

impl Month {
    /// Month 0.
    pub const ZERO: Month = Month(0);

    /// First month of year `year`.
    #[inline]
    pub const fn from_years(year: u32) -> Month {
        Month(year * MONTHS_PER_YEAR)
    }
    /// Raw month count.
    #[inline]
    pub const fn index(self) -> u32 {
        self.0
    }
    /// Zero-based simulation year containing this month.
    #[inline]
    pub const fn year(self) -> Year {
        Year(self.0 / MONTHS_PER_YEAR)
    }
    /// 0..=11, the position within the year (0 = January).
    #[inline]
    pub const fn month_of_year(self) -> u32 {
        self.0 % MONTHS_PER_YEAR
    }
    /// `true` for month 0 of a year.
    #[inline]
    pub const fn is_year_start(self) -> bool {
        self.0.is_multiple_of(MONTHS_PER_YEAR)
    }
    /// Months elapsed from `earlier` to `self` (zero if `earlier` is later).
    #[inline]
    pub const fn since(self, earlier: Month) -> u32 {
        self.0.saturating_sub(earlier.0)
    }
    /// The next month.
    #[inline]
    pub const fn next(self) -> Month {
        Month(self.0 + 1)
    }
}

impl Add<u32> for Month {
    type Output = Month;
    #[inline]
    fn add(self, rhs: u32) -> Month {
        Month(self.0.saturating_add(rhs))
    }
}
impl AddAssign<u32> for Month {
    #[inline]
    fn add_assign(&mut self, rhs: u32) {
        self.0 = self.0.saturating_add(rhs);
    }
}
impl fmt::Display for Month {
    /// `y3m05` = simulation year 3, May (months are shown 1-based).
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "y{}m{:02}", self.year().0, self.month_of_year() + 1)
    }
}

/// A whole simulation year (zero-based; includes warm-up years).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Year(pub u32);

impl Year {
    /// First month of this year.
    #[inline]
    pub const fn first_month(self) -> Month {
        Month(self.0 * MONTHS_PER_YEAR)
    }
    /// The twelve months of this year.
    pub fn months(self) -> impl Iterator<Item = Month> {
        (0..MONTHS_PER_YEAR).map(move |m| Month(self.0 * MONTHS_PER_YEAR + m))
    }
}
impl fmt::Display for Year {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "y{}", self.0)
    }
}

/// An age in months. Ages are stored as months so that infants and
/// month-resolution eligibility rules (65th birthday, 26th birthday) are exact.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct AgeMonths(pub u32);

impl AgeMonths {
    /// From whole years.
    #[inline]
    pub const fn from_years(years: u32) -> AgeMonths {
        AgeMonths(years * MONTHS_PER_YEAR)
    }
    /// Completed years (floor).
    #[inline]
    pub const fn years(self) -> u32 {
        self.0 / MONTHS_PER_YEAR
    }
    /// Age in years as a float (months / 12).
    #[inline]
    pub fn years_f32(self) -> f32 {
        self.0 as f32 / MONTHS_PER_YEAR as f32
    }
    /// Raw months.
    #[inline]
    pub const fn months(self) -> u32 {
        self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn money_display() {
        assert_eq!(Money::from_cents(123456).to_string(), "$1,234.56");
        assert_eq!(Money::from_cents(-5).to_string(), "-$0.05");
        assert_eq!(Money::ZERO.to_string(), "$0.00");
        assert_eq!(Money::from_whole_dollars(1_000_000).to_string(), "$1,000,000.00");
        assert_eq!(Money::from_cents(99_999).to_string(), "$999.99");
        assert!(Money::MIN.to_string().starts_with("-$"));
    }

    #[test]
    fn money_rounding_from_dollars() {
        assert_eq!(Money::from_dollars(12.34), Money(1234));
        assert_eq!(Money::from_dollars(12.346), Money(1235));
        assert_eq!(Money::from_dollars(-12.346), Money(-1235));
        assert_eq!(Money::from_dollars(0.004), Money::ZERO);
        assert_eq!(Money::from_dollars(f64::NAN), Money::ZERO);
        assert_eq!(Money::from_dollars(1e30), Money::MAX);
        assert!((Money::from_dollars(19.99).dollars() - 19.99).abs() < 1e-9);
    }

    #[test]
    fn money_checked_and_saturating() {
        assert_eq!(Money::MAX.checked_add(Money(1)), None);
        assert_eq!(Money::MIN.checked_sub(Money(1)), None);
        assert_eq!(Money(5).checked_mul(i64::MAX), None);
        assert_eq!(Money(2).checked_add(Money(3)), Some(Money(5)));
        assert_eq!(Money::MAX + Money(1), Money::MAX);
        assert_eq!(Money::MIN - Money(1), Money::MIN);
        assert_eq!(-Money::MIN, Money::MAX);
        assert_eq!(Money::MAX.saturating_mul(2), Money::MAX);
        assert_eq!(Money::MIN.abs(), Money::MAX);
        let total: Money = [Money(1), Money(2), Money(3)].iter().sum();
        assert_eq!(total, Money(6));
        let mut m = Money(10);
        m += Money(5);
        m -= Money(20);
        assert_eq!(m, Money(-5));
        assert_eq!(m.non_negative(), Money::ZERO);
    }

    #[test]
    fn money_ratio_and_take() {
        assert_eq!(Money(1000).ratio(1, 3), Money(333));
        assert_eq!(Money(1000).ratio(2, 3), Money(667));
        assert_eq!(Money(-1000).ratio(1, 3), Money(-333));
        assert_eq!(Money(1000).ratio(1, 0), Money::ZERO);
        assert_eq!(Money(1000).mul_f64(0.25), Money(250));
        let (taken, rest) = Money(5000).take_up_to(Money(2000));
        assert_eq!((taken, rest), (Money(2000), Money(3000)));
        let (taken, rest) = Money(500).take_up_to(Money(2000));
        assert_eq!((taken, rest), (Money(500), Money::ZERO));
    }

    #[test]
    fn money_serde_is_plain_cents() {
        assert_eq!(serde_json::to_string(&Money(4200)).unwrap(), "4200");
        assert_eq!(serde_json::from_str::<Money>("-7").unwrap(), Money(-7));
    }

    #[test]
    fn month_arithmetic() {
        let m = Month::from_years(3) + 5;
        assert_eq!(m.year(), Year(3));
        assert_eq!(m.month_of_year(), 5);
        assert!(!m.is_year_start());
        assert!(Month(24).is_year_start());
        assert_eq!(m.since(Month(0)), 41);
        assert_eq!(Month(3).since(Month(10)), 0);
        assert_eq!(m.to_string(), "y3m06");
        assert_eq!(Year(2).months().count(), 12);
        assert_eq!(Year(2).first_month(), Month(24));
    }

    #[test]
    fn age_months() {
        let a = AgeMonths::from_years(65);
        assert_eq!(a.years(), 65);
        assert_eq!(AgeMonths(65 * 12 - 1).years(), 64);
        assert!((AgeMonths(18).years_f32() - 1.5).abs() < 1e-6);
    }
}
