//! `number->string` of a flonum in a radix other than 10: a port of
//! `idbl2str` in Guile's `libguile/numbers.c` (Burger and Dybvig's free-format
//! algorithm), which `~x`, `~o`, `~b` and `~nR` reach for inexact integers.

use num_bigint::BigInt;
use num_integer::Integer;
use num_traits::{One, ToPrimitive};

const NUMBER_CHARS: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyz";
const DBL_MANT_DIG: i32 = 53;
const DBL_MIN_EXP: i32 = -1021;

/// Guile's `scm_iint2str`.
fn int_to_str(n: i64, radix: u32) -> String {
    let digits = BigInt::from(n.unsigned_abs()).to_str_radix(radix);
    if n < 0 { format!("-{digits}") } else { digits }
}

/// `(number->string f radix)` for a flonum and `2 <= radix <= 36`.
pub fn flonum_to_string(mut dbl: f64, radix: u32) -> String {
    let mut a: Vec<u8> = Vec::new();
    if dbl.is_infinite() {
        return if dbl > 0.0 { "+inf.0" } else { "-inf.0" }.to_owned();
    } else if dbl > 0.0 {
    } else if dbl < 0.0 {
        dbl = -dbl;
        a.push(b'-');
    } else if dbl == 0.0 {
        return if dbl.is_sign_negative() { "-0.0" } else { "0.0" }.to_owned();
    } else {
        return "+nan.0".to_owned();
    }

    // f * 2^e == dbl, with f a 53-bit mantissa (or less for subnormals).
    let bits = dbl.to_bits();
    let biased = ((bits >> 52) & 0x7ff) as i32;
    let mantissa = bits & ((1u64 << 52) - 1);
    let (f, e) = if biased == 0 { (mantissa, DBL_MIN_EXP - DBL_MANT_DIG) } else { (mantissa | (1u64 << 52), biased - 1075) };
    let f_is_even = f & 1 == 0;
    let f_is_odd = !f_is_even;
    let f = BigInt::from(f);
    let minimum_normal_mantissa = BigInt::one() << (DBL_MANT_DIG - 1);
    let radix_big = BigInt::from(radix);

    let (mut r, mut s, mut mplus, mut mminus);
    if e < 0 {
        mminus = BigInt::one();
        if f != minimum_normal_mantissa || e == DBL_MIN_EXP - DBL_MANT_DIG {
            mplus = BigInt::one();
            r = &f << 1;
            s = &mminus << (1 - e) as usize;
        } else {
            mplus = BigInt::from(2);
            r = &f << 2;
            s = &mminus << (2 - e) as usize;
        }
    } else {
        mminus = BigInt::one() << e as usize;
        if f != minimum_normal_mantissa {
            mplus = mminus.clone();
            r = &f << (1 + e) as usize;
            s = BigInt::from(2);
        } else {
            mplus = &mminus << 1;
            r = &f << (2 + e) as usize;
            s = BigInt::from(4);
        }
    }

    // `mpz_cmp (x, y) >= f_is_odd` etc., with the comparison as -1, 0, 1.
    let cmp = |x: &BigInt, y: &BigInt| x.cmp(y) as i32;
    let mut hi = &r + &mplus;
    let mut k: i32 = 0;
    while cmp(&hi, &s) >= f_is_odd as i32 {
        s *= &radix_big;
        k += 1;
    }
    if k == 0 {
        hi *= &radix_big;
        while cmp(&hi, &s) < f_is_odd as i32 {
            r *= &radix_big;
            mplus *= &radix_big;
            mminus *= &radix_big;
            hi *= &radix_big;
            k -= 1;
        }
    }

    let expon = k - 1;
    let mut show_exp = false;
    if k <= 0 {
        if k <= -3 {
            show_exp = true;
            k = 1;
        } else {
            a.extend_from_slice(b"0.");
            let mut i = 0;
            while i > k {
                a.push(b'0');
                i -= 1;
            }
        }
    }

    loop {
        mplus *= &radix_big;
        mminus *= &radix_big;
        r *= &radix_big;
        let (digit, rem) = r.div_mod_floor(&s);
        r = rem;
        let mut d = digit.to_u32().unwrap_or(0);
        hi = &r + &mplus;
        let end_1 = cmp(&r, &mminus) < f_is_even as i32;
        let end_2 = cmp(&s, &hi) < f_is_even as i32;
        if end_1 || end_2 {
            r <<= 1;
            if !end_2 {
            } else if !end_1 || cmp(&r, &s) >= (d & 1 == 0) as i32 {
                d += 1;
            }
            a.push(NUMBER_CHARS[d as usize]);
            k -= 1;
            if k == 0 {
                a.push(b'.');
            }
            break;
        }
        a.push(NUMBER_CHARS[d as usize]);
        k -= 1;
        if k == 0 {
            a.push(b'.');
        }
    }

    if k > 0 {
        if expon >= 7 && k >= 4 && expon >= k {
            k -= expon;
            let at = (a.len() as i32 + k) as usize;
            a.insert(at, b'.');
            show_exp = true;
        } else {
            while k > 0 {
                a.push(b'0');
                k -= 1;
            }
            a.push(b'.');
        }
    }
    if k == 0 {
        a.push(b'0');
    }
    let mut out = String::from_utf8(a).expect("ASCII digits");
    if show_exp {
        out.push('e');
        out.push_str(&int_to_str(expon as i64, radix));
    }
    out
}
