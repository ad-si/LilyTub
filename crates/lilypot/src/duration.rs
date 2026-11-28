//! Musical durations (lily/duration.cc).

use std::cmp::Ordering;
use std::fmt;

use lilypot_scheme::{Object, R, Value, error, number, prim};

use crate::moment::Moment;
use crate::rational::Rational;
use crate::scm::{assert_smob, assert_type, from_rational, is_integer, is_rational, to_i32, to_i64, to_rational};
use crate::smob_predicate;

/// `floor(log2(d))` for positive `d`.
pub fn intlog2(d: i64) -> i32 {
    debug_assert!(d > 0);
    63 - (d.max(1) as u64).leading_zeros() as i32
}

fn shift_left(value: i64, amount: i32) -> i64 {
    if amount >= 0 { value.wrapping_shl(amount as u32) } else { value >> (-amount) }
}

/// A note length: `2^-durlog` whole notes, lengthened by dots and scaled
/// by a factor.
#[derive(Clone, Copy, Debug)]
pub struct Duration {
    durlog: i32,
    dots: i32,
    factor: Rational,
}

impl Duration {
    pub fn new(durlog: i32, dots: i32) -> Duration {
        Duration { durlog, dots, factor: Rational::from(1) }
    }

    /// The duration lasting `r` whole notes.  With `scale`, any remainder
    /// that dots cannot express goes into the factor.
    pub fn from_rational(r: Rational, scale: bool) -> Duration {
        let (mut factor, r) = if r.is_negative() { (Rational::from(-1), -r) } else { (Rational::from(1), r) };
        if !r.is_finite() || r.is_zero() {
            factor *= r;
            return Duration { durlog: 0, dots: 0, factor };
        }
        // Find the integer k with 2q/p > 2^k >= q/p.
        let mut p = r.numerator();
        let mut q = r.denominator();
        let mut k = intlog2(q) - intlog2(p);
        if shift_left(p, k) < q {
            k += 1;
        }
        debug_assert!(shift_left(p, k) >= q && shift_left(p, k - 1) < q);
        // Writing p/q in binary, the position of the first one bit is the
        // duration log and the run of ones after it the number of dots.
        if k >= 0 {
            p <<= k;
        } else {
            q <<= -k;
        }
        p -= q;
        let mut dots = 0;
        loop {
            p *= 2;
            if p < q {
                break;
            }
            p -= q;
            dots += 1;
        }
        // Durations only go up to 64th notes.
        let mut d = if k > 6 { Duration { durlog: 6, dots: 0, factor } } else { Duration { durlog: k, dots, factor } };
        if scale || k > 6 {
            d.factor = r / d.unscaled_length() * factor;
        }
        d
    }

    fn unscaled_length(&self) -> Rational {
        let mut mom = Rational::from(1i64 << self.durlog.unsigned_abs());
        if self.durlog > 0 {
            mom = Rational::from(1) / mom;
        }
        let mut delta = mom;
        for _ in 0..self.dots {
            delta /= Rational::from(2);
            mom += delta;
        }
        mom
    }

    /// Length in whole notes.
    pub fn length(&self) -> Rational {
        self.unscaled_length() * self.factor
    }

    pub fn compressed(&self, m: Rational) -> Duration {
        Duration { factor: self.factor * m, ..*self }
    }

    pub fn factor(&self) -> Rational {
        self.factor
    }

    pub fn duration_log(&self) -> i32 {
        self.durlog
    }

    pub fn dot_count(&self) -> i32 {
        self.dots
    }

    pub fn compare(&self, other: &Duration) -> Ordering {
        self.length().compare(other.length())
    }

    /// Wraps a copy as a Scheme object (`smobbed_copy`).
    pub fn to_value(self) -> Value {
        Value::foreign(self)
    }
}

impl Default for Duration {
    fn default() -> Duration {
        Duration::new(0, 0)
    }
}

impl PartialEq for Duration {
    fn eq(&self, other: &Duration) -> bool {
        self.dots == other.dots && self.durlog == other.durlog && self.factor == other.factor
    }
}

impl fmt::Display for Duration {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.durlog < 0 {
            write!(f, "log = {}", self.durlog)?;
        } else {
            write!(f, "{}", 1i64 << self.durlog)?;
        }
        for _ in 0..self.dots.max(0) {
            write!(f, ".")?;
        }
        if self.factor != Rational::from(1) {
            write!(f, "*{}", self.factor)?;
        }
        Ok(())
    }
}

impl Object for Duration {
    fn type_name(&self) -> &'static str {
        "Duration"
    }
    fn print(&self, out: &mut String, _write: bool) {
        out.push_str(&format!("#<Duration {self} >"));
    }
    fn equal(&self, other: Value) -> bool {
        other.downcast::<Duration>().is_some_and(|d| d == self)
    }
}

fn duration_arg(subr: &str, pos: usize, v: Value) -> R<Duration> {
    assert_smob::<Duration>(subr, pos, v, "Duration").copied()
}

fn optional(a: &[Value], i: usize) -> Option<Value> {
    a.get(i).copied().filter(|v| !v.is_undefined())
}

pub(crate) fn init() {
    smob_predicate!("ly:duration?", Duration);
    prim!("ly:duration::less?", 2, 0, false, |a| {
        let x = duration_arg("ly:duration::less?", 1, a[0])?;
        let y = duration_arg("ly:duration::less?", 2, a[1])?;
        Ok(Value::bool(x.compare(&y) == Ordering::Less))
    });
    prim!("ly:duration<?", 2, 0, false, |a| {
        let x = duration_arg("ly_duration_less_p", 1, a[0])?;
        let y = duration_arg("ly_duration_less_p", 2, a[1])?;
        Ok(Value::bool(x.compare(&y) == Ordering::Less))
    });
    prim!("ly:make-duration", 1, 3, false, |a| {
        const SUBR: &str = "ly_make_duration";
        assert_type(is_integer(a[0]), SUBR, 1, a[0], "integer")?;
        let mut dots = 0;
        if let Some(d) = optional(a, 1) {
            assert_type(is_integer(d), SUBR, 2, d, "integer")?;
            dots = to_i32(d);
        }
        let num = optional(a, 2);
        if let Some(n) = num {
            assert_type(is_rational(n), SUBR, 3, n, "rational")?;
        }
        let den = optional(a, 3);
        if let Some(d) = den {
            assert_type(is_integer(d), SUBR, 4, d, "integer")?;
        }
        let mut p = Duration::new(to_i32(a[0]), dots);
        if num.is_some() || den.is_some() {
            let quotient = number::div(num.unwrap_or(Value::fixnum(1)), den.unwrap_or(Value::fixnum(1)))?;
            p = p.compressed(to_rational(quotient));
        }
        Ok(p.to_value())
    });
    prim!("ly:number->duration", 1, 0, false, |a| {
        assert_type(is_rational(a[0]), "ly_number_2_duration", 1, a[0], "rational")?;
        Ok(Duration::from_rational(to_rational(a[0]), true).to_value())
    });
    prim!("ly:duration-log", 1, 0, false, |a| Ok(Value::int(duration_arg("ly_duration_log", 1, a[0])?.duration_log() as i64)));
    prim!("ly:duration-dot-count", 1, 0, false, |a| { Ok(Value::int(duration_arg("ly_duration_dot_count", 1, a[0])?.dot_count() as i64)) });
    prim!("ly:intlog2", 1, 0, false, |a| {
        assert_type(number::is_number(a[0]), "ly_intlog2", 1, a[0], "number")?;
        let d = to_i64(a[0]);
        if d <= 0 {
            return error::misc("ly:intlog2", &format!("intlog2 with negative argument: {d}"), &[]);
        }
        Ok(Value::int(intlog2(d) as i64))
    });
    prim!("ly:duration->moment", 1, 0, false, |a| {
        Ok(Moment::from_main(duration_arg("ly_duration_2_moment", 1, a[0])?.length()).to_value())
    });
    prim!("ly:duration->number", 1, 0, false, |a| Ok(from_rational(duration_arg("ly_duration_2_number", 1, a[0])?.length())));
    prim!("ly:duration->string", 1, 0, false, |a| Ok(Value::string(duration_arg("ly_duration_2_string", 1, a[0])?.to_string())));
    prim!("ly:duration-factor", 1, 0, false, |a| {
        let factor = duration_arg("ly_duration_factor", 1, a[0])?.factor();
        Ok(Value::cons(Value::int(factor.numerator()), Value::int(factor.denominator())))
    });
    prim!("ly:duration-scale", 1, 0, false, |a| Ok(from_rational(duration_arg("ly_duration_scale", 1, a[0])?.factor())));
    prim!("ly:duration-compress", 2, 0, false, |a| {
        let d = duration_arg("ly_duration_compress", 1, a[0])?;
        assert_type(is_rational(a[1]), "ly_duration_compress", 2, a[1], "rational")?;
        Ok(d.compressed(to_rational(a[1])).to_value())
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(n: i64, d: i64) -> Rational {
        Rational::new(n, d)
    }

    #[test]
    fn lengths() {
        assert_eq!(Duration::new(2, 0).length(), r(1, 4));
        assert_eq!(Duration::new(2, 1).length(), r(3, 8));
        assert_eq!(Duration::new(0, 2).length(), r(7, 4));
        assert_eq!(Duration::new(-1, 0).length(), r(2, 1));
        assert_eq!(Duration::new(3, 0).compressed(r(2, 3)).length(), r(1, 12));
    }

    #[test]
    fn from_rational() {
        let d = Duration::from_rational(r(3, 8), true);
        assert_eq!((d.duration_log(), d.dot_count(), d.factor()), (2, 1, r(1, 1)));
        let d = Duration::from_rational(r(1, 12), true);
        assert_eq!((d.duration_log(), d.dot_count(), d.factor()), (4, 0, r(4, 3)));
        assert_eq!(d.length(), r(1, 12));
        let d = Duration::from_rational(r(2, 1), true);
        assert_eq!((d.duration_log(), d.dot_count()), (-1, 0));
        let d = Duration::from_rational(r(1, 256), true);
        assert_eq!((d.duration_log(), d.dot_count(), d.length()), (6, 0, r(1, 256)));
        let d = Duration::from_rational(r(5, 16), false);
        assert_eq!((d.duration_log(), d.dot_count(), d.factor()), (2, 0, r(1, 1)));
    }

    #[test]
    fn printing() {
        assert_eq!(Duration::new(2, 1).to_string(), "4.");
        assert_eq!(Duration::new(3, 0).compressed(r(2, 3)).to_string(), "8*2/3");
        assert_eq!(Duration::new(-1, 0).to_string(), "log = -1");
    }
}
