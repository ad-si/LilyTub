//! Rational numbers with infinities and not-a-number.
//!
//! A port of LilyPond's `Rational` (flower/rational.cc), including its
//! 64-bit wrap-around behaviour, so that timing arithmetic matches upstream
//! exactly.

use std::cmp::Ordering;
use std::fmt;
use std::ops::{Add, AddAssign, Div, DivAssign, Mul, MulAssign, Neg, Rem, Sub, SubAssign};

fn gcd(mut a: u64, mut b: u64) -> u64 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

fn lcm(a: u64, b: u64) -> u64 {
    if a == 0 || b == 0 { 0 } else { (a / gcd(a, b)).wrapping_mul(b) }
}

#[derive(Clone, Copy, Debug)]
pub struct Rational {
    /// -2 and 2 are the infinities, -1 and 1 finite signs, 0 is zero.
    sign: i32,
    num: u64,
    den: u64,
}

impl Rational {
    pub const ZERO: Rational = Rational { sign: 0, num: 1, den: 1 };
    pub const INFINITY: Rational = Rational { sign: 2, num: 1, den: 1 };
    pub const NAN: Rational = Rational { sign: 1, num: 0, den: 0 };

    /// `n / d`.  A zero denominator gives an infinity with the sign of `n`,
    /// or not-a-number for `0 / 0`.
    pub fn new(n: i64, d: i64) -> Rational {
        let mut r = Rational { sign: (n.signum() as i32) * if d < 0 { -1 } else { 1 }, num: n.unsigned_abs(), den: d.unsigned_abs() };
        r.normalize();
        r
    }

    pub fn from_int(n: i64) -> Rational {
        Rational { sign: n.signum() as i32, num: n.unsigned_abs(), den: 1 }
    }

    /// Approximates a float the way upstream does (20 bits of mantissa).
    pub fn from_f64(x: f64) -> Rational {
        if x == 0.0 {
            return Rational::ZERO;
        }
        if x.is_infinite() {
            return if x < 0.0 { -Rational::INFINITY } else { Rational::INFINITY };
        }
        if x.is_nan() {
            return Rational::NAN;
        }
        let sign = if x < 0.0 { -1 } else { 1 };
        let (mantissa, expt) = frexp(x.abs());
        const FACT: u64 = 1 << 20;
        let mut r = Rational { sign, num: (mantissa * FACT as f64) as u64, den: FACT };
        r.normalize();
        if expt < 0 {
            r.den = r.den.wrapping_shl((-expt) as u32);
        } else {
            r.num = r.num.wrapping_shl(expt as u32);
        }
        r.normalize();
        r
    }

    fn normalize(&mut self) {
        if self.den != 0 {
            if self.sign == 0 {
                self.den = 1;
                self.num = 0;
            } else if self.num == 0 {
                self.sign = 0;
                self.den = 1;
            } else {
                let g = gcd(self.num, self.den);
                self.num /= g;
                self.den /= g;
            }
        } else if self.num != 0 {
            *self = if self.sign < 0 { -Rational::INFINITY } else { Rational::INFINITY };
        } else if self.sign == 0 {
            // NaN must not keep sign 0.
            self.sign = 1;
        }
    }

    pub fn numerator(self) -> i64 {
        (self.sign as i64).wrapping_mul(self.num as i64)
    }

    pub fn denominator(self) -> i64 {
        self.den as i64
    }

    pub fn is_zero(self) -> bool {
        self.sign == 0
    }

    /// False for infinities and not-a-number.
    pub fn is_finite(self) -> bool {
        self.den != 0 && !self.is_infinite()
    }

    pub fn is_infinite(self) -> bool {
        self.sign / 2 != 0
    }

    pub fn is_nan(self) -> bool {
        self.den == 0
    }

    pub fn is_negative(self) -> bool {
        self.sign < 0
    }

    pub fn to_f64(self) -> f64 {
        match self.sign {
            -2 => f64::NEG_INFINITY,
            2 => f64::INFINITY,
            s => s as f64 * self.num as f64 / self.den as f64,
        }
    }

    /// Integer part; not valid for infinities.
    pub fn trunc_int(self) -> i64 {
        ((self.num / self.den) as i64).wrapping_mul(self.sign as i64)
    }

    pub fn trunc_rat(self) -> Rational {
        if !self.is_finite() {
            return self;
        }
        Rational::new(((self.num - self.num % self.den) as i64).wrapping_mul(self.sign as i64), self.den as i64)
    }

    pub fn div_rat(self, div: Rational) -> Rational {
        (self / div).trunc_rat()
    }

    pub fn mod_rat(self, div: Rational) -> Rational {
        if div.is_infinite() {
            return self;
        }
        (self / div - self.div_rat(div)) * div
    }

    pub fn abs(self) -> Rational {
        if self.is_negative() { -self } else { self }
    }

    /// Three-way comparison as upstream defines it (NaN is not special).
    pub fn compare(self, other: Rational) -> Ordering {
        if self.sign != other.sign {
            return self.sign.cmp(&other.sign);
        }
        if self.is_infinite() || self.sign == 0 {
            return Ordering::Equal;
        }
        let left = self.num.wrapping_mul(other.den);
        let right = other.num.wrapping_mul(self.den);
        match left.cmp(&right) {
            Ordering::Equal => Ordering::Equal,
            ord if self.sign > 0 => ord,
            ord => ord.reverse(),
        }
    }
}

/// Splits a positive float into a mantissa in `[0.5, 1)` and an exponent.
fn frexp(x: f64) -> (f64, i32) {
    let bits = x.to_bits();
    let exp = ((bits >> 52) & 0x7ff) as i32;
    if exp == 0 {
        // Subnormal: scale up first.
        let (m, e) = frexp(x * (1u64 << 54) as f64);
        return (m, e - 54);
    }
    let mantissa = f64::from_bits((bits & !(0x7ff << 52)) | (1022 << 52));
    (mantissa, exp - 1022)
}

/// The remainder in `[0, |divisor|)`; NaN for a non-finite divisor.
pub fn euclidean_remainder(dividend: Rational, divisor: Rational) -> Rational {
    if !divisor.is_finite() {
        return Rational::NAN;
    }
    let divisor = divisor.abs();
    let remainder = dividend.mod_rat(divisor);
    if remainder < Rational::ZERO { remainder + divisor } else { remainder }
}

impl Default for Rational {
    fn default() -> Rational {
        Rational::ZERO
    }
}

impl From<i64> for Rational {
    fn from(n: i64) -> Rational {
        Rational::from_int(n)
    }
}

impl From<i32> for Rational {
    fn from(n: i32) -> Rational {
        Rational::from_int(n as i64)
    }
}

impl PartialEq for Rational {
    fn eq(&self, other: &Rational) -> bool {
        self.compare(*other) == Ordering::Equal
    }
}

impl PartialOrd for Rational {
    fn partial_cmp(&self, other: &Rational) -> Option<Ordering> {
        Some(self.compare(*other))
    }
}

impl Neg for Rational {
    type Output = Rational;
    fn neg(self) -> Rational {
        Rational { sign: -self.sign, ..self }
    }
}

impl AddAssign for Rational {
    fn add_assign(&mut self, r: Rational) {
        if self.is_nan() {
        } else if r.is_nan() {
            *self = r;
        } else if r.sign == 0 {
        } else if self.sign == 0 {
            *self = r;
        } else if self.is_infinite() {
            if self.sign == -r.sign {
                *self = Rational::NAN;
            }
        } else if r.is_infinite() {
            *self = r;
        } else {
            let l = lcm(r.den, self.den);
            let a = (self.sign as i64).wrapping_mul(self.num as i64).wrapping_mul((l / self.den) as i64);
            let b = (r.sign as i64).wrapping_mul(r.num as i64).wrapping_mul((l / r.den) as i64);
            let n = a.wrapping_add(b);
            let d = l as i64;
            self.sign = (n.signum() * d.signum()) as i32;
            self.num = n.unsigned_abs();
            self.den = d.unsigned_abs();
            self.normalize();
        }
    }
}

impl SubAssign for Rational {
    fn sub_assign(&mut self, r: Rational) {
        *self += -r;
    }
}

impl MulAssign for Rational {
    fn mul_assign(&mut self, r: Rational) {
        self.sign *= r.sign.signum();
        if r.is_infinite() {
            self.sign = self.sign.signum() * 2;
            return;
        }
        self.num = self.num.wrapping_mul(r.num);
        self.den = self.den.wrapping_mul(r.den);
        self.normalize();
    }
}

impl DivAssign for Rational {
    fn div_assign(&mut self, r: Rational) {
        let mut r = r;
        if r.is_infinite() {
            r = Rational::ZERO;
        } else {
            std::mem::swap(&mut r.num, &mut r.den);
            if r.den == 0 && r.sign == 0 {
                // NaN must not have sign 0.
                r.sign = 1;
            }
        }
        *self *= r;
    }
}

macro_rules! binary_op {
    ($trait:ident, $method:ident, $assign:ident) => {
        impl $trait for Rational {
            type Output = Rational;
            fn $method(mut self, r: Rational) -> Rational {
                self.$assign(r);
                self
            }
        }
    };
}
binary_op!(Add, add, add_assign);
binary_op!(Sub, sub, sub_assign);
binary_op!(Mul, mul, mul_assign);
binary_op!(Div, div, div_assign);

impl Rem for Rational {
    type Output = Rational;
    fn rem(self, r: Rational) -> Rational {
        self.mod_rat(r)
    }
}

impl fmt::Display for Rational {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.is_infinite() {
            return write!(f, "{}infinity", if self.sign > 0 { "" } else { "-" });
        }
        if self.is_nan() {
            return write!(f, "{}nan", if self.sign > 0 { "" } else { "-" });
        }
        write!(f, "{}", self.numerator())?;
        if self.denominator() != 1 && self.numerator() != 0 {
            write!(f, "/{}", self.denominator())?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(n: i64, d: i64) -> Rational {
        Rational::new(n, d)
    }

    #[test]
    fn arithmetic() {
        assert_eq!(r(1, 4) + r(1, 4), r(1, 2));
        assert_eq!(r(1, 2) - r(1, 3), r(1, 6));
        assert_eq!(r(2, 3) * r(3, 4), r(1, 2));
        assert_eq!(r(1, 2) / r(1, 4), Rational::from(2));
        assert_eq!((-r(3, 6)).to_string(), "-1/2");
        assert_eq!(r(6, 3).to_string(), "2");
        assert!(r(0, 0).is_nan());
        assert_eq!(Rational::ZERO.to_string(), "0");
    }

    #[test]
    fn infinities() {
        assert!(Rational::INFINITY > r(1_000_000, 1));
        assert!(-Rational::INFINITY < r(-1_000_000, 1));
        assert!((Rational::INFINITY - Rational::INFINITY).is_nan());
        assert_eq!(Rational::INFINITY + r(1, 2), Rational::INFINITY);
        assert_eq!(r(5, 0), Rational::INFINITY);
        assert_eq!(r(-5, 0), -Rational::INFINITY);
        assert_eq!(Rational::INFINITY.to_string(), "infinity");
        assert_eq!((r(1, 2) / Rational::INFINITY), Rational::ZERO);
    }

    #[test]
    fn truncation_and_remainder() {
        assert_eq!(r(7, 2).trunc_int(), 3);
        assert_eq!(r(-7, 2).trunc_int(), -3);
        assert_eq!(r(7, 2).mod_rat(r(1, 1)), r(1, 2));
        assert_eq!(r(-7, 2).mod_rat(r(1, 1)), r(-1, 2));
        assert_eq!(euclidean_remainder(r(-7, 2), r(1, 1)), r(1, 2));
        assert_eq!(euclidean_remainder(r(5, 4), r(3, 4)), r(1, 2));
        assert!(euclidean_remainder(r(1, 1), Rational::INFINITY).is_nan());
    }

    #[test]
    fn from_float() {
        assert_eq!(Rational::from_f64(0.5), r(1, 2));
        assert_eq!(Rational::from_f64(-0.75), r(-3, 4));
        assert_eq!(Rational::from_f64(3.0), r(3, 1));
        assert_eq!(Rational::from_f64(f64::INFINITY), Rational::INFINITY);
        assert_eq!(r(1, 3).to_f64(), 1.0 / 3.0);
    }
}
