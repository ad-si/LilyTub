//! Numeric tower: fixnums, bignums, exact rationals, flonums and
//! (rectangular) complex numbers, following libguile's `numbers.c`.
//!
//! Inexact results are computed with the same formulas, in the same order
//! and with the same fused multiply-adds as the libguile LilyPond links, so
//! that they agree to the last bit.

mod libm;
mod text;
mod trans;

use std::cmp::Ordering;

use num_bigint::BigInt;
use num_integer::Integer;
use num_rational::BigRational;
use num_traits::{FromPrimitive, One, Signed, ToPrimitive, Zero};

pub use text::{format_f64, parse, read_number, to_string_radix};
pub use trans::{acos, acosh, asin, asinh, atan, atan2, atanh, cos, cosh, exp, expt, integer_expt, log, log10, sin, sinh, sqrt, tan, tanh};

use crate::error::{self, R};
use crate::value::{Bignum, Complex, Flonum, Ratio, V, Value};

#[derive(Clone, Debug)]
pub enum Num {
    Int(i64),
    Big(BigInt),
    Rat(BigRational),
    Real(f64),
    Cpx(f64, f64),
}

impl Num {
    pub fn from_value(v: Value) -> Option<Num> {
        match v.view() {
            V::Int(n) => Some(Num::Int(n)),
            V::Real(f) => Some(Num::Real(f)),
            V::Big(b) => Some(Num::Big(b.clone())),
            V::Ratio(r) => Some(Num::Rat(r.clone())),
            V::Complex(c) => Some(Num::Cpx(c.re, c.im)),
            _ => None,
        }
    }

    /// Converts to a value, normalising exact numbers to the simplest
    /// representation.  Complex numbers stay complex, as with libguile's
    /// `scm_c_make_rectangular`.
    pub fn into_value(self) -> Value {
        match self {
            Num::Int(n) => Value::int(n),
            Num::Big(b) => match b.to_i64() {
                Some(n) => Value::int(n),
                None => Value::alloc(Bignum(b)),
            },
            Num::Rat(r) => {
                if r.is_integer() {
                    Num::Big(r.to_integer()).into_value()
                } else {
                    Value::alloc(Ratio(r))
                }
            }
            Num::Real(f) => Value::real(f),
            Num::Cpx(re, im) => complex(re, im),
        }
    }

    fn rank(&self) -> u8 {
        match self {
            Num::Int(_) => 0,
            Num::Big(_) => 1,
            Num::Rat(_) => 2,
            Num::Real(_) => 3,
            Num::Cpx(..) => 4,
        }
    }

    pub fn is_exact(&self) -> bool {
        self.rank() <= 2
    }

    /// The (real part as a) double, correctly rounded.
    pub fn to_f64(&self) -> f64 {
        match self {
            Num::Int(n) => *n as f64,
            Num::Big(b) => big_to_f64(b),
            Num::Rat(r) => ratio_to_f64(r),
            Num::Real(f) => *f,
            Num::Cpx(re, _) => *re,
        }
    }

    fn to_big(&self) -> BigInt {
        match self {
            Num::Int(n) => BigInt::from(*n),
            Num::Big(b) => b.clone(),
            _ => unreachable!("to_big on non-integer"),
        }
    }

    fn to_rat(&self) -> BigRational {
        match self {
            Num::Rat(r) => r.clone(),
            other => BigRational::from_integer(other.to_big()),
        }
    }

    fn raise(self, rank: u8) -> Num {
        if self.rank() >= rank {
            return self;
        }
        match rank {
            1 => Num::Big(self.to_big()),
            2 => Num::Rat(self.to_rat()),
            3 => Num::Real(self.to_f64()),
            _ => Num::Cpx(self.to_f64(), 0.0),
        }
    }
}

/// libguile's fixnums have two tag bits, one more than ours; the few
/// results that depend on the representation follow libguile's range.
const GUILE_FIXNUM_MAX: i64 = (1 << 61) - 1;
const GUILE_FIXNUM_MIN: i64 = -(1 << 61);

fn guile_fixnum(v: Value) -> Option<i64> {
    v.as_fixnum().filter(|n| (GUILE_FIXNUM_MIN..=GUILE_FIXNUM_MAX).contains(n))
}

/// A complex number, even if the imaginary part is zero.
pub fn complex(re: f64, im: f64) -> Value {
    Value::alloc(Complex { re, im })
}

fn big_to_f64(b: &BigInt) -> f64 {
    b.to_f64().unwrap_or(if b.is_negative() { f64::NEG_INFINITY } else { f64::INFINITY })
}

fn ratio_to_f64(r: &BigRational) -> f64 {
    if let (Some(n), Some(d)) = (r.numer().to_i64(), r.denom().to_i64())
        && n.unsigned_abs() < (1 << 53)
        && d.unsigned_abs() < (1 << 53)
    {
        return n as f64 / d as f64;
    }
    r.to_f64().unwrap_or(f64::NAN)
}

/// `frexp`: a significand in `[0.5, 1)` and a binary exponent.
fn frexp(x: f64) -> (f64, i64) {
    if x == 0.0 || !x.is_finite() {
        return (x, 0);
    }
    let bits = x.to_bits();
    let exp = ((bits >> 52) & 0x7ff) as i64;
    if exp == 0 {
        let (m, e) = frexp(x * 2f64.powi(54));
        return (m, e - 54);
    }
    (f64::from_bits((bits & !(0x7ff << 52)) | (1022 << 52)), exp - 1022)
}

/// libguile's `scm_integer_frexp_z`: `b` rounded to 53 significant bits,
/// as a significand in `[0.5, 1)` and an exponent that cannot overflow.
fn big_frexp(b: &BigInt) -> (f64, i64) {
    let bits = b.bits() as i64;
    let shift = (bits - 53).max(0);
    let m = if shift > 0 { round_shift_right(b, shift as u64) } else { b.clone() };
    let (s, e) = frexp(m.to_f64().expect("at most 54 bits"));
    (s, e + shift)
}

/// `b / 2^n` rounded to nearest, ties to even.
fn round_shift_right(b: &BigInt, n: u64) -> BigInt {
    let q: BigInt = b >> n;
    let rem: BigInt = b - (&q << n);
    let half = BigInt::one() << (n - 1);
    match rem.cmp(&half) {
        Ordering::Greater => q + 1,
        Ordering::Equal if q.is_odd() => q + 1,
        _ => q,
    }
}

fn unify(a: Num, b: Num) -> (Num, Num) {
    let rank = a.rank().max(b.rank());
    (a.raise(rank), b.raise(rank))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Op {
    Add,
    Sub,
    Mul,
    Div,
}

fn op_name(op: Op) -> &'static str {
    match op {
        Op::Add => "+",
        Op::Sub => "-",
        Op::Mul => "*",
        Op::Div => "/",
    }
}

/// Hook that lets GOOPS methods extend numeric primitives to non-numbers.
pub type ArithFallback = fn(&'static str, &[Value]) -> Option<R>;

thread_local! {
    static FALLBACK: std::cell::Cell<Option<ArithFallback>> = const { std::cell::Cell::new(None) };
}

pub fn set_arith_fallback(f: ArithFallback) {
    FALLBACK.with(|c| c.set(Some(f)));
}

fn fallback(name: &'static str, args: &[Value]) -> Option<R> {
    FALLBACK.with(|c| c.get()).and_then(|f| f(name, args))
}

/// A binary primitive applied to an argument of the wrong type: GOOPS gets
/// a chance, otherwise the first argument not accepted by `ok` is reported.
#[cold]
fn bad_args(name: &'static str, a: Value, b: Value, ok: fn(Value) -> bool) -> R {
    if let Some(r) = fallback(name, &[a, b]) {
        return r;
    }
    if ok(a) { error::wrong_type(name, 2, b) } else { error::wrong_type(name, 1, a) }
}

fn non_number(name: &'static str, a: Value, b: Value) -> R {
    bad_args(name, a, b, is_number)
}

/// A unary primitive applied to an argument of the wrong type.
#[cold]
pub(crate) fn bad_arg(name: &'static str, v: Value) -> R {
    if let Some(r) = fallback(name, &[v]) {
        return r;
    }
    error::wrong_type(name, 1, v)
}

/// Unary `+` and `*`: numbers are returned as they are.
pub fn unary_identity(name: &'static str, v: Value) -> R {
    if is_number(v) { Ok(v) } else { bad_arg(name, v) }
}

/// `(/ x)`.
pub fn invert(v: Value) -> R {
    if is_number(v) { div(Value::fixnum(1), v) } else { bad_arg("/", v) }
}

#[cold]
fn arith_slow(op: Op, a: Value, b: Value) -> R {
    // Guile treats exact 1 as the universal multiplicative identity, even
    // for non-numbers: `(* 1 'a)` is `a`.
    if op == Op::Mul {
        if a.as_fixnum() == Some(1) {
            return Ok(b);
        }
        if b.as_fixnum() == Some(1) {
            return Ok(a);
        }
    }
    let (Some(x), Some(y)) = (Num::from_value(a), Num::from_value(b)) else {
        return non_number(op_name(op), a, b);
    };
    Ok(arith(op, x, y)?.into_value())
}

// The libguile that LilyPond links is compiled with floating-point
// contraction, so its complex formulas use fused multiply-adds; we mirror
// them exactly to reproduce its results to the last bit.

/// `(a + bi) * (c + di)`.
fn complex_mul(a: f64, b: f64, c: f64, d: f64) -> Num {
    Num::Cpx(a.mul_add(c, -(b * d)), a.mul_add(d, c * b))
}

/// Smith's algorithm for `(a + bi) / (c + di)`.
fn complex_div(a: f64, b: f64, c: f64, d: f64) -> Num {
    if c.abs() > d.abs() {
        let t = d / c;
        let den = c * t.mul_add(t, 1.0);
        Num::Cpx(b.mul_add(t, a) / den, (-a).mul_add(t, b) / den)
    } else {
        let t = c / d;
        let den = d * t.mul_add(t, 1.0);
        Num::Cpx(a.mul_add(t, b) / den, b.mul_add(t, -a) / den)
    }
}

/// Smith's algorithm for the real `a` divided by `c + di`.
fn real_complex_div(a: f64, c: f64, d: f64) -> Num {
    if c.abs() > d.abs() {
        let t = d / c;
        let den = t.mul_add(t, 1.0) * c;
        Num::Cpx(a / den, -(t * a) / den)
    } else {
        let t = c / d;
        let den = t.mul_add(t, 1.0) * d;
        Num::Cpx((t * a) / den, -a / den)
    }
}

fn is_exact_zero(n: &Num) -> bool {
    matches!(n, Num::Int(0))
}

/// Binary arithmetic with Guile's per-type-pair formulas for inexact
/// operands: reals are never promoted to complex numbers, and complex
/// results keep an inexact zero imaginary part.
fn arith(op: Op, x: Num, y: Num) -> R<Num> {
    if op == Op::Div && is_exact_zero(&y) {
        return error::numerical_overflow("divide");
    }
    Ok(match (x, y) {
        (Num::Cpx(a, b), Num::Cpx(c, d)) => match op {
            Op::Add => Num::Cpx(a + c, b + d),
            Op::Sub => Num::Cpx(a - c, b - d),
            Op::Mul => complex_mul(a, b, c, d),
            Op::Div => complex_div(a, b, c, d),
        },
        (Num::Cpx(a, b), y) => {
            let r = y.to_f64();
            match op {
                Op::Add => Num::Cpx(a + r, b),
                Op::Sub => Num::Cpx(a - r, b),
                Op::Mul => Num::Cpx(a * r, b * r),
                Op::Div => Num::Cpx(a / r, b / r),
            }
        }
        (x, Num::Cpx(c, d)) => {
            let r = x.to_f64();
            match op {
                Op::Add => Num::Cpx(r + c, d),
                // `(- 0 z)` is `(- z)`, keeping signed zeros.
                Op::Sub if is_exact_zero(&x) => Num::Cpx(-c, -d),
                Op::Sub => Num::Cpx(r - c, -d),
                Op::Mul => Num::Cpx(r * c, r * d),
                Op::Div => real_complex_div(r, c, d),
            }
        }
        (Num::Real(x), y) => {
            let y = y.to_f64();
            Num::Real(match op {
                Op::Add => x + y,
                Op::Sub => x - y,
                Op::Mul => x * y,
                Op::Div => x / y,
            })
        }
        (x, Num::Real(y)) => {
            if op == Op::Sub && is_exact_zero(&x) {
                Num::Real(-y)
            } else {
                let x = x.to_f64();
                Num::Real(match op {
                    Op::Add => x + y,
                    Op::Sub => x - y,
                    Op::Mul => x * y,
                    Op::Div => x / y,
                })
            }
        }
        (x, y) => exact_arith(op, x, y)?,
    })
}

/// Arithmetic on two exact numbers.
fn exact_arith(op: Op, x: Num, y: Num) -> R<Num> {
    let (x, y) = unify(x, y);
    Ok(match (x, y) {
        (Num::Int(x), Num::Int(y)) => match op {
            Op::Add => match x.checked_add(y) {
                Some(r) => Num::Int(r),
                None => Num::Big(BigInt::from(x) + y),
            },
            Op::Sub => match x.checked_sub(y) {
                Some(r) => Num::Int(r),
                None => Num::Big(BigInt::from(x) - y),
            },
            Op::Mul => match x.checked_mul(y) {
                Some(r) => Num::Int(r),
                None => Num::Big(BigInt::from(x) * y),
            },
            Op::Div => {
                if y == 0 {
                    return error::numerical_overflow("divide");
                }
                if y != -1 && x % y == 0 { Num::Int(x / y) } else { Num::Rat(BigRational::new(BigInt::from(x), BigInt::from(y))) }
            }
        },
        (Num::Big(x), Num::Big(y)) => match op {
            Op::Add => Num::Big(x + y),
            Op::Sub => Num::Big(x - y),
            Op::Mul => Num::Big(x * y),
            Op::Div => {
                if y.is_zero() {
                    return error::numerical_overflow("divide");
                }
                Num::Rat(BigRational::new(x, y))
            }
        },
        (Num::Rat(x), Num::Rat(y)) => match op {
            Op::Add => Num::Rat(x + y),
            Op::Sub => Num::Rat(x - y),
            Op::Mul => Num::Rat(x * y),
            Op::Div => {
                if y.is_zero() {
                    return error::numerical_overflow("divide");
                }
                Num::Rat(x / y)
            }
        },
        _ => unreachable!("exact_arith on inexact numbers"),
    })
}

#[inline]
pub fn add(a: Value, b: Value) -> R {
    if let (Some(x), Some(y)) = (a.as_fixnum(), b.as_fixnum()) {
        return Ok(Value::int(x + y));
    }
    if let (Some(x), Some(y)) = (a.as_f64_exact(), b.as_f64_exact()) {
        return Ok(Value::real(x + y));
    }
    arith_slow(Op::Add, a, b)
}

#[inline]
pub fn sub(a: Value, b: Value) -> R {
    if let (Some(x), Some(y)) = (a.as_fixnum(), b.as_fixnum()) {
        return Ok(Value::int(x - y));
    }
    if let (Some(x), Some(y)) = (a.as_f64_exact(), b.as_f64_exact()) {
        return Ok(Value::real(x - y));
    }
    arith_slow(Op::Sub, a, b)
}

#[inline]
pub fn mul(a: Value, b: Value) -> R {
    if let (Some(x), Some(y)) = (a.as_fixnum(), b.as_fixnum())
        && let Some(r) = x.checked_mul(y)
    {
        return Ok(Value::int(r));
    }
    if let (Some(x), Some(y)) = (a.as_f64_exact(), b.as_f64_exact()) {
        return Ok(Value::real(x * y));
    }
    arith_slow(Op::Mul, a, b)
}

#[inline]
pub fn div(a: Value, b: Value) -> R {
    if let (Some(x), Some(y)) = (a.as_f64_exact(), b.as_f64_exact()) {
        return Ok(Value::real(x / y));
    }
    arith_slow(Op::Div, a, b)
}

/// `(- x)`: inexact numbers change sign, so that `(- 0.0)` is `-0.0`.
pub fn negate(v: Value) -> R {
    match v.view() {
        V::Real(f) => Ok(Value::real(-f)),
        V::Complex(c) => Ok(complex(-c.re, -c.im)),
        _ if is_number(v) => sub(Value::fixnum(0), v),
        _ => bad_arg("-", v),
    }
}

// ---- comparison -------------------------------------------------------------

/// Ordering of two real numbers; `None` when either side is NaN.  Exact and
/// inexact numbers are compared exactly.
pub fn compare(subr: &'static str, a: Value, b: Value) -> R<Option<Ordering>> {
    if let (Some(x), Some(y)) = (a.as_fixnum(), b.as_fixnum()) {
        return Ok(Some(x.cmp(&y)));
    }
    if let (Some(x), Some(y)) = (a.as_f64_exact(), b.as_f64_exact()) {
        return Ok(x.partial_cmp(&y));
    }
    match (Num::from_value(a), Num::from_value(b)) {
        (Some(x), Some(y)) if x.rank() < 4 && y.rank() < 4 => Ok(compare_reals(x, y)),
        _ => error::wrong_type(subr, if is_real(a) { 2 } else { 1 }, if is_real(a) { b } else { a }),
    }
}

/// `(subr a b)` for the ordering predicate `subr`, honouring GOOPS
/// extensions for non-real arguments.
#[inline]
pub fn ordered(subr: &'static str, a: Value, b: Value, ok: fn(Ordering) -> bool) -> R<bool> {
    if let (Some(x), Some(y)) = (a.as_fixnum(), b.as_fixnum()) {
        return Ok(ok(x.cmp(&y)));
    }
    if let (Some(x), Some(y)) = (a.as_f64_exact(), b.as_f64_exact()) {
        return Ok(x.partial_cmp(&y).is_some_and(ok));
    }
    if !(is_real(a) && is_real(b)) {
        return Ok(bad_args(subr, a, b, is_real)?.is_true());
    }
    Ok(compare(subr, a, b)?.is_some_and(ok))
}

fn compare_reals(x: Num, y: Num) -> Option<Ordering> {
    match (&x, &y) {
        (Num::Real(f), other) | (other, Num::Real(f)) if other.is_exact() => {
            let flipped = !matches!(x, Num::Real(_));
            if f.is_nan() {
                return None;
            }
            let ord = if f.is_infinite() {
                if *f > 0.0 { Ordering::Greater } else { Ordering::Less }
            } else {
                BigRational::from_float(*f).expect("finite").cmp(&other.to_rat())
            };
            return Some(if flipped { ord.reverse() } else { ord });
        }
        _ => {}
    }
    match unify(x, y) {
        (Num::Int(x), Num::Int(y)) => Some(x.cmp(&y)),
        (Num::Big(x), Num::Big(y)) => Some(x.cmp(&y)),
        (Num::Rat(x), Num::Rat(y)) => Some(x.cmp(&y)),
        (Num::Real(x), Num::Real(y)) => x.partial_cmp(&y),
        _ => None,
    }
}

/// `=`.  Guile reports a non-number as the first argument, whichever
/// position it is in.
pub fn num_eq(a: Value, b: Value) -> R<bool> {
    if let (Some(x), Some(y)) = (a.as_fixnum(), b.as_fixnum()) {
        return Ok(x == y);
    }
    if let (Some(x), Some(y)) = (a.as_f64_exact(), b.as_f64_exact()) {
        return Ok(x == y);
    }
    let (Some(x), Some(y)) = (Num::from_value(a), Num::from_value(b)) else {
        if let Some(r) = fallback("=", &[a, b]) {
            return Ok(r?.is_true());
        }
        return error::wrong_type("=", 1, if is_number(a) { b } else { a });
    };
    Ok(match (x, y) {
        (Num::Cpx(a, b), Num::Cpx(c, d)) => a == c && b == d,
        (Num::Cpx(re, im), y) | (y, Num::Cpx(re, im)) => im == 0.0 && compare_reals(Num::Real(re), y) == Some(Ordering::Equal),
        (x, y) => compare_reals(x, y) == Some(Ordering::Equal),
    })
}

/// `max` (`want` is `Greater`) or `min` of two numbers.
pub fn extremum(subr: &'static str, a: Value, b: Value, want: Ordering) -> R {
    if !(is_real(a) && is_real(b)) {
        return bad_args(subr, a, b, is_real);
    }
    if is_exact(a) && is_exact(b) {
        return Ok(if compare(subr, a, b)? == Some(want.reverse()) { b } else { a });
    }
    // NaNs win, and `max` prefers 0.0 to -0.0 (`min` the reverse).
    let (x, y) = (to_f64(a).expect("real"), to_f64(b).expect("real"));
    let pick_x = if x.is_nan() || y.is_nan() {
        x.is_nan()
    } else {
        match x.partial_cmp(&y).expect("not NaN") {
            Ordering::Equal => x.is_sign_negative() == (want == Ordering::Less),
            ord => ord == want,
        }
    };
    Ok(Value::real(if pick_x { x } else { y }))
}

// ---- predicates ---------------------------------------------------------------

pub fn is_number(v: Value) -> bool {
    v.is_fixnum() || matches!(v.view(), V::Real(_) | V::Big(_) | V::Ratio(_) | V::Complex(_))
}

pub fn is_real(v: Value) -> bool {
    v.is_fixnum() || matches!(v.view(), V::Real(_) | V::Big(_) | V::Ratio(_))
}

pub fn is_exact(v: Value) -> bool {
    v.is_fixnum() || matches!(v.view(), V::Big(_) | V::Ratio(_))
}

pub fn is_exact_integer(v: Value) -> bool {
    v.is_fixnum() || matches!(v.view(), V::Big(_))
}

/// `integer?`: exact integers and integral flonums.
pub fn is_integer(v: Value) -> bool {
    match v.view() {
        V::Int(_) | V::Big(_) => true,
        V::Real(f) => f.is_finite() && f == f.floor(),
        _ => false,
    }
}

pub fn is_rational(v: Value) -> bool {
    match v.view() {
        V::Int(_) | V::Big(_) | V::Ratio(_) => true,
        V::Real(f) => f.is_finite(),
        _ => false,
    }
}

pub fn is_zero(v: Value) -> bool {
    match v.view() {
        V::Int(n) => n == 0,
        V::Real(f) => f == 0.0,
        V::Complex(c) => c.re == 0.0 && c.im == 0.0,
        _ => false,
    }
}

/// Sign of a real number: -1, 0 or 1; `None` for NaN and non-reals.
pub fn sign(v: Value) -> Option<i32> {
    match v.view() {
        V::Int(n) => Some(n.signum() as i32),
        V::Real(f) => {
            if f.is_nan() {
                None
            } else if f > 0.0 {
                Some(1)
            } else if f < 0.0 {
                Some(-1)
            } else {
                Some(0)
            }
        }
        V::Big(b) => Some(if b.is_negative() { -1 } else { 1 }),
        V::Ratio(r) => Some(if r.is_negative() { -1 } else { 1 }),
        _ => None,
    }
}

/// `odd?` (`odd` true) or `even?`.
pub fn parity(subr: &'static str, v: Value, odd: bool) -> R<bool> {
    let is_odd = match v.view() {
        V::Int(n) => n & 1 == 1,
        V::Big(b) => b.is_odd(),
        V::Real(f) if f.is_finite() && f == f.floor() => (f % 2.0) != 0.0,
        _ => return Ok(bad_arg(subr, v)?.is_true()),
    };
    Ok(is_odd == odd)
}

// ---- conversion ---------------------------------------------------------------

/// Converts any real number to `f64`.
pub fn to_f64(v: Value) -> Option<f64> {
    if let Some(n) = v.as_fixnum() {
        return Some(n as f64);
    }
    if let Some(f) = v.get::<Flonum>() {
        return Some(f.0);
    }
    match v.view() {
        V::Int(n) => Some(n as f64),
        V::Real(f) => Some(f),
        V::Big(b) => Some(big_to_f64(b)),
        V::Ratio(r) => Some(ratio_to_f64(r)),
        _ => None,
    }
}

/// Converts an exact integer (or integral flonum) to `i64`.
pub fn to_i64(v: Value) -> Option<i64> {
    match v.view() {
        V::Int(n) => Some(n),
        V::Real(f) if f == f.trunc() && f.abs() < 9.0e18 => Some(f as i64),
        _ => None,
    }
}

/// An exact integer as a `BigInt`.
fn to_bigint(v: Value) -> Option<BigInt> {
    match v.view() {
        V::Int(n) => Some(BigInt::from(n)),
        V::Big(b) => Some(b.clone()),
        _ => None,
    }
}

fn big_value(b: BigInt) -> Value {
    Num::Big(b).into_value()
}

pub fn exact_to_inexact(v: Value) -> R {
    match v.view() {
        V::Real(_) | V::Complex(_) => Ok(v),
        _ => match to_f64(v) {
            Some(f) => Ok(Value::real(f)),
            None => error::wrong_type("exact->inexact", 1, v),
        },
    }
}

pub fn inexact_to_exact(v: Value) -> R {
    match v.view() {
        V::Int(_) | V::Big(_) | V::Ratio(_) => Ok(v),
        V::Real(f) => {
            if f == f.trunc() && f.abs() < 4.0e18 {
                return Ok(Value::int(f as i64));
            }
            match BigRational::from_float(f) {
                Some(r) => Ok(Num::Rat(r).into_value()),
                None => error::out_of_range("inexact->exact", 1, v),
            }
        }
        V::Complex(c) if c.im == 0.0 => inexact_to_exact(Value::real(c.re)),
        _ => error::wrong_type("inexact->exact", 1, v),
    }
}

/// Exact integer from a float known to be integral.
pub fn integer_from_f64(f: f64) -> Option<Value> {
    if !f.is_finite() || f != f.trunc() {
        return None;
    }
    Some(Num::Big(BigInt::from_f64(f)?).into_value())
}

/// Builds an exact rational from machine integers.
pub fn make_ratio(num: i64, den: i64) -> Value {
    if den == 1 {
        return Value::int(num);
    }
    Num::Rat(BigRational::new(BigInt::from(num), BigInt::from(den))).into_value()
}

/// Splits an exact rational into numerator and denominator if both fit.
pub fn ratio_parts(v: Value) -> Option<(i64, i64)> {
    match v.view() {
        V::Int(n) => Some((n, 1)),
        V::Ratio(r) => Some((r.numer().to_i64()?, r.denom().to_i64()?)),
        _ => None,
    }
}

// ---- rounding -----------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Rounding {
    Floor,
    Ceiling,
    Truncate,
    /// Round to nearest, ties to even.
    Round,
}

/// libguile's `scm_c_round`: ties to even, and `(round -0.5)` is `0.0`.
fn c_round(x: f64) -> f64 {
    if x == x.floor() {
        return x;
    }
    let plus_half = x + 0.5;
    let result = plus_half.floor();
    if plus_half == result && plus_half / 2.0 != (plus_half / 2.0).floor() { result - 1.0 } else { result }
}

fn round_f64(f: f64, mode: Rounding) -> f64 {
    match mode {
        Rounding::Floor => f.floor(),
        Rounding::Ceiling => f.ceil(),
        Rounding::Truncate => f.trunc(),
        Rounding::Round => c_round(f),
    }
}

/// Rounds the exact quotient `n / d` (with `d` non-zero) to an integer.
fn round_quotient(n: &BigInt, d: &BigInt, mode: Rounding) -> BigInt {
    let (q, r) = n.div_mod_floor(d);
    if r.is_zero() {
        return q;
    }
    match mode {
        Rounding::Floor => q,
        Rounding::Ceiling => q + 1,
        Rounding::Truncate => {
            if (n.is_negative()) != (d.is_negative()) {
                q + 1
            } else {
                q
            }
        }
        Rounding::Round => match (r * 2u32).abs().cmp(&d.abs()) {
            Ordering::Less => q,
            Ordering::Greater => q + 1,
            Ordering::Equal if q.is_odd() => q + 1,
            Ordering::Equal => q,
        },
    }
}

pub fn round(subr: &'static str, v: Value, mode: Rounding) -> R {
    match v.view() {
        V::Int(_) | V::Big(_) => Ok(v),
        V::Real(f) => Ok(Value::real(round_f64(f, mode))),
        V::Ratio(r) => Ok(big_value(round_quotient(r.numer(), r.denom(), mode))),
        _ => bad_arg(subr, v),
    }
}

// ---- integer division ---------------------------------------------------------

/// The rounding of the quotient in the division operators.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DivKind {
    Floor,
    Ceiling,
    Truncate,
    Round,
    /// Remainder in `[-|y|/2, |y|/2)`.
    Centered,
}

/// Which results of a division are wanted (they differ in error messages).
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum DivPart {
    Quotient,
    Remainder,
    Both,
}

fn div_name(kind: DivKind, part: DivPart) -> &'static str {
    use DivKind::*;
    use DivPart::*;
    match (kind, part) {
        (Floor, Quotient) => "floor-quotient",
        (Floor, Remainder) => "floor-remainder",
        (Floor, Both) => "floor/",
        (Ceiling, Quotient) => "ceiling-quotient",
        (Ceiling, Remainder) => "ceiling-remainder",
        (Ceiling, Both) => "ceiling/",
        (Truncate, Quotient) => "truncate-quotient",
        (Truncate, Remainder) => "truncate-remainder",
        (Truncate, Both) => "truncate/",
        (Round, Quotient) => "round-quotient",
        (Round, Remainder) => "round-remainder",
        (Round, Both) => "round/",
        (Centered, Quotient) => "centered-quotient",
        (Centered, Remainder) => "centered-remainder",
        (Centered, Both) => "centered/",
    }
}

/// Name in the error for an exact division by zero in `kind/`.
fn divide_name(kind: DivKind) -> &'static str {
    match kind {
        DivKind::Floor => "floor-divide",
        DivKind::Ceiling => "ceiling-divide",
        DivKind::Truncate => "truncate-divide",
        DivKind::Round => "round-divide",
        DivKind::Centered => "centered-divide",
    }
}

/// Exact integer quotient of `n / d` rounded as `kind` says.
fn exact_quotient(kind: DivKind, n: &BigInt, d: &BigInt) -> BigInt {
    match kind {
        DivKind::Floor => round_quotient(n, d, Rounding::Floor),
        DivKind::Ceiling => round_quotient(n, d, Rounding::Ceiling),
        DivKind::Truncate => round_quotient(n, d, Rounding::Truncate),
        DivKind::Round => round_quotient(n, d, Rounding::Round),
        DivKind::Centered => {
            // floor(n/d + 1/2) for positive d, ceiling(n/d - 1/2) otherwise.
            let two_n = n * 2u32;
            if d.is_positive() {
                round_quotient(&(two_n + d), &(d * 2u32), Rounding::Floor)
            } else {
                round_quotient(&(two_n - d), &(d * 2u32), Rounding::Ceiling)
            }
        }
    }
}

fn fixnum_quotient(kind: DivKind, n: i128, d: i128) -> i128 {
    let floor = |n: i128, d: i128| n.div_euclid(d) - if d < 0 && n.rem_euclid(d) != 0 { 1 } else { 0 };
    let q = floor(n, d);
    let r = n - q * d;
    if r == 0 {
        return q;
    }
    match kind {
        DivKind::Floor => q,
        DivKind::Ceiling => q + 1,
        DivKind::Truncate => n / d,
        DivKind::Round => match (2 * r).abs().cmp(&d.abs()) {
            Ordering::Less => q,
            Ordering::Greater => q + 1,
            Ordering::Equal => q + (q & 1),
        },
        DivKind::Centered if d > 0 => floor(2 * n + d, 2 * d),
        DivKind::Centered => -floor(-(2 * n - d), 2 * d),
    }
}

/// The inexact quotient, as libguile's `scm_i_inexact_*_quotient`.
fn inexact_quotient(kind: DivKind, x: f64, y: f64) -> f64 {
    match kind {
        DivKind::Floor => (x / y).floor(),
        DivKind::Ceiling => (x / y).ceil(),
        DivKind::Truncate => (x / y).trunc(),
        DivKind::Round => c_round(x / y),
        DivKind::Centered if y > 0.0 => (x / y + 0.5).floor(),
        DivKind::Centered if y < 0.0 => (x / y - 0.5).ceil(),
        DivKind::Centered => f64::NAN,
    }
}

/// Quotient and remainder of `x / y` for real numbers, as Guile's `floor/`,
/// `floor-quotient`, `floor-remainder` and friends compute them.
pub fn divide(kind: DivKind, part: DivPart, x: Value, y: Value) -> R<(Value, Value)> {
    let subr = div_name(kind, part);
    if !(is_real(x) && is_real(y)) {
        let v = bad_args(subr, x, y, is_real)?;
        return Ok((v, v));
    }
    if is_exact(x) && is_exact(y) {
        if is_zero(y) {
            return error::numerical_overflow(if part == DivPart::Both { divide_name(kind) } else { subr });
        }
        if let (Some(n), Some(d)) = (x.as_fixnum(), y.as_fixnum()) {
            let (n, d) = (n as i128, d as i128);
            let q = fixnum_quotient(kind, n, d);
            // Both fit: |q| <= |n| + 1 and |r| < |d|.
            return Ok((Value::int(q as i64), Value::int((n - q * d) as i64)));
        }
        let (Some(xn), Some(yn)) = (Num::from_value(x), Num::from_value(y)) else { unreachable!("exact reals") };
        let (xr, yr) = (xn.to_rat(), yn.to_rat());
        let q = exact_quotient(kind, &(xr.numer() * yr.denom()), &(yr.numer() * xr.denom()));
        let r = xr - BigRational::from_integer(q.clone()) * yr;
        return Ok((big_value(q), Num::Rat(r).into_value()));
    }
    let (a, b) = (to_f64(x).expect("real"), to_f64(y).expect("real"));
    if b == 0.0 {
        return error::numerical_overflow(subr);
    }
    let q = inexact_quotient(kind, a, b);
    // `x - q * y` with a fused multiply-add, as libguile is compiled.
    Ok((Value::real(q), Value::real((-q).mul_add(b, a))))
}

/// `euclidean/` and friends, which Guile defines through `floor/` and
/// `ceiling/` depending on the sign of the divisor.
pub fn euclidean(part: DivPart, x: Value, y: Value) -> R<(Value, Value)> {
    if !is_real(y) {
        let v = bad_arg("negative?", y)?;
        return Ok((v, v));
    }
    let kind = if sign(y) == Some(-1) { DivKind::Ceiling } else { DivKind::Floor };
    divide(kind, part, x, y)
}

/// The R5RS operators that take integers only.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum IntDiv {
    Quotient,
    Remainder,
    Modulo,
}

pub fn int_div(subr: &'static str, kind: IntDiv, a: Value, b: Value) -> R {
    if let (Some(x), Some(y)) = (a.as_fixnum(), b.as_fixnum())
        && y != 0
    {
        return Ok(Value::int(match kind {
            IntDiv::Quotient => x / y,
            IntDiv::Remainder => x % y,
            IntDiv::Modulo => x.mod_floor(&y),
        }));
    }
    if !is_integer(a) {
        return error::wrong_type(subr, 1, a);
    }
    if !is_integer(b) {
        return error::wrong_type(subr, 2, b);
    }
    Ok(match kind {
        IntDiv::Quotient => divide(DivKind::Truncate, DivPart::Quotient, a, b)?.0,
        IntDiv::Remainder => divide(DivKind::Truncate, DivPart::Remainder, a, b)?.1,
        IntDiv::Modulo => divide(DivKind::Floor, DivPart::Remainder, a, b)?.1,
    })
}

// ---- other procedures on real numbers ---------------------------------------

pub fn abs(v: Value) -> R {
    match v.view() {
        V::Int(n) if n >= 0 => Ok(v),
        V::Real(f) => Ok(Value::real(f.abs())),
        V::Int(_) | V::Big(_) | V::Ratio(_) => {
            if sign(v) == Some(-1) {
                negate(v)
            } else {
                Ok(v)
            }
        }
        _ => bad_arg("abs", v),
    }
}

pub fn magnitude(v: Value) -> R {
    match v.view() {
        V::Complex(c) => Ok(Value::real(c.re.hypot(c.im))),
        _ if is_real(v) => abs(v),
        _ => bad_arg("magnitude", v),
    }
}

pub fn angle(v: Value) -> R {
    let pi = std::f64::consts::PI;
    match v.view() {
        V::Complex(c) => Ok(Value::real(c.im.atan2(c.re))),
        V::Real(f) => Ok(Value::real(if f.is_sign_positive() { 0.0 } else { pi })),
        _ if is_real(v) => Ok(Value::real(if sign(v) == Some(-1) { pi } else { 0.0 })),
        _ => bad_arg("angle", v),
    }
}

pub fn make_polar(mag: Value, ang: Value) -> Value {
    if mag.as_fixnum() == Some(0) || ang.as_fixnum() == Some(0) {
        return mag;
    }
    let (m, a) = c_make_polar(to_f64(mag).expect("real"), to_f64(ang).expect("real"));
    complex(m, a)
}

/// libguile's `scm_c_make_polar`, as rectangular parts.
pub(crate) fn c_make_polar(mag: f64, ang: f64) -> (f64, f64) {
    let (s, c) = libm::sincos(ang);
    // The sine and cosine are really finite, so a zero magnitude gives zero
    // even when the angle is too large or not a number.
    if s.is_nan() && c.is_nan() && mag == 0.0 { (0.0, 0.0) } else { (mag * c, mag * s) }
}

pub fn gcd(a: Value, b: Value) -> R {
    if let (Some(x), Some(y)) = (a.as_fixnum(), b.as_fixnum()) {
        return Ok(Value::int(x.gcd(&y)));
    }
    integer_pair("gcd", a, b, |x, y| x.gcd(&y))
}

pub fn lcm(a: Value, b: Value) -> R {
    integer_pair("lcm", a, b, |x, y| x.lcm(&y))
}

/// Applies an operation on exact integers to two integers, the result
/// being inexact if either argument is.
fn integer_pair(subr: &'static str, a: Value, b: Value, op: fn(BigInt, BigInt) -> BigInt) -> R {
    if !(is_integer(a) && is_integer(b)) {
        return bad_args(subr, a, b, is_integer);
    }
    let exact = |v: Value| -> R<BigInt> { Ok(to_bigint(inexact_to_exact(v)?).expect("integer")) };
    let r = big_value(op(exact(a)?, exact(b)?));
    if is_exact(a) && is_exact(b) { Ok(r) } else { exact_to_inexact(r) }
}

pub fn numerator(v: Value) -> R {
    match v.view() {
        V::Int(_) | V::Big(_) => Ok(v),
        V::Ratio(r) => Ok(big_value(r.numer().clone())),
        V::Real(f) if f == f.floor() => Ok(v),
        V::Real(_) => exact_to_inexact(numerator(inexact_to_exact(v)?)?),
        _ => bad_arg("numerator", v),
    }
}

pub fn denominator(v: Value) -> R {
    match v.view() {
        V::Int(_) | V::Big(_) => Ok(Value::fixnum(1)),
        V::Ratio(r) => Ok(big_value(r.denom().clone())),
        V::Real(f) if f == f.floor() => Ok(Value::real(1.0)),
        V::Real(_) => exact_to_inexact(denominator(inexact_to_exact(v)?)?),
        _ => bad_arg("denominator", v),
    }
}

/// The simplest rational in the closed interval `[lo, hi]`, `0 < lo <= hi`.
fn simplest_rational(lo: &BigRational, hi: &BigRational) -> BigRational {
    let fl = lo.floor();
    if &fl == lo {
        fl
    } else if fl < hi.floor() {
        fl + BigRational::one()
    } else {
        let rest = simplest_rational(&(hi - &fl).recip(), &(lo - &fl).recip());
        fl + rest.recip()
    }
}

pub fn rationalize(x: Value, eps: Value) -> R {
    if !is_real(x) {
        return error::wrong_type_expecting("rationalize", 1, "real", x);
    }
    if !is_real(eps) {
        return error::wrong_type_expecting("rationalize", 2, "real", eps);
    }
    if !(is_exact(x) && is_exact(eps)) {
        let finite = |v: Value| is_exact(v) || to_f64(v).is_some_and(f64::is_finite);
        if !finite(eps) {
            let nan = to_f64(eps).is_some_and(f64::is_nan);
            return Ok(Value::real(if !nan && finite(x) { 0.0 } else { f64::NAN }));
        }
        if !finite(x) {
            return Ok(x);
        }
        return exact_to_inexact(rationalize(inexact_to_exact(x)?, inexact_to_exact(eps)?)?);
    }
    let (Some(xn), Some(en)) = (Num::from_value(x), Num::from_value(eps)) else { unreachable!("exact") };
    let (x, eps) = (xn.to_rat(), en.to_rat().abs());
    let (lo, hi) = (&x - &eps, &x + &eps);
    let r = if lo.is_positive() {
        simplest_rational(&lo, &hi)
    } else if hi.is_negative() {
        -simplest_rational(&-hi, &-lo)
    } else {
        BigRational::zero()
    };
    Ok(Num::Rat(r).into_value())
}

pub fn exact_integer_sqrt(v: Value) -> R<(Value, Value)> {
    match to_bigint(v) {
        Some(n) if !n.is_negative() => {
            let s = n.sqrt();
            let r = &n - &s * &s;
            Ok((big_value(s), big_value(r)))
        }
        _ => error::wrong_type_expecting("exact-integer-sqrt", 1, "exact non-negative integer", v),
    }
}

// ---- bit operations -----------------------------------------------------------

/// `logand`, `logior` or `logxor` of two exact integers.
pub fn logop(subr: &'static str, a: Value, b: Value, op: fn(&BigInt, &BigInt) -> BigInt, fix: fn(i64, i64) -> i64) -> R {
    if let (Some(x), Some(y)) = (a.as_fixnum(), b.as_fixnum()) {
        return Ok(Value::int(fix(x, y)));
    }
    match (to_bigint(a), to_bigint(b)) {
        (Some(x), Some(y)) => Ok(big_value(op(&x, &y))),
        _ => bad_args(subr, a, b, is_exact_integer),
    }
}

/// `logtest`.  For bignum arguments libguile 3.0 returns the negation of
/// the correct answer, and so do we.
pub fn logtest(a: Value, b: Value) -> R<bool> {
    if let (Some(x), Some(y)) = (guile_fixnum(a), guile_fixnum(b)) {
        return Ok(x & y != 0);
    }
    match (to_bigint(a), to_bigint(b)) {
        (Some(x), Some(y)) => Ok((x & y).is_zero()),
        _ => Ok(bad_args("logtest", a, b, is_exact_integer)?.is_true()),
    }
}

/// libguile's `scm_to_ulong` for a count or index argument.
fn ulong_arg(v: Value) -> R<u64> {
    match to_bigint(v) {
        Some(n) => match n.to_u64() {
            Some(u) => Ok(u),
            None => error::value_out_of_range(Value::fixnum(0), big_value(BigInt::from(u64::MAX)), v),
        },
        None => error::wrong_type_no_subr("exact integer", v),
    }
}

fn integer_arg(subr: &'static str, pos: usize, v: Value) -> R<BigInt> {
    match to_bigint(v) {
        Some(n) => Ok(n),
        None => error::wrong_type(subr, pos, v),
    }
}

pub fn logbit(index: Value, n: Value) -> R<bool> {
    let i = ulong_arg(index)?;
    let n = integer_arg("logbit?", 2, n)?;
    Ok(if i > n.bits() { n.is_negative() } else { n.bit(i) })
}

pub fn logcount(v: Value) -> R {
    let n = integer_arg("logcount", 1, v)?;
    let m = if n.is_negative() { -n - 1 } else { n };
    Ok(Value::int(m.magnitude().count_ones() as i64))
}

pub fn integer_length(v: Value) -> R {
    let n = integer_arg("integer-length", 1, v)?;
    let m = if n.is_negative() { -n - 1 } else { n };
    Ok(Value::int(m.bits() as i64))
}

pub fn ash(n: Value, count: Value) -> R {
    // libguile converts the count before it looks at `n`.
    if !ordered("<", count, Value::fixnum(0), |o| o == Ordering::Less)? {
        let c = ulong_arg(count)?;
        let x = integer_arg("ash", 1, n)?;
        if x.is_zero() || c == 0 {
            return Ok(n);
        }
        if c >= 1 << 32 {
            return error::numerical_overflow("ash");
        }
        Ok(big_value(x << c))
    } else {
        let c = ulong_arg(negate(count)?)?;
        let x = integer_arg("ash", 1, n)?;
        if c > x.bits() {
            return Ok(Value::fixnum(if x.is_negative() { -1 } else { 0 }));
        }
        Ok(big_value(x >> c))
    }
}

/// `n * 2^count` rounded to the nearest integer, ties to even.
pub fn round_ash(n: Value, count: Value) -> R {
    let x = integer_arg("round-ash", 1, n)?;
    let c = integer_arg("round-ash", 2, count)?;
    if !c.is_negative() {
        if x.is_zero() || c.is_zero() {
            return Ok(n);
        }
        return match c.to_u64() {
            Some(c) if c < 1 << 32 => Ok(big_value(x << c)),
            _ => error::numerical_overflow("round-ash"),
        };
    }
    match (-c).to_u64() {
        Some(c) if c <= x.bits() + 1 => Ok(big_value(round_shift_right(&x, c))),
        _ => Ok(Value::fixnum(0)),
    }
}

/// `(modulo (expt n k) m)`, with a modular inverse for negative `k`.
pub fn modulo_expt(n: Value, k: Value, m: Value) -> R {
    let n = integer_arg("modulo-expt", 1, n)?;
    let k = integer_arg("modulo-expt", 2, k)?;
    let m = integer_arg("modulo-expt", 3, m)?;
    if m.is_zero() {
        return error::numerical_overflow("modulo-expt");
    }
    let modulus = m.abs();
    let (base, k) = if k.is_negative() {
        match n.modinv(&modulus) {
            Some(inv) => (inv, -k),
            None => return error::numerical_overflow("modulo-expt"),
        }
    } else {
        (n, k)
    };
    let r = base.modpow(&k, &modulus);
    Ok(big_value(if m.is_negative() && !r.is_zero() { r + m } else { r }))
}

pub fn bit_extract(n: Value, start: Value, end: Value) -> R {
    let x = integer_arg("bit-extract", 1, n)?;
    let s = ulong_arg(start)?;
    let e = ulong_arg(end)?;
    if e < s {
        return error::out_of_range("bit-extract", 3, end);
    }
    let mask = (BigInt::one() << (e - s)) - 1;
    Ok(big_value((x >> s) & mask))
}
