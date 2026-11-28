//! English cardinals and ordinals and Roman numerals for `~R`, following
//! `format:num->cardinal`, `format:num->ordinal`, `format:num->roman` and
//! `format:num->old-roman` in `(ice-9 format)`.

use num_bigint::BigInt;
use num_traits::{Signed, ToPrimitive, Zero};

const CARDINAL_ONES: [&str; 20] = [
    "",
    "one",
    "two",
    "three",
    "four",
    "five",
    "six",
    "seven",
    "eight",
    "nine",
    "ten",
    "eleven",
    "twelve",
    "thirteen",
    "fourteen",
    "fifteen",
    "sixteen",
    "seventeen",
    "eighteen",
    "nineteen",
];

const CARDINAL_TENS: [&str; 10] = ["", "", "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety"];

const THOUSAND_BLOCKS: [&str; 22] = [
    "",
    " thousand",
    " million",
    " billion",
    " trillion",
    " quadrillion",
    " quintillion",
    " sextillion",
    " septillion",
    " octillion",
    " nonillion",
    " decillion",
    " undecillion",
    " duodecillion",
    " tredecillion",
    " quattuordecillion",
    " quindecillion",
    " sexdecillion",
    " septendecillion",
    " octodecillion",
    " novemdecillion",
    " vigintillion",
];

const ORDINAL_ONES: [&str; 20] = [
    "",
    "first",
    "second",
    "third",
    "fourth",
    "fifth",
    "sixth",
    "seventh",
    "eighth",
    "ninth",
    "tenth",
    "eleventh",
    "twelfth",
    "thirteenth",
    "fourteenth",
    "fifteenth",
    "sixteenth",
    "seventeenth",
    "eighteenth",
    "nineteenth",
];

const ORDINAL_TENS: [&str; 10] =
    ["", "", "twentieth", "thirtieth", "fortieth", "fiftieth", "sixtieth", "seventieth", "eightieth", "ninetieth"];

/// `format:num->cardinal999` for `1 <= n <= 999`.
fn cardinal999(n: usize) -> String {
    let hundreds = n / 100;
    let tens_ones = n % 100;
    let tens = tens_ones / 10;
    let ones = tens_ones % 10;
    let mut out = String::new();
    if hundreds > 0 {
        out.push_str(CARDINAL_ONES[hundreds]);
        out.push_str(" hundred");
        if tens_ones > 0 {
            out.push(' ');
        }
    }
    if tens_ones < 20 {
        out.push_str(CARDINAL_ONES[tens_ones]);
    } else {
        out.push_str(CARDINAL_TENS[tens]);
        if ones > 0 {
            out.push('-');
            out.push_str(CARDINAL_ONES[ones]);
        }
    }
    out
}

pub fn cardinal(n: &BigInt) -> String {
    if n.is_zero() {
        return "zero".to_owned();
    }
    if n.is_negative() {
        return format!("minus {}", cardinal(&-n));
    }
    let thousand = BigInt::from(1000);
    let mut n = n.clone();
    let mut power3 = 0usize;
    let mut s = String::new();
    while !n.is_zero() {
        let before = &n / &thousand;
        let after = (&n % &thousand).to_usize().unwrap_or(0);
        if after > 0 {
            let mut block = String::new();
            if !before.is_zero() {
                block.push_str(", ");
            }
            block.push_str(&cardinal999(after));
            match THOUSAND_BLOCKS.get(power3) {
                Some(name) => block.push_str(name),
                None => {
                    block.push_str(" times ten to the ");
                    block.push_str(&ordinal(&BigInt::from(power3 * 3)));
                    block.push_str(" power");
                }
            }
            s.insert_str(0, &block);
        }
        n = before;
        power3 += 1;
    }
    s
}

pub fn ordinal(n: &BigInt) -> String {
    if n.is_zero() {
        return "zeroth".to_owned();
    }
    if n.is_negative() {
        return format!("minus {}", ordinal(&-n));
    }
    let hundred = BigInt::from(100);
    let hundreds = n / &hundred;
    let tens_ones = (n % &hundred).to_usize().unwrap_or(0);
    let mut out = String::new();
    if !hundreds.is_zero() {
        out.push_str(&cardinal(&(hundreds * &hundred)));
        out.push_str(if tens_ones == 0 { "th" } else { " " });
    }
    if tens_ones != 0 {
        if tens_ones < 20 {
            out.push_str(ORDINAL_ONES[tens_ones]);
        } else {
            let tens = tens_ones / 10;
            let ones = tens_ones % 10;
            if ones == 0 {
                out.push_str(ORDINAL_TENS[tens]);
            } else {
                out.push_str(CARDINAL_TENS[tens]);
                out.push('-');
                out.push_str(ORDINAL_ONES[ones]);
            }
        }
    }
    out
}

/// Guile's `quotient` and `remainder` on flonums.
fn fquot(x: f64, y: f64) -> f64 {
    (x / y).trunc()
}

fn frem(x: f64, y: f64) -> f64 {
    x - y * (x / y).trunc()
}

/// For a positive inexact integer, the flonum that `format:num->cardinal`
/// first hands to `list-ref` (which then rejects it).
pub fn cardinal_float_index(mut n: f64) -> f64 {
    loop {
        let before = fquot(n, 1000.0);
        let after = frem(n, 1000.0);
        if after > 0.0 {
            let hundreds = fquot(after, 100.0);
            let tens_ones = frem(after, 100.0);
            return if hundreds > 0.0 {
                hundreds
            } else if tens_ones < 20.0 {
                tens_ones
            } else {
                fquot(tens_ones, 10.0)
            };
        }
        if before == 0.0 {
            // Not reached for positive integers.
            return n;
        }
        n = before;
    }
}

/// Like [`cardinal_float_index`] for `format:num->ordinal`.
pub fn ordinal_float_index(n: f64) -> f64 {
    let hundreds = fquot(n, 100.0);
    let tens_ones = frem(n, 100.0);
    if hundreds > 0.0 {
        cardinal_float_index(hundreds * 100.0)
    } else if tens_ones < 20.0 {
        tens_ones
    } else {
        fquot(tens_ones, 10.0)
    }
}

const ROMANS: [(u64, char); 7] = [(1000, 'M'), (500, 'D'), (100, 'C'), (50, 'L'), (10, 'X'), (5, 'V'), (1, 'I')];
const ROMAN_BOUNDARIES: [Option<u64>; 7] = [Some(100), Some(100), Some(10), Some(10), Some(1), Some(1), None];

fn roman_digit(value: u64) -> char {
    ROMANS.iter().find(|(v, _)| *v == value).map_or('?', |(_, c)| *c)
}

/// `format:num->roman` for `n > 0`.
pub fn roman(mut n: u64) -> String {
    let mut s = String::new();
    for (i, &(value, digit)) in ROMANS.iter().enumerate() {
        let q = n / value;
        let r = n % value;
        for _ in 0..q {
            s.push(digit);
        }
        match ROMAN_BOUNDARIES[i] {
            Some(bdry) if r >= value - bdry => {
                s.push(roman_digit(bdry));
                s.push(digit);
                n = r % bdry;
            }
            _ => n = r,
        }
    }
    s
}

/// `format:num->old-roman` for `n >= 1`.
pub fn old_roman(mut n: u64) -> String {
    let mut s = String::new();
    for &(value, digit) in &ROMANS {
        for _ in 0..n / value {
            s.push(digit);
        }
        n %= value;
    }
    s
}
