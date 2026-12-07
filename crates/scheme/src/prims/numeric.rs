//! Numeric procedures.

use std::cmp::Ordering;

use num_bigint::BigInt;

use crate::error::{self, R};
use crate::number::{self, DivKind, DivPart, IntDiv, Rounding};
use crate::prim;
use crate::prims::{opt_arg, string_arg};
use crate::value::{V, Value};

fn fold(a: &[Value], unit: Value, op: impl Fn(Value, Value) -> R) -> R {
  match a {
    [] => Ok(unit),
    [first, rest @ ..] => {
      let mut acc = *first;
      for v in rest {
        acc = op(acc, *v)?;
      }
      Ok(acc)
    }
  }
}

/// `<` and friends; like Guile, a single argument is not checked.
fn compare_chain(
  subr: &'static str,
  a: &[Value],
  ok: fn(Ordering) -> bool,
) -> R {
  for pair in a.windows(2) {
    if !number::ordered(subr, pair[0], pair[1], ok)? {
      return Ok(Value::FALSE);
    }
  }
  Ok(Value::TRUE)
}

fn num_eq_chain(a: &[Value]) -> R {
  for pair in a.windows(2) {
    if !number::num_eq(pair[0], pair[1])? {
      return Ok(Value::FALSE);
    }
  }
  Ok(Value::TRUE)
}

/// `max` or `min`: a single argument must be real.
fn extremum(subr: &'static str, a: &[Value], want: Ordering) -> R {
  if a.len() == 1 && !number::is_real(a[0]) {
    return number::bad_arg(subr, a[0]);
  }
  fold(a, Value::FALSE, |x, y| number::extremum(subr, x, y, want))
}

/// `logand`, `logior` and `logxor`; a single argument is returned if it is
/// a number.
fn bitop(
  subr: &'static str,
  a: &[Value],
  unit: i64,
  op: fn(&BigInt, &BigInt) -> BigInt,
  fix: fn(i64, i64) -> i64,
) -> R {
  if a.len() == 1 && !number::is_number(a[0]) {
    return number::bad_arg(subr, a[0]);
  }
  fold(a, Value::fixnum(unit), |x, y| {
    number::logop(subr, x, y, op, fix)
  })
}

fn real_predicate(subr: &'static str, v: Value, f: fn(f64) -> bool) -> R {
  match v.view() {
    V::Real(x) => Ok(Value::bool(f(x))),
    _ if number::is_real(v) => Ok(Value::bool(f(0.0))),
    _ => number::bad_arg(subr, v),
  }
}

fn radix_arg(a: &[Value], idx: usize) -> R<u32> {
  let Some(r) = opt_arg(a, idx) else {
    return Ok(10);
  };
  match r.as_fixnum() {
    Some(n) if (2..=36).contains(&n) => Ok(n as u32),
    _ if number::is_exact_integer(r) => {
      error::value_out_of_range(Value::fixnum(2), Value::fixnum(36), r)
    }
    _ => error::wrong_type_no_subr("exact integer", r),
  }
}

fn values2((a, b): (Value, Value)) -> Value {
  Value::values(&[a, b])
}

pub(crate) fn init() {
  prim!("+", 0, 0, true, |a| if a.len() == 1 {
    number::unary_identity("+", a[0])
  } else {
    fold(a, Value::fixnum(0), number::add)
  });
  prim!("*", 0, 0, true, |a| if a.len() == 1 {
    number::unary_identity("*", a[0])
  } else {
    fold(a, Value::fixnum(1), number::mul)
  });
  prim!("-", 1, 0, true, |a| if a.len() == 1 {
    number::negate(a[0])
  } else {
    fold(a, Value::fixnum(0), number::sub)
  });
  prim!("/", 1, 0, true, |a| if a.len() == 1 {
    number::invert(a[0])
  } else {
    fold(a, Value::fixnum(1), number::div)
  });
  prim!("=", 1, 0, true, |a| num_eq_chain(a));
  prim!("<", 1, 0, true, |a| compare_chain("<", a, |o| o
    == Ordering::Less));
  prim!(">", 1, 0, true, |a| compare_chain(">", a, |o| o
    == Ordering::Greater));
  prim!("<=", 1, 0, true, |a| compare_chain("<=", a, |o| o
    != Ordering::Greater));
  prim!(">=", 1, 0, true, |a| compare_chain(">=", a, |o| o
    != Ordering::Less));
  prim!("1+", 1, 0, false, |a| number::add(a[0], Value::fixnum(1)));
  prim!("1-", 1, 0, false, |a| number::sub(a[0], Value::fixnum(1)));
  prim!("max", 1, 0, true, |a| extremum("max", a, Ordering::Greater));
  prim!("min", 1, 0, true, |a| extremum("min", a, Ordering::Less));
  prim!("abs", 1, 0, false, |a| number::abs(a[0]));
  prim!("magnitude", 1, 0, false, |a| number::magnitude(a[0]));

  prim!("number?", 1, 0, false, |a| Ok(Value::bool(
    number::is_number(a[0])
  )));
  prim!("complex?", 1, 0, false, |a| Ok(Value::bool(
    number::is_number(a[0])
  )));
  prim!("real?", 1, 0, false, |a| Ok(Value::bool(number::is_real(
    a[0]
  ))));
  prim!("rational?", 1, 0, false, |a| Ok(Value::bool(
    number::is_rational(a[0])
  )));
  prim!("integer?", 1, 0, false, |a| Ok(Value::bool(
    number::is_integer(a[0])
  )));
  prim!("exact?", 1, 0, false, |a| {
    if !number::is_number(a[0]) {
      return error::wrong_type("exact?", 1, a[0]);
    }
    Ok(Value::bool(number::is_exact(a[0])))
  });
  prim!("inexact?", 1, 0, false, |a| {
    if !number::is_number(a[0]) {
      return error::wrong_type("inexact?", 1, a[0]);
    }
    Ok(Value::bool(!number::is_exact(a[0])))
  });
  prim!("exact-integer?", 1, 0, false, |a| Ok(Value::bool(
    number::is_exact_integer(a[0])
  )));
  // Exact numbers are finite.
  prim!("nan?", 1, 0, false, |a| real_predicate(
    "nan?",
    a[0],
    f64::is_nan
  ));
  prim!("inf?", 1, 0, false, |a| real_predicate(
    "inf?",
    a[0],
    f64::is_infinite
  ));
  prim!("finite?", 1, 0, false, |a| real_predicate(
    "finite?",
    a[0],
    f64::is_finite
  ));
  prim!("zero?", 1, 0, false, |a| {
    if !number::is_number(a[0]) {
      return number::bad_arg("zero?", a[0]);
    }
    Ok(Value::bool(number::is_zero(a[0])))
  });
  prim!("positive?", 1, 0, false, |a| {
    if !number::is_real(a[0]) {
      return number::bad_arg("positive?", a[0]);
    }
    Ok(Value::bool(number::sign(a[0]) == Some(1)))
  });
  prim!("negative?", 1, 0, false, |a| {
    if !number::is_real(a[0]) {
      return number::bad_arg("negative?", a[0]);
    }
    Ok(Value::bool(number::sign(a[0]) == Some(-1)))
  });
  prim!("odd?", 1, 0, false, |a| Ok(Value::bool(number::parity(
    "odd?", a[0], true
  )?)));
  prim!("even?", 1, 0, false, |a| Ok(Value::bool(number::parity(
    "even?", a[0], false
  )?)));

  prim!("quotient", 2, 0, false, |a| number::int_div(
    "quotient",
    IntDiv::Quotient,
    a[0],
    a[1]
  ));
  prim!("remainder", 2, 0, false, |a| number::int_div(
    "remainder",
    IntDiv::Remainder,
    a[0],
    a[1]
  ));
  prim!("modulo", 2, 0, false, |a| number::int_div(
    "modulo",
    IntDiv::Modulo,
    a[0],
    a[1]
  ));
  macro_rules! division {
    ($kind:expr, $q:literal, $r:literal, $both:literal) => {
      prim!($q, 2, 0, false, |a| Ok(
        number::divide($kind, DivPart::Quotient, a[0], a[1])?.0
      ));
      prim!($r, 2, 0, false, |a| Ok(
        number::divide($kind, DivPart::Remainder, a[0], a[1])?.1
      ));
      prim!($both, 2, 0, false, |a| Ok(values2(number::divide(
        $kind,
        DivPart::Both,
        a[0],
        a[1]
      )?)));
    };
  }
  division!(
    DivKind::Floor,
    "floor-quotient",
    "floor-remainder",
    "floor/"
  );
  division!(
    DivKind::Ceiling,
    "ceiling-quotient",
    "ceiling-remainder",
    "ceiling/"
  );
  division!(
    DivKind::Truncate,
    "truncate-quotient",
    "truncate-remainder",
    "truncate/"
  );
  division!(
    DivKind::Round,
    "round-quotient",
    "round-remainder",
    "round/"
  );
  division!(
    DivKind::Centered,
    "centered-quotient",
    "centered-remainder",
    "centered/"
  );
  prim!("euclidean-quotient", 2, 0, false, |a| Ok(
    number::euclidean(DivPart::Quotient, a[0], a[1])?.0
  ));
  prim!("euclidean-remainder", 2, 0, false, |a| Ok(
    number::euclidean(DivPart::Remainder, a[0], a[1])?.1
  ));
  prim!("euclidean/", 2, 0, false, |a| Ok(values2(
    number::euclidean(DivPart::Both, a[0], a[1])?
  )));

  prim!("gcd", 0, 0, true, |a| if a.len() == 1 {
    number::abs(a[0])
  } else {
    fold(a, Value::fixnum(0), number::gcd)
  });
  prim!("lcm", 0, 0, true, |a| if a.len() == 1 {
    number::abs(a[0])
  } else {
    fold(a, Value::fixnum(1), number::lcm)
  });
  prim!("numerator", 1, 0, false, |a| number::numerator(a[0]));
  prim!("denominator", 1, 0, false, |a| number::denominator(a[0]));
  prim!("rationalize", 2, 0, false, |a| number::rationalize(
    a[0], a[1]
  ));

  prim!("floor", 1, 0, false, |a| number::round(
    "floor",
    a[0],
    Rounding::Floor
  ));
  prim!("ceiling", 1, 0, false, |a| number::round(
    "ceiling",
    a[0],
    Rounding::Ceiling
  ));
  prim!("truncate", 1, 0, false, |a| number::round(
    "truncate",
    a[0],
    Rounding::Truncate
  ));
  prim!("round", 1, 0, false, |a| number::round(
    "round",
    a[0],
    Rounding::Round
  ));
  prim!("exact->inexact", 1, 0, false, |a| number::exact_to_inexact(
    a[0]
  ));
  prim!("inexact", 1, 0, false, |a| number::exact_to_inexact(a[0]));
  prim!("inexact->exact", 1, 0, false, |a| number::inexact_to_exact(
    a[0]
  ));
  prim!("exact", 1, 0, false, |a| number::inexact_to_exact(a[0]));

  prim!("expt", 2, 0, false, |a| number::expt(a[0], a[1]));
  prim!("integer-expt", 2, 0, false, |a| number::integer_expt(
    a[0], a[1]
  ));
  prim!("sqrt", 1, 0, false, |a| number::sqrt(a[0]));
  prim!("exact-integer-sqrt", 1, 0, false, |a| Ok(values2(
    number::exact_integer_sqrt(a[0])?
  )));
  prim!("exp", 1, 0, false, |a| number::exp(a[0]));
  prim!("log", 1, 0, false, |a| number::log(a[0]));
  prim!("log10", 1, 0, false, |a| number::log10(a[0]));
  prim!("sin", 1, 0, false, |a| number::sin(a[0]));
  prim!("cos", 1, 0, false, |a| number::cos(a[0]));
  prim!("tan", 1, 0, false, |a| number::tan(a[0]));
  prim!("asin", 1, 0, false, |a| number::asin(a[0]));
  prim!("acos", 1, 0, false, |a| number::acos(a[0]));
  prim!("atan", 1, 1, false, |a| match opt_arg(a, 1) {
    Some(x) => number::atan2(a[0], x),
    None => number::atan(a[0]),
  });
  prim!("sinh", 1, 0, false, |a| number::sinh(a[0]));
  prim!("cosh", 1, 0, false, |a| number::cosh(a[0]));
  prim!("tanh", 1, 0, false, |a| number::tanh(a[0]));
  prim!("asinh", 1, 0, false, |a| number::asinh(a[0]));
  prim!("acosh", 1, 0, false, |a| number::acosh(a[0]));
  prim!("atanh", 1, 0, false, |a| number::atanh(a[0]));

  prim!("number->string", 1, 1, false, |a| {
    let radix = radix_arg(a, 1)?;
    match number::to_string_radix(a[0], radix) {
      Some(s) => Ok(Value::string(s)),
      None => error::wrong_type("number->string", 1, a[0]),
    }
  });
  prim!("string->number", 1, 1, false, |a| {
    let s = string_arg("string->number", 1, a[0])?;
    let radix = match opt_arg(a, 1) {
      None => 10,
      Some(r) => {
        match number::to_i64(r).filter(|_| number::is_exact_integer(r)) {
          Some(n) if (2..=i32::MAX as i64).contains(&n) => n as u32,
          Some(_) => {
            return error::value_out_of_range(
              Value::fixnum(2),
              Value::fixnum(i32::MAX as i64),
              r,
            );
          }
          None if number::is_exact_integer(r) => {
            return error::value_out_of_range(
              Value::fixnum(2),
              Value::fixnum(i32::MAX as i64),
              r,
            );
          }
          None => return error::wrong_type_no_subr("exact integer", r),
        }
      }
    };
    Ok(number::read_number(&s, radix)?.unwrap_or(Value::FALSE))
  });

  prim!("make-rectangular", 2, 0, false, |a| {
    for (i, &v) in a.iter().enumerate() {
      if !number::is_real(v) {
        return error::wrong_type_expecting(
          "make-rectangular",
          i + 1,
          "real",
          v,
        );
      }
    }
    if a[1].as_fixnum() == Some(0) {
      return Ok(a[0]);
    }
    Ok(number::complex(
      number::to_f64(a[0]).expect("real"),
      number::to_f64(a[1]).expect("real"),
    ))
  });
  prim!("make-polar", 2, 0, false, |a| {
    for (i, &v) in a.iter().enumerate() {
      if !number::is_real(v) {
        return error::wrong_type_expecting("make-polar", i + 1, "real", v);
      }
    }
    Ok(number::make_polar(a[0], a[1]))
  });
  prim!("real-part", 1, 0, false, |a| match a[0].view() {
    V::Complex(c) => Ok(Value::real(c.re)),
    _ if number::is_real(a[0]) => Ok(a[0]),
    _ => number::bad_arg("real-part", a[0]),
  });
  prim!("imag-part", 1, 0, false, |a| match a[0].view() {
    V::Complex(c) => Ok(Value::real(c.im)),
    _ if number::is_real(a[0]) => Ok(Value::fixnum(0)),
    _ => number::bad_arg("imag-part", a[0]),
  });
  prim!("angle", 1, 0, false, |a| number::angle(a[0]));

  prim!("logand", 0, 0, true, |a| bitop(
    "logand",
    a,
    -1,
    |x, y| x & y,
    |x, y| x & y
  ));
  prim!("logior", 0, 0, true, |a| bitop(
    "logior",
    a,
    0,
    |x, y| x | y,
    |x, y| x | y
  ));
  prim!("logxor", 0, 0, true, |a| bitop(
    "logxor",
    a,
    0,
    |x, y| x ^ y,
    |x, y| x ^ y
  ));
  prim!("lognot", 1, 0, false, |a| number::logop(
    "logxor",
    a[0],
    Value::fixnum(-1),
    |x, y| x ^ y,
    |x, y| x ^ y
  ));
  prim!("logtest", 2, 0, false, |a| Ok(Value::bool(
    number::logtest(a[0], a[1])?
  )));
  prim!("logbit?", 2, 0, false, |a| Ok(Value::bool(number::logbit(
    a[0], a[1]
  )?)));
  prim!("logcount", 1, 0, false, |a| number::logcount(a[0]));
  prim!("integer-length", 1, 0, false, |a| number::integer_length(
    a[0]
  ));
  prim!("ash", 2, 0, false, |a| number::ash(a[0], a[1]));
  prim!("round-ash", 2, 0, false, |a| number::round_ash(a[0], a[1]));
  prim!("modulo-expt", 3, 0, false, |a| number::modulo_expt(
    a[0], a[1], a[2]
  ));
  prim!("bit-extract", 3, 0, false, |a| number::bit_extract(
    a[0], a[1], a[2]
  ));
}
