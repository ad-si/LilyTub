//! Printing and parsing of numbers.

use num_bigint::BigInt;
use num_integer::Integer;
use num_rational::BigRational;
use num_traits::{One, ToPrimitive, Zero};

use super::Num;
use crate::error::{self, R};
use crate::value::{V, Value};

// ---- printing ---------------------------------------------------------------

/// Formats a flonum the way Guile's `number->string` does.
pub fn format_f64(f: f64) -> String {
    format_f64_radix(f, 10)
}

fn format_f64_radix(f: f64, radix: u32) -> String {
    if f.is_nan() {
        return "+nan.0".to_owned();
    }
    if f.is_infinite() {
        return if f > 0.0 { "+inf.0" } else { "-inf.0" }.to_owned();
    }
    let sign = if f.is_sign_negative() { "-" } else { "" };
    if f == 0.0 {
        return format!("{sign}0.0");
    }
    let (digits, exp) = shortest_digits(f.abs(), radix);
    layout(sign, &digits, exp, radix)
}

/// Shortest digits in `radix` that read back as `v > 0`, with the exponent
/// of the first digit: libguile's `idbl2str`, which uses Burger and
/// Dybvig's free-format algorithm.
fn shortest_digits(v: f64, radix: u32) -> (String, i64) {
    let bits = v.to_bits();
    let biased = ((bits >> 52) & 0x7ff) as i64;
    let fraction = bits & ((1 << 52) - 1);
    let (f, e) = if biased == 0 { (fraction, -1074) } else { (fraction | (1 << 52), biased - 1075) };
    let even = f % 2 == 0;
    let hidden = f == 1 << 52;
    let f = BigInt::from(f);
    let one = BigInt::one();
    let (mut r, mut s, mut m_plus, mut m_minus);
    if e < 0 {
        m_minus = one.clone();
        if !hidden || e == -1074 {
            m_plus = one.clone();
            r = &f << 1;
            s = &one << (1 - e) as u64;
        } else {
            m_plus = BigInt::from(2);
            r = &f << 2;
            s = &one << (2 - e) as u64;
        }
    } else {
        m_minus = &one << e as u64;
        if !hidden {
            m_plus = m_minus.clone();
            r = &f << (1 + e) as u64;
            s = BigInt::from(2);
        } else {
            m_plus = &m_minus << 1;
            r = &f << (2 + e) as u64;
            s = BigInt::from(4);
        }
    }
    // The comparisons are strict for odd mantissas.
    let reaches = |a: &BigInt, b: &BigInt| if even { a >= b } else { a > b };
    let mut k: i64 = 0;
    let mut hi = &r + &m_plus;
    while reaches(&hi, &s) {
        s *= radix;
        k += 1;
    }
    if k == 0 {
        hi *= radix;
        while !reaches(&hi, &s) {
            r *= radix;
            m_plus *= radix;
            m_minus *= radix;
            hi *= radix;
            k -= 1;
        }
    }
    let mut digits = String::new();
    loop {
        m_plus *= radix;
        m_minus *= radix;
        r *= radix;
        let (q, rem) = r.div_mod_floor(&s);
        r = rem;
        let mut d = q.to_u32().expect("digit");
        let hi = &r + &m_plus;
        let end_low = if even { r <= m_minus } else { r < m_minus };
        let end_high = reaches(&hi, &s);
        if end_low || end_high {
            let twice = &r << 1;
            if end_high && (!end_low || if d % 2 == 0 { twice > s } else { twice >= s }) {
                d += 1;
            }
            digits.push(char::from_digit(d, radix).expect("digit"));
            break;
        }
        digits.push(char::from_digit(d, radix).expect("digit"));
    }
    (digits, k - 1)
}

/// Positional or scientific notation for the digits `d.ddd * radix^exp`.
fn layout(sign: &str, digits: &str, exp: i64, radix: u32) -> String {
    let ndigits = digits.len() as i64;
    let mut out = String::from(sign);
    if exp < -3 || (exp >= 7 && exp - ndigits >= 3) {
        out.push_str(&digits[..1]);
        out.push('.');
        out.push_str(if ndigits > 1 { &digits[1..] } else { "0" });
        out.push('e');
        out.push_str(&BigInt::from(exp).to_str_radix(radix));
    } else if exp < 0 {
        out.push_str("0.");
        for _ in 0..(-exp - 1) {
            out.push('0');
        }
        out.push_str(digits);
    } else {
        let int_len = (exp + 1) as usize;
        if digits.len() <= int_len {
            out.push_str(digits);
            for _ in digits.len()..int_len {
                out.push('0');
            }
            out.push_str(".0");
        } else {
            out.push_str(&digits[..int_len]);
            out.push('.');
            out.push_str(&digits[int_len..]);
        }
    }
    out
}

/// `number->string` with a radix in `2..=36`.
pub fn to_string_radix(v: Value, radix: u32) -> Option<String> {
    Some(match v.view() {
        V::Int(n) => {
            if radix == 10 {
                n.to_string()
            } else {
                BigInt::from(n).to_str_radix(radix)
            }
        }
        V::Big(b) => b.to_str_radix(radix),
        V::Ratio(r) => format!("{}/{}", r.numer().to_str_radix(radix), r.denom().to_str_radix(radix)),
        V::Real(f) => format_f64_radix(f, radix),
        V::Complex(c) => {
            let im = format_f64_radix(c.im, radix);
            let sep = if im.starts_with(['-', '+']) { "" } else { "+" };
            format!("{}{sep}{im}i", format_f64_radix(c.re, radix))
        }
        _ => return None,
    })
}

// ---- parsing ----------------------------------------------------------------
//
// A port of libguile's `scm_i_string_to_number` and its `mem2*` helpers.
// Decimals are read exactly and rounded once, and an exponent beyond the
// range of doubles is an error, not an infinity or zero.

/// Parses a numeric literal; `None` if `s` is not a number (or an error is
/// signalled for it).
pub fn parse(s: &str, default_radix: u32) -> Option<Value> {
    read_number(s, default_radix).ok().flatten()
}

/// `string->number`: `None` if `s` is not a number.
pub fn read_number(s: &str, default_radix: u32) -> R<Option<Value>> {
    if default_radix == 10
        && let Some(n) = plain_decimal(s)
    {
        return Ok(Some(n.into_value()));
    }
    let chars: Vec<char> = s.chars().collect();
    let mut idx = 0;
    let mut radix = None;
    let mut forced = Exactness::Unspecified;
    while idx + 2 < chars.len() && chars[idx] == '#' {
        match chars[idx + 1].to_ascii_lowercase() {
            c @ ('b' | 'd' | 'o' | 'x') => {
                if radix.is_some() {
                    return Ok(None);
                }
                radix = Some(match c {
                    'b' => 2,
                    'd' => 10,
                    'o' => 8,
                    _ => 16,
                });
            }
            c @ ('e' | 'i') => {
                if forced != Exactness::Unspecified {
                    return Ok(None);
                }
                forced = if c == 'e' { Exactness::Exact } else { Exactness::Inexact };
            }
            _ => return Ok(None),
        }
        idx += 2;
    }
    let reader = NumberReader { s: &chars, radix: radix.unwrap_or(default_radix), forced };
    Ok(reader.complex(idx)?.map(Num::into_value))
}

/// The common case of an integer of up to 18 digits or a decimal without
/// `#` digits and with a moderate exponent, which Rust parses the same way.
fn plain_decimal(s: &str) -> Option<Num> {
    let b = s.as_bytes();
    let mut i = usize::from(matches!(b.first(), Some(b'+' | b'-')));
    let digits = |i: &mut usize| {
        let start = *i;
        while b.get(*i).is_some_and(u8::is_ascii_digit) {
            *i += 1;
        }
        *i - start
    };
    let int_digits = digits(&mut i);
    if i == b.len() {
        return match int_digits {
            1..=18 => Some(Num::Int(s.parse().ok()?)),
            _ => None,
        };
    }
    let mut frac_digits = 0;
    if b[i] == b'.' {
        i += 1;
        frac_digits = digits(&mut i);
    }
    if int_digits + frac_digits == 0 {
        return None;
    }
    if matches!(b.get(i), Some(b'e' | b'E')) {
        i += 1;
        if matches!(b.get(i), Some(b'+' | b'-')) {
            i += 1;
        }
        if !matches!(digits(&mut i), 1..=3) || s[s.rfind(['e', 'E'])? + 1..].trim_start_matches('+').parse::<i64>().ok()?.abs() > MAX_EXP {
            return None;
        }
    }
    if i != b.len() {
        return None;
    }
    Some(Num::Real(s.parse().ok()?))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Exactness {
    Unspecified,
    Inexact,
    Exact,
}

struct NumberReader<'a> {
    s: &'a [char],
    radix: u32,
    forced: Exactness,
}

/// libguile's `char_decimal_value`; at least `radix` if `c` is no digit.
fn digit_value(c: char) -> u32 {
    if c.is_ascii_digit() {
        return c as u32 - '0' as u32;
    }
    let lower = c.to_lowercase().next().unwrap_or(c);
    if lower >= 'a' { lower as u32 - 'a' as u32 + 10 } else { u32::MAX }
}

fn negate(n: Num) -> Num {
    match n {
        Num::Int(i) => Num::Int(-i),
        Num::Big(b) => Num::Big(-b),
        Num::Rat(r) => Num::Rat(-r),
        Num::Real(f) => Num::Real(-f),
        Num::Cpx(re, im) => Num::Cpx(-re, -im),
    }
}

fn is_nan(n: &Num) -> bool {
    matches!(n, Num::Real(f) if f.is_nan())
}

fn is_exact_zero(n: &Num) -> bool {
    matches!(n, Num::Int(0))
}

/// `make-rectangular`: an exact zero imaginary part gives the real part.
fn rectangular(re: Num, im: Num) -> Num {
    if is_exact_zero(&im) { re } else { Num::Cpx(re.to_f64(), im.to_f64()) }
}

fn polar(mag: Num, ang: Num) -> Num {
    if is_exact_zero(&mag) {
        return Num::Int(0);
    }
    if is_exact_zero(&ang) {
        return mag;
    }
    let (re, im) = super::c_make_polar(mag.to_f64(), ang.to_f64());
    Num::Cpx(re, im)
}

fn integer(b: BigInt) -> Num {
    match b.to_i64() {
        Some(n) => Num::Int(n),
        None => Num::Big(b),
    }
}

impl NumberReader<'_> {
    fn at(&self, idx: usize) -> Option<char> {
        self.s.get(idx).copied()
    }

    fn at_lower(&self, idx: usize) -> Option<char> {
        self.at(idx).map(|c| c.to_ascii_lowercase())
    }

    /// `mem2uinteger`: digits, possibly followed by `#`s standing for
    /// unknown digits (which make the number inexact).
    fn uinteger(&self, idx: &mut usize, radix: u32, x: &mut Exactness) -> Option<BigInt> {
        let mut i = *idx;
        let first = digit_value(self.at(i)?);
        if first >= radix {
            return None;
        }
        i += 1;
        let mut digits = vec![first];
        let mut hash_seen = false;
        while let Some(c) = self.at(i) {
            let d = if c == '#' {
                hash_seen = true;
                0
            } else if hash_seen {
                break;
            } else {
                match digit_value(c) {
                    d if d < radix => d,
                    _ => break,
                }
            };
            digits.push(d);
            i += 1;
        }
        *idx = i;
        if hash_seen {
            *x = Exactness::Inexact;
        }
        let mut value = BigInt::zero();
        let mut chunk: u64 = 0;
        let mut scale: u64 = 1;
        for d in digits {
            match scale.checked_mul(radix as u64) {
                Some(s) => {
                    chunk = chunk * radix as u64 + d as u64;
                    scale = s;
                }
                None => {
                    value = value * scale + chunk;
                    chunk = d as u64;
                    scale = radix as u64;
                }
            }
        }
        Some(value * scale + chunk)
    }

    /// `mem2decimal_from_point`: the fraction and exponent of a decimal,
    /// whose integer part is `int_part`; the value is `mantissa * 10^exp`.
    fn decimal_from_point(&self, int_part: BigInt, idx: &mut usize, x: &mut Exactness) -> R<Option<(BigInt, i64)>> {
        let mut i = *idx;
        let mut xx = *x;
        let mut mantissa = int_part;
        let mut exp: i64 = 0;
        if i == self.s.len() {
            return Ok(Some((mantissa, exp)));
        }
        if self.at(i) == Some('.') {
            i += 1;
            while let Some(c) = self.at(i) {
                let d = if c.is_ascii_digit() {
                    if xx == Exactness::Inexact {
                        return Ok(None);
                    }
                    c as u32 - '0' as u32
                } else if c == '#' {
                    xx = Exactness::Inexact;
                    0
                } else {
                    break;
                };
                i += 1;
                mantissa = mantissa * 10u32 + d;
                exp -= 1;
            }
            xx = Exactness::Inexact;
        }
        if let Some('d' | 'e' | 'f' | 'l' | 's') = self.at_lower(i) {
            i += 1;
            let start = i;
            let sign = match self.at(i) {
                None => return Ok(None),
                Some('-') => {
                    i += 1;
                    -1
                }
                Some('+') => {
                    i += 1;
                    1
                }
                Some(_) => 1,
            };
            let Some(c) = self.at(i).filter(char::is_ascii_digit) else { return Ok(None) };
            i += 1;
            let mut exponent = (c as u32 - '0' as u32) as i64;
            while let Some(c) = self.at(i).filter(char::is_ascii_digit) {
                i += 1;
                if exponent <= MAX_EXP {
                    exponent = exponent * 10 + (c as u32 - '0' as u32) as i64;
                }
            }
            // DBL_MAX_10_EXP, and for small numbers DBL_DIG + 1 more.
            if exponent > if sign == 1 { MAX_EXP } else { MAX_EXP + 16 } {
                let text: String = self.s[start..i].iter().collect();
                let value = read_number(&text, 10)?.unwrap_or(Value::FALSE);
                return error::out_of_range_value("string->number", value);
            }
            exp += sign * exponent;
            xx = Exactness::Inexact;
        }
        *idx = i;
        if xx == Exactness::Inexact {
            *x = xx;
        }
        Ok(Some((mantissa, exp)))
    }

    /// `mem2ureal`: an unsigned real.
    fn ureal(&self, idx: &mut usize, allow_inf_or_nan: bool) -> R<Option<Num>> {
        let i = *idx;
        let mut implicit = Exactness::Exact;
        if i == self.s.len() {
            return Ok(None);
        }
        if allow_inf_or_nan && self.forced != Exactness::Exact && i + 5 <= self.s.len() {
            let lower = |k| self.at_lower(i + k).unwrap_or(' ');
            // libguile's `switch` falls through from `i` to `n`, so
            // "+ian.0" is a NaN too.
            if lower(0) == 'i' && lower(1) == 'n' && lower(2) == 'f' && self.at(i + 3) == Some('.') && self.at(i + 4) == Some('0') {
                *idx = i + 5;
                return Ok(Some(Num::Real(f64::INFINITY)));
            }
            if matches!(lower(0), 'i' | 'n') && lower(1) == 'a' && lower(2) == 'n' && self.at(i + 3) == Some('.') {
                let mut j = i + 4;
                if self.uinteger(&mut j, 10, &mut implicit).is_none_or(|n| !n.is_zero()) {
                    return Ok(None);
                }
                *idx = j;
                return Ok(Some(Num::Real(f64::NAN)));
            }
        }
        let value = if self.at(i) == Some('.') {
            if self.radix != 10 || !self.at(i + 1).is_some_and(|c| c.is_ascii_digit()) {
                return Ok(None);
            }
            match self.decimal_from_point(BigInt::zero(), idx, &mut implicit)? {
                Some(d) => Parsed::Decimal(d),
                None => return Ok(None),
            }
        } else {
            let mut j = i;
            let Some(n) = self.uinteger(&mut j, self.radix, &mut implicit) else { return Ok(None) };
            let value = match self.at(j) {
                None => Parsed::Exact(BigRational::from_integer(n)),
                Some('/') => {
                    j += 1;
                    match self.uinteger(&mut j, self.radix, &mut implicit) {
                        Some(d) if !d.is_zero() => Parsed::Exact(BigRational::new(n, d)),
                        _ => return Ok(None),
                    }
                }
                Some(_) if self.radix == 10 => match self.decimal_from_point(n, &mut j, &mut implicit)? {
                    Some(d) => Parsed::Decimal(d),
                    None => return Ok(None),
                },
                Some(_) => Parsed::Exact(BigRational::from_integer(n)),
            };
            *idx = j;
            value
        };
        let exact = match self.forced {
            Exactness::Exact => true,
            Exactness::Inexact => false,
            Exactness::Unspecified => implicit != Exactness::Inexact,
        };
        Ok(Some(value.into_num(exact)))
    }

    /// `mem2complex`.
    fn complex(&self, mut idx: usize) -> R<Option<Num>> {
        let sign = match self.at(idx) {
            None => return Ok(None),
            Some('+') => 1,
            Some('-') => -1,
            Some(_) => 0,
        };
        if sign != 0 {
            idx += 1;
        }
        if idx == self.s.len() {
            return Ok(None);
        }
        let Some(mut ureal) = self.ureal(&mut idx, sign != 0)? else {
            // `+i` or `-i`.
            if sign != 0 && matches!(self.at(idx), Some('i' | 'I')) && idx + 1 == self.s.len() {
                return Ok(Some(rectangular(Num::Int(0), Num::Int(sign))));
            }
            return Ok(None);
        };
        if sign == -1 && !is_nan(&ureal) {
            ureal = negate(ureal);
        }
        let Some(c) = self.at(idx) else { return Ok(Some(ureal)) };
        idx += 1;
        match c {
            'i' | 'I' => Ok((sign != 0 && idx == self.s.len()).then(|| rectangular(Num::Int(0), ureal))),
            '@' => {
                let sign = match self.at(idx) {
                    None => return Ok(None),
                    Some('+') => 1,
                    Some('-') => -1,
                    Some(_) => 0,
                };
                if sign != 0 {
                    idx += 1;
                    if idx == self.s.len() {
                        return Ok(None);
                    }
                }
                let Some(mut angle) = self.ureal(&mut idx, sign != 0)? else { return Ok(None) };
                if idx != self.s.len() {
                    return Ok(None);
                }
                // libguile tests the magnitude rather than the angle here.
                if sign == -1 && !is_nan(&ureal) {
                    angle = negate(angle);
                }
                Ok(Some(polar(ureal, angle)))
            }
            '+' | '-' => {
                if idx == self.s.len() {
                    return Ok(None);
                }
                let sign = if c == '+' { 1 } else { -1 };
                let imag = match self.ureal(&mut idx, true)? {
                    None => Num::Int(sign),
                    Some(v) if sign == -1 && !is_nan(&v) => negate(v),
                    Some(v) => v,
                };
                if !matches!(self.at(idx), Some('i' | 'I')) || idx + 1 != self.s.len() {
                    return Ok(None);
                }
                Ok(Some(rectangular(ureal, imag)))
            }
            _ => Ok(None),
        }
    }
}

/// DBL_MAX_10_EXP.
const MAX_EXP: i64 = 308;

/// An unsigned real as read, before its exactness is decided.
enum Parsed {
    Exact(BigRational),
    /// `mantissa * 10^exp`.
    Decimal((BigInt, i64)),
}

impl Parsed {
    fn into_num(self, exact: bool) -> Num {
        match (self, exact) {
            (Parsed::Exact(r), true) => {
                if r.is_integer() {
                    integer(r.to_integer())
                } else {
                    Num::Rat(r)
                }
            }
            (Parsed::Exact(r), false) => Num::Real(Num::Rat(r).to_f64()),
            (Parsed::Decimal((m, e)), true) => {
                let ten = BigInt::from(10);
                let r = if e >= 0 {
                    BigRational::from_integer(m * num_traits::pow(ten, e as usize))
                } else {
                    BigRational::new(m, num_traits::pow(ten, (-e) as usize))
                };
                Parsed::Exact(r).into_num(true)
            }
            // Rust's parsing of decimals is correctly rounded.
            (Parsed::Decimal((m, e)), false) => Num::Real(format!("{m}e{e}").parse().expect("decimal")),
        }
    }
}
