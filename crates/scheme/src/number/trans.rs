//! Square roots, powers, exponentials, logarithms and trigonometric
//! functions, as libguile computes them for every numeric type.

use std::f64::consts::{LN_2, LOG10_E, PI};

use num_bigint::BigInt;
use num_integer::Integer;
use num_rational::BigRational;
use num_traits::{Signed, ToPrimitive, Zero};

use super::{
    Num, add, bad_arg, big_frexp, complex, div, exact_to_inexact, inexact_to_exact, invert, is_exact, is_integer, is_number, is_real,
    is_zero, libm, mul, ratio_to_f64, sub, to_bigint, to_f64,
};
use crate::error::{self, R};
use crate::value::{V, Value};

fn real(f: f64) -> Value {
    Value::real(f)
}

fn is_exact_zero(z: Value) -> bool {
    z.as_fixnum() == Some(0)
}

/// `n / d` for exact integers, correctly rounded.
fn divide_to_f64(n: BigInt, d: BigInt) -> f64 {
    ratio_to_f64(&BigRational::new(n, d))
}

/// Guile's `integer-length`.
fn integer_length(n: &BigInt) -> i64 {
    if n.is_negative() { (-n - 1u32).bits() as i64 } else { n.bits() as i64 }
}

fn perfect_sqrt(n: &BigInt) -> Option<BigInt> {
    if n.is_negative() {
        return None;
    }
    let s = n.sqrt();
    if &(&s * &s) == n { Some(s) } else { None }
}

// ---- square root, powers ------------------------------------------------------

pub fn sqrt(z: Value) -> R {
    match z.view() {
        V::Complex(c) => {
            let (re, im) = libm::csqrt(c.re, c.im);
            return Ok(complex(re, im));
        }
        V::Int(x) if (0..=super::GUILE_FIXNUM_MAX).contains(&x) => {
            if x < 1 << 52 {
                let root = (x as f64).sqrt();
                return Ok(if root == root.floor() { Value::int(root as i64) } else { real(root) });
            }
            if let Some(s) = perfect_sqrt(&BigInt::from(x)) {
                return Ok(super::big_value(s));
            }
        }
        _ if super::guile_fixnum(z).is_none() && super::is_exact_integer(z) => {
            let b = &to_bigint(z).expect("integer");
            if let Some(s) = perfect_sqrt(b) {
                return Ok(super::big_value(s));
            }
            let (mut signif, mut expon) = big_frexp(b);
            if expon & 1 == 1 {
                signif *= 2.0;
                expon -= 1;
            }
            return Ok(if signif < 0.0 {
                complex(0.0, libm::ldexp((-signif).sqrt(), expon / 2))
            } else {
                real(libm::ldexp(signif.sqrt(), expon / 2))
            });
        }
        V::Ratio(r) => {
            let (mut n, mut d) = (r.numer().clone(), r.denom().clone());
            if let (Some(sn), Some(sd)) = (perfect_sqrt(&n), perfect_sqrt(&d)) {
                return Ok(Num::Rat(BigRational::new(sn, sd)).into_value());
            }
            let mut xx = divide_to_f64(n.clone(), d.clone());
            let mut shift = 0;
            if xx.abs() > f64::MAX || xx.abs() < f64::MIN_POSITIVE {
                shift = (integer_length(&n) - integer_length(&d)) / 2;
                if shift > 0 {
                    d <<= 2 * shift as u64;
                } else {
                    n <<= (-2 * shift) as u64;
                }
                xx = divide_to_f64(n, d);
            }
            return Ok(if xx < 0.0 { complex(0.0, libm::ldexp((-xx).sqrt(), shift)) } else { real(libm::ldexp(xx.sqrt(), shift)) });
        }
        _ if !is_number(z) => return bad_arg("sqrt", z),
        _ => {}
    }
    let xx = to_f64(z).expect("real");
    Ok(if xx < 0.0 { complex(0.0, (-xx).sqrt()) } else { real(xx.sqrt()) })
}

/// `integer-expt`: `n` raised to the exact integer `k`, by repeated
/// squaring with the generic multiplication unless `n` is exact.
pub fn integer_expt(n: Value, k: Value) -> R {
    let Some(mut e) = to_bigint(k) else {
        return error::wrong_type("integer-expt", 2, k);
    };
    let mut n = n;
    if e.is_negative() {
        if is_number(n) && is_zero(n) {
            return Ok(real(f64::NAN));
        }
        e = -e;
        n = invert(n)?;
    }
    if super::is_exact_integer(n) {
        let b = to_bigint(n).expect("integer");
        if super::guile_fixnum(k).is_none() {
            // A bignum exponent.
            return match n.as_fixnum() {
                Some(0 | 1) => Ok(n),
                Some(-1) => Ok(if e.is_odd() { n } else { Value::fixnum(1) }),
                _ => error::numerical_overflow("integer-expt"),
            };
        }
        let e = e.to_u64().expect("fixnum");
        // libguile computes any power GMP can; we give up on results of more than
        // 2^26 bits, which would take too long.
        if b.bits().saturating_mul(e) >= 1 << 26 && !matches!(n.as_fixnum(), Some(-1..=1)) {
            return error::numerical_overflow("integer-expt");
        }
        return Ok(super::big_value(num_traits::pow::pow(b, e as usize)));
    }
    if e.is_zero() {
        return Ok(Value::fixnum(1));
    }
    if let V::Ratio(r) = n.view() {
        let k = super::big_value(e);
        let (num, den) = (integer_expt(super::big_value(r.numer().clone()), k)?, integer_expt(super::big_value(r.denom().clone()), k)?);
        return div(num, den);
    }
    let mut acc = Value::fixnum(1);
    loop {
        if e.is_zero() {
            return Ok(acc);
        }
        if e == 1u32.into() {
            return mul(acc, n);
        }
        if e.is_odd() {
            acc = mul(acc, n)?;
        }
        n = mul(n, n)?;
        e >>= 1;
    }
}

pub fn expt(x: Value, y: Value) -> R {
    if is_integer(y) {
        if is_exact(y) {
            return integer_expt(x, y);
        }
        return exact_to_inexact(integer_expt(exact_to_inexact(x)?, inexact_to_exact(y)?)?);
    }
    if is_real(x) && is_real(y) {
        let (a, b) = (to_f64(x).expect("real"), to_f64(y).expect("real"));
        if a >= 0.0 {
            return Ok(real(a.powf(b)));
        }
    }
    if is_number(x) && is_number(y) {
        return exp(mul(log(x)?, y)?);
    }
    if is_number(x) { error::wrong_type("expt", 2, y) } else { error::wrong_type("expt", 1, x) }
}

// ---- exponentials and logarithms ----------------------------------------------

pub fn exp(z: Value) -> R {
    match z.view() {
        V::Complex(c) => {
            let (re, im) = libm::cexp(c.re, c.im);
            Ok(complex(re, im))
        }
        _ => match to_f64(z) {
            Some(x) => Ok(real(x.exp())),
            None => bad_arg("exp", z),
        },
    }
}

/// `log(x * 2^shift)`, complex for negative `x`.
fn log_of_shifted_double(x: f64, shift: i64) -> Value {
    let ans = (shift as f64).mul_add(LN_2, x.abs().ln());
    if x.is_sign_negative() && !x.is_nan() { complex(ans, PI) } else { real(ans) }
}

fn log_of_exact_integer(n: &BigInt) -> Value {
    match n.to_i64() {
        Some(i) if (super::GUILE_FIXNUM_MIN..=super::GUILE_FIXNUM_MAX).contains(&i) => log_of_shifted_double(i as f64, 0),
        _ => {
            let (signif, expon) = big_frexp(n);
            log_of_shifted_double(signif, expon)
        }
    }
}

fn log_of_fraction(n: &BigInt, d: &BigInt) -> R {
    if (integer_length(n) - integer_length(d)).abs() > 1 {
        return sub(log_of_exact_integer(n), log_of_exact_integer(d));
    }
    if !n.is_negative() {
        Ok(real(divide_to_f64(n - d, d.clone()).ln_1p()))
    } else {
        Ok(complex(divide_to_f64(n.abs() - d, d.clone()).ln_1p(), PI))
    }
}

pub fn log(z: Value) -> R {
    match z.view() {
        V::Complex(c) => {
            let (re, im) = libm::clog(c.re, c.im);
            Ok(complex(re, im))
        }
        V::Real(f) => Ok(log_of_shifted_double(f, 0)),
        V::Int(0) => error::numerical_overflow("log"),
        V::Int(_) | V::Big(_) => Ok(log_of_exact_integer(&to_bigint(z).expect("integer"))),
        V::Ratio(r) => log_of_fraction(r.numer(), r.denom()),
        _ => bad_arg("log", z),
    }
}

pub fn log10(z: Value) -> R {
    match z.view() {
        V::Complex(c) => Ok(complex(c.re.hypot(c.im).log10(), LOG10_E * c.im.atan2(c.re))),
        V::Int(0) => error::numerical_overflow("log10"),
        V::Int(_) | V::Real(_) => {
            let x = to_f64(z).expect("real");
            let l = x.abs().log10();
            Ok(if x.is_sign_negative() && !x.is_nan() { complex(l, LOG10_E * PI) } else { real(l) })
        }
        V::Big(_) | V::Ratio(_) => mul(real(LOG10_E), log(z)?),
        _ => bad_arg("log10", z),
    }
}

// ---- trigonometric functions --------------------------------------------------

/// Real argument, complex argument (as parts), or neither.
enum Arg {
    Real(f64),
    Complex(f64, f64),
    Other,
}

fn arg(z: Value) -> Arg {
    match z.view() {
        V::Complex(c) => Arg::Complex(c.re, c.im),
        _ => match to_f64(z) {
            Some(x) => Arg::Real(x),
            None => Arg::Other,
        },
    }
}

pub fn sin(z: Value) -> R {
    if is_exact_zero(z) {
        return Ok(z);
    }
    match arg(z) {
        Arg::Real(x) => Ok(real(x.sin())),
        Arg::Complex(x, y) => {
            let (s, c) = libm::sincos(x);
            Ok(complex(s * y.cosh(), c * y.sinh()))
        }
        Arg::Other => bad_arg("sin", z),
    }
}

pub fn cos(z: Value) -> R {
    if is_exact_zero(z) {
        return Ok(Value::fixnum(1));
    }
    match arg(z) {
        Arg::Real(x) => Ok(real(x.cos())),
        Arg::Complex(x, y) => {
            let (s, c) = libm::sincos(x);
            Ok(complex(c * y.cosh(), -s * y.sinh()))
        }
        Arg::Other => bad_arg("cos", z),
    }
}

pub fn tan(z: Value) -> R {
    if is_exact_zero(z) {
        return Ok(z);
    }
    match arg(z) {
        Arg::Real(x) => Ok(real(x.tan())),
        Arg::Complex(x, y) => {
            let (x, y) = (2.0 * x, 2.0 * y);
            let (s, c) = libm::sincos(x);
            let w = c + y.cosh();
            Ok(complex(s / w, y.sinh() / w))
        }
        Arg::Other => bad_arg("tan", z),
    }
}

pub fn sinh(z: Value) -> R {
    if is_exact_zero(z) {
        return Ok(z);
    }
    match arg(z) {
        Arg::Real(x) => Ok(real(x.sinh())),
        Arg::Complex(x, y) => {
            let (s, c) = libm::sincos(y);
            Ok(complex(x.sinh() * c, x.cosh() * s))
        }
        Arg::Other => bad_arg("sinh", z),
    }
}

pub fn cosh(z: Value) -> R {
    if is_exact_zero(z) {
        return Ok(Value::fixnum(1));
    }
    match arg(z) {
        Arg::Real(x) => Ok(real(x.cosh())),
        Arg::Complex(x, y) => {
            let (s, c) = libm::sincos(y);
            Ok(complex(x.cosh() * c, x.sinh() * s))
        }
        Arg::Other => bad_arg("cosh", z),
    }
}

pub fn tanh(z: Value) -> R {
    if is_exact_zero(z) {
        return Ok(z);
    }
    match arg(z) {
        Arg::Real(x) => Ok(real(x.tanh())),
        Arg::Complex(x, y) => {
            let (x, y) = (2.0 * x, 2.0 * y);
            let (s, c) = libm::sincos(y);
            let w = x.cosh() + c;
            Ok(complex(x.sinh() / w, s / w))
        }
        Arg::Other => bad_arg("tanh", z),
    }
}

pub fn asin(z: Value) -> R {
    if is_exact_zero(z) {
        return Ok(z);
    }
    match arg(z) {
        Arg::Real(w) if (-1.0..=1.0).contains(&w) => Ok(real(w.asin())),
        Arg::Real(w) => mul(complex(0.0, -1.0), asinh(complex(0.0, w))?),
        Arg::Complex(x, y) => mul(complex(0.0, -1.0), asinh(complex(-y, x))?),
        Arg::Other => bad_arg("asin", z),
    }
}

pub fn acos(z: Value) -> R {
    if z.as_fixnum() == Some(1) {
        return Ok(Value::fixnum(0));
    }
    let half_pi = real(0.0f64.acos());
    match arg(z) {
        Arg::Real(w) if (-1.0..=1.0).contains(&w) => Ok(real(w.acos())),
        Arg::Real(w) => add(half_pi, mul(complex(0.0, 1.0), asinh(complex(0.0, w))?)?),
        Arg::Complex(x, y) => add(half_pi, mul(complex(0.0, 1.0), asinh(complex(-y, x))?)?),
        Arg::Other => bad_arg("acos", z),
    }
}

pub fn atan(z: Value) -> R {
    if is_exact_zero(z) {
        return Ok(z);
    }
    match arg(z) {
        Arg::Real(x) => Ok(real(x.atan())),
        Arg::Complex(v, w) => div(log(div(complex(-v, 1.0 - w), complex(v, 1.0 + w))?)?, complex(0.0, 2.0)),
        Arg::Other => bad_arg("atan", z),
    }
}

/// Two-argument `atan`.
pub fn atan2(y: Value, x: Value) -> R {
    if !is_real(y) {
        return error::wrong_type("atan", 1, y);
    }
    if !is_real(x) {
        return error::wrong_type("atan", 2, x);
    }
    Ok(real(to_f64(y).expect("real").atan2(to_f64(x).expect("real"))))
}

pub fn asinh(z: Value) -> R {
    if is_exact_zero(z) {
        return Ok(z);
    }
    match arg(z) {
        Arg::Real(x) => Ok(real(libm::asinh(x))),
        Arg::Complex(..) => log(add(z, sqrt(add(mul(z, z)?, Value::fixnum(1))?)?)?),
        Arg::Other => bad_arg("asinh", z),
    }
}

pub fn acosh(z: Value) -> R {
    if z.as_fixnum() == Some(1) {
        return Ok(Value::fixnum(0));
    }
    match arg(z) {
        Arg::Real(x) if x >= 1.0 => Ok(real(libm::acosh(x))),
        Arg::Other => bad_arg("acosh", z),
        _ => log(add(z, sqrt(sub(mul(z, z)?, Value::fixnum(1))?)?)?),
    }
}

pub fn atanh(z: Value) -> R {
    if is_exact_zero(z) {
        return Ok(z);
    }
    match arg(z) {
        Arg::Real(x) if (-1.0..=1.0).contains(&x) => Ok(real(libm::atanh(x))),
        Arg::Other => bad_arg("atanh", z),
        _ => div(log(div(add(Value::fixnum(1), z)?, sub(Value::fixnum(1), z)?)?)?, Value::fixnum(2)),
    }
}
