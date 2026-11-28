//! Musical time: a main part and a grace part (lily/moment.cc).

use std::cmp::Ordering;
use std::fmt;
use std::ops::{Add, AddAssign, Div, Mul, Neg, Sub, SubAssign};

use lilypot_scheme::{Object, R, Value, number, prim};

use crate::rational::Rational;
use crate::scm::{assert_smob, assert_type, from_rational, is_integer, is_rational, to_i64, to_rational};
use crate::smob_predicate;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Moment {
    pub main_part: Rational,
    pub grace_part: Rational,
}

impl Moment {
    pub const ZERO: Moment = Moment { main_part: Rational::ZERO, grace_part: Rational::ZERO };
    pub const INFINITY: Moment = Moment { main_part: Rational::INFINITY, grace_part: Rational::ZERO };

    pub fn new(main_part: Rational, grace_part: Rational) -> Moment {
        Moment { main_part, grace_part }
    }

    pub fn from_main(main_part: Rational) -> Moment {
        Moment { main_part, grace_part: Rational::ZERO }
    }

    pub fn is_zero(self) -> bool {
        self.main_part.is_zero() && self.grace_part.is_zero()
    }

    pub fn compare(self, other: Moment) -> Ordering {
        self.main_part.compare(other.main_part).then_with(|| self.grace_part.compare(other.grace_part))
    }

    /// Wraps a copy as a Scheme object (`smobbed_copy`).
    pub fn to_value(self) -> Value {
        Value::foreign(self)
    }

    /// `from_scm<Moment> (s, fallback)`.
    pub fn from_value(v: Value, fallback: Moment) -> Moment {
        v.downcast::<Moment>().copied().unwrap_or(fallback)
    }
}

impl PartialOrd for Moment {
    fn partial_cmp(&self, other: &Moment) -> Option<Ordering> {
        Some(self.compare(*other))
    }
}

impl From<Rational> for Moment {
    fn from(r: Rational) -> Moment {
        Moment::from_main(r)
    }
}

impl Neg for Moment {
    type Output = Moment;
    fn neg(self) -> Moment {
        Moment { main_part: -self.main_part, grace_part: -self.grace_part }
    }
}

impl AddAssign for Moment {
    fn add_assign(&mut self, m: Moment) {
        self.main_part += m.main_part;
        self.grace_part += m.grace_part;
    }
}

impl SubAssign for Moment {
    fn sub_assign(&mut self, m: Moment) {
        self.main_part -= m.main_part;
        self.grace_part -= m.grace_part;
    }
}

impl Add for Moment {
    type Output = Moment;
    fn add(mut self, m: Moment) -> Moment {
        self += m;
        self
    }
}

impl Sub for Moment {
    type Output = Moment;
    fn sub(mut self, m: Moment) -> Moment {
        self -= m;
        self
    }
}

/// Adding a rational affects the main part only.
impl Add<Rational> for Moment {
    type Output = Moment;
    fn add(self, r: Rational) -> Moment {
        Moment { main_part: self.main_part + r, ..self }
    }
}

impl Sub<Rational> for Moment {
    type Output = Moment;
    fn sub(self, r: Rational) -> Moment {
        Moment { main_part: self.main_part - r, ..self }
    }
}

/// Scaling affects both parts.
impl Mul<Rational> for Moment {
    type Output = Moment;
    fn mul(self, r: Rational) -> Moment {
        Moment { main_part: self.main_part * r, grace_part: self.grace_part * r }
    }
}

impl Div<Rational> for Moment {
    type Output = Moment;
    fn div(self, r: Rational) -> Moment {
        Moment { main_part: self.main_part / r, grace_part: self.grace_part / r }
    }
}

impl fmt::Display for Moment {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.main_part)?;
        if !self.grace_part.is_zero() {
            write!(f, "G{}", self.grace_part)?;
        }
        Ok(())
    }
}

impl Object for Moment {
    fn type_name(&self) -> &'static str {
        "Moment"
    }
    fn print(&self, out: &mut String, _write: bool) {
        out.push_str(&format!("#<Mom {self}>"));
    }
    fn equal(&self, other: Value) -> bool {
        other.downcast::<Moment>().is_some_and(|m| m == self)
    }
}

fn moment_arg(subr: &str, pos: usize, v: Value) -> R<Moment> {
    assert_smob::<Moment>(subr, pos, v, "Moment").copied()
}

fn make_moment(a: &[Value]) -> R {
    const SUBR: &str = "ly_make_moment";
    let arg = |i: usize| a.get(i).copied().filter(|v| !v.is_undefined());
    let m = a[0];
    assert_type(is_rational(m), SUBR, 1, m, "rational")?;
    let Some(g) = arg(1) else { return Ok(Moment::from_main(to_rational(m)).to_value()) };
    let Some(gn) = arg(2) else {
        assert_type(is_rational(g), SUBR, 2, g, "rational")?;
        // A positive second argument can only be a denominator.
        if number::sign(g) == Some(1) {
            assert_type(is_integer(m), SUBR, 1, m, "integer")?;
            assert_type(is_integer(g), SUBR, 2, g, "integer")?;
            return Ok(Moment::from_main(Rational::new(to_i64(m), to_i64(g))).to_value());
        }
        return Ok(Moment::new(to_rational(m), to_rational(g)).to_value());
    };
    assert_type(is_integer(m), SUBR, 1, m, "integer")?;
    assert_type(is_integer(g), SUBR, 2, g, "integer")?;
    assert_type(is_integer(gn), SUBR, 3, gn, "integer")?;
    let grace_den = match arg(3) {
        Some(gd) => {
            assert_type(is_integer(gd), SUBR, 4, gd, "integer")?;
            to_i64(gd)
        }
        None => 1,
    };
    Ok(Moment::new(Rational::new(to_i64(m), to_i64(g)), Rational::new(to_i64(gn), grace_den)).to_value())
}

pub(crate) fn init() {
    smob_predicate!("ly:moment?", Moment);
    prim!("ly:make-moment", 1, 3, false, make_moment);
    prim!("ly:moment-sub", 2, 0, false, |a| {
        Ok((moment_arg("ly_moment_sub", 1, a[0])? - moment_arg("ly_moment_sub", 2, a[1])?).to_value())
    });
    prim!("ly:moment-add", 2, 0, false, |a| {
        Ok((moment_arg("ly_moment_add", 1, a[0])? + moment_arg("ly_moment_add", 2, a[1])?).to_value())
    });
    prim!("ly:moment-mul", 2, 0, false, |a| {
        let m = moment_arg("ly_moment_mul", 1, a[0])?;
        if let Some(other) = a[1].downcast::<Moment>() {
            return Ok((m * other.main_part).to_value());
        }
        assert_type(is_rational(a[1]), "ly_moment_mul", 2, a[1], "rational")?;
        Ok((m * to_rational(a[1])).to_value())
    });
    prim!("ly:moment-div", 2, 0, false, |a| {
        let m = moment_arg("ly_moment_div", 1, a[0])?;
        if let Some(other) = a[1].downcast::<Moment>() {
            return Ok((m / other.main_part).to_value());
        }
        assert_type(is_rational(a[1]), "ly_moment_div", 2, a[1], "rational")?;
        Ok((m / to_rational(a[1])).to_value())
    });
    prim!("ly:moment-mod", 2, 0, false, |a| {
        let m = moment_arg("ly_moment_mod", 1, a[0])?;
        let d = moment_arg("ly_moment_mod", 2, a[1])?;
        Ok(Moment::new(m.main_part % d.main_part, m.grace_part % d.main_part).to_value())
    });
    prim!("ly:moment-grace", 1, 0, false, |a| Ok(from_rational(moment_arg("ly_moment_grace", 1, a[0])?.grace_part)));
    prim!("ly:moment-grace-numerator", 1, 0, false, |a| {
        Ok(Value::int(moment_arg("ly_moment_grace_numerator", 1, a[0])?.grace_part.numerator()))
    });
    prim!("ly:moment-grace-denominator", 1, 0, false, |a| {
        Ok(Value::int(moment_arg("ly_moment_grace_denominator", 1, a[0])?.grace_part.denominator()))
    });
    prim!("ly:moment-main", 1, 0, false, |a| Ok(from_rational(moment_arg("ly_moment_main", 1, a[0])?.main_part)));
    prim!("ly:moment-main-numerator", 1, 0, false, |a| {
        Ok(Value::int(moment_arg("ly_moment_main_numerator", 1, a[0])?.main_part.numerator()))
    });
    prim!("ly:moment-main-denominator", 1, 0, false, |a| {
        Ok(Value::int(moment_arg("ly_moment_main_denominator", 1, a[0])?.main_part.denominator()))
    });
    prim!("ly:moment<?", 2, 0, false, |a| {
        Ok(Value::bool(moment_arg("ly_moment_less_p", 1, a[0])? < moment_arg("ly_moment_less_p", 2, a[1])?))
    });
}
