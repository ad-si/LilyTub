//! `strftime`: a port of Gnulib's `nstrftime` (`lib/nstrftime.c`), which
//! Guile uses, so that the GNU flags (`_`, `-`, `0`, `+`, `^`, `#`), field
//! widths and the `E` and `O` modifiers behave as in Guile.
//!
//! Guile is built without glibc's locale tables on the reference platform
//! (macOS), so `nstrftime` hands the locale-dependent conversions (`%a`,
//! `%A`, `%b`, `%B`, `%c`, `%p`, `%r`, `%x`, `%X`, and every conversion with
//! an `E` or `O` modifier that it does not reject) to the C library's
//! `strftime`. `underlying` reproduces macOS's in the C locale.

/// The fields of a Guile broken-down time vector, as `bdtime2c` copies them
/// into a `struct tm`.
pub(crate) struct Tm<'a> {
    pub sec: i64,
    pub min: i64,
    pub hour: i64,
    pub mday: i64,
    pub mon: i64,
    /// Years since 1900.
    pub year: i64,
    pub wday: i64,
    pub yday: i64,
    pub isdst: i64,
    /// Seconds east of UTC (the negation of Guile's `tm:gmtoff`).
    pub gmtoff: i64,
    /// `tm:zone`; `""` when it is `#f`.
    pub zone: &'a str,
}

const TM_YEAR_BASE: i64 = 1900;
const DAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
const MONTHS: [&str; 12] =
    ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];

pub(crate) fn strftime(format: &str, tm: &Tm) -> String {
    let mut out = String::new();
    let chars: Vec<char> = format.chars().collect();
    format_into(&mut out, &chars, tm, false, None, -1);
    out
}

/// Formatting state of one conversion specification.
struct Spec {
    /// `_`, `-`, `+`, `0`, or `None`.
    pad: Option<char>,
    width: i64,
    to_uppcase: bool,
    to_lowcase: bool,
}

impl Spec {
    /// Appends `s`, padded on the left to the field width (`width_cpy`).
    fn cpy(&self, out: &mut String, s: &str) {
        self.pad_to(out, s.chars().count() as i64, self.width);
        if self.to_lowcase {
            out.extend(s.chars().map(|c| c.to_ascii_lowercase()));
        } else if self.to_uppcase {
            out.extend(s.chars().map(|c| c.to_ascii_uppercase()));
        } else {
            out.push_str(s);
        }
    }

    /// The padding of `width_add` for an item of `n` characters.
    fn pad_to(&self, out: &mut String, n: i64, width: i64) {
        let w = if self.pad == Some('-') || width < 0 { 0 } else { width };
        if n < w {
            let fill = if matches!(self.pad, Some('0' | '+')) { '0' } else { ' ' };
            out.extend(std::iter::repeat_n(fill, (w - n) as usize));
        }
    }
}

/// The numeric conversions' value and how to print it.
struct Number {
    digits: i64,
    negative: bool,
    /// The magnitude (`u_number_value` after negation).
    value: u64,
    always_sign: bool,
    /// Bit i set: a colon before the i'th digit from the right.
    colon_mask: u32,
}

/// `__strftime_internal`.
fn format_into(out: &mut String, f: &[char], tm: &Tm, upcase: bool, yr_spec: Option<char>, mut width: i64) {
    let hour12 = match tm.hour {
        h if h > 12 => h - 12,
        0 => 12,
        h => h,
    };
    let mut i = 0;
    while i < f.len() {
        if f[i] != '%' {
            out.push(f[i]);
            i += 1;
            width = -1;
            continue;
        }
        let percent = i;
        let mut spec = Spec { pad: None, width, to_uppcase: upcase, to_lowcase: false };
        let mut change_case = false;
        i += 1;
        while let Some(&c) = f.get(i) {
            match c {
                '_' | '-' | '+' | '0' => spec.pad = Some(c),
                '^' => spec.to_uppcase = true,
                '#' => change_case = true,
                _ => break,
            }
            i += 1;
        }
        if f.get(i).is_some_and(char::is_ascii_digit) {
            spec.width = 0;
            while let Some(d) = f.get(i).and_then(|c| c.to_digit(10)) {
                spec.width = spec.width.saturating_mul(10).saturating_add(d as i64).min(i32::MAX as i64);
                i += 1;
            }
        }
        let modifier = match f.get(i) {
            Some(&m @ ('E' | 'O')) => {
                i += 1;
                Some(m)
            }
            _ => None,
        };
        let format_char = f.get(i).copied();
        // What to do once the conversion is decoded.
        enum Then {
            Done,
            Number(Number),
            /// A non-negative number with the `O` modifier, or another
            /// conversion that only the C library knows.
            Underlying(char),
            Subformat(&'static str, i64),
            BadFormat,
            BadPercent,
        }
        let number = |digits: i64, v: i64| {
            Then::Number(Number { digits, negative: v < 0, value: v.unsigned_abs(), always_sign: false, colon_mask: 0 })
        };
        let signed = |digits: i64, negative: bool, v: i64| {
            Then::Number(Number { digits, negative, value: v.unsigned_abs(), always_sign: false, colon_mask: 0 })
        };
        // DO_YEARISH: the pad defaults to the enclosing `%F`'s.
        let yearish = |spec: &mut Spec, digits: i64, negative: bool, v: i64| {
            if spec.pad.is_none() {
                spec.pad = yr_spec;
            }
            let value = v.unsigned_abs();
            let always_sign = spec.pad == Some('+') && ((if digits == 2 { 99 } else { 9999 }) < value || digits < spec.width);
            Then::Number(Number { digits, negative, value, always_sign, colon_mask: 0 })
        };
        let spacepad = |spec: &mut Spec, digits: i64, v: i64| {
            if spec.pad.is_none() {
                spec.pad = Some('_');
            }
            number(digits, v)
        };
        let then = match format_char {
            Some('%') => {
                if i - 1 != percent {
                    Then::BadPercent
                } else {
                    spec.cpy(out, "%");
                    Then::Done
                }
            }
            Some(c @ ('a' | 'A')) => {
                if modifier.is_some() {
                    Then::BadFormat
                } else {
                    if change_case {
                        spec.to_uppcase = true;
                        spec.to_lowcase = false;
                    }
                    Then::Underlying(c)
                }
            }
            Some(c @ ('b' | 'h' | 'B')) => {
                if change_case {
                    spec.to_uppcase = true;
                    spec.to_lowcase = false;
                }
                if modifier == Some('E') { Then::BadFormat } else { Then::Underlying(c) }
            }
            Some(c @ ('c' | 'x' | 'X')) => {
                if modifier == Some('O') {
                    Then::BadFormat
                } else {
                    Then::Underlying(c)
                }
            }
            Some('C') => {
                if modifier == Some('E') {
                    Then::Underlying('C')
                } else {
                    let negative_year = tm.year < -TM_YEAR_BASE;
                    let zero_thru_1899 = !negative_year && tm.year < 0;
                    let century = (tm.year - 99 * zero_thru_1899 as i64) / 100 + TM_YEAR_BASE / 100;
                    yearish(&mut spec, 2, negative_year, century)
                }
            }
            Some('D') => {
                if modifier.is_some() {
                    Then::BadFormat
                } else {
                    Then::Subformat("%m/%d/%y", -1)
                }
            }
            Some('d') if modifier != Some('E') => number(2, tm.mday),
            Some('e') if modifier != Some('E') => spacepad(&mut spec, 2, tm.mday),
            Some('F') => {
                if modifier.is_some() {
                    Then::BadFormat
                } else if spec.pad.is_none() && spec.width < 0 {
                    spec.pad = Some('+');
                    Then::Subformat("%Y-%m-%d", 4)
                } else {
                    Then::Subformat("%Y-%m-%d", (spec.width - 6).max(0))
                }
            }
            Some('H') if modifier != Some('E') => number(2, tm.hour),
            Some('I') if modifier != Some('E') => number(2, hour12),
            Some('k') if modifier != Some('E') => spacepad(&mut spec, 2, tm.hour),
            Some('l') if modifier != Some('E') => spacepad(&mut spec, 2, hour12),
            Some('j') if modifier != Some('E') => signed(3, tm.yday < -1, tm.yday + 1),
            Some('M') if modifier != Some('E') => number(2, tm.min),
            Some('m') if modifier != Some('E') => signed(2, tm.mon < -1, tm.mon + 1),
            Some('N') if modifier != Some('E') => {
                // Guile passes no nanoseconds; only the padding remains.
                let width = if spec.width <= 0 { 9 } else { spec.width };
                if spec.pad.is_none() {
                    spec.pad = Some('0');
                }
                out.push('0');
                spec.pad_to(out, 0, width - 1);
                Then::Done
            }
            Some('n') => {
                spec.cpy(out, "\n");
                Then::Done
            }
            Some('P') => {
                spec.to_lowcase = true;
                if change_case {
                    spec.to_uppcase = false;
                }
                Then::Underlying('p')
            }
            Some('p') => {
                if change_case {
                    spec.to_uppcase = false;
                    spec.to_lowcase = true;
                }
                Then::Underlying('p')
            }
            Some('q') => signed(1, false, ((tm.mon * 11) >> 5) + 1),
            Some('R') => Then::Subformat("%H:%M", -1),
            Some('r') => Then::Underlying('r'),
            Some('S') if modifier != Some('E') => number(2, tm.sec),
            Some('s') => {
                // mktime_z with a null time zone: the fields read as UTC.
                let t = timegm(tm);
                number_sign_and_padding(out, &mut spec, 1, &t.unsigned_abs().to_string(), t < 0, false);
                Then::Done
            }
            Some('T') => Then::Subformat("%H:%M:%S", -1),
            Some('t') => {
                spec.cpy(out, "\t");
                Then::Done
            }
            Some('u') => number(1, (tm.wday - 1 + 7) % 7 + 1),
            Some('U') if modifier != Some('E') => number(2, (tm.yday - tm.wday + 7) / 7),
            Some(c @ ('V' | 'g' | 'G')) if modifier != Some('E') => {
                let (year_adjust, days) = iso_week(tm);
                match c {
                    'g' => {
                        let yy = (tm.year % 100 + year_adjust) % 100;
                        let v = if 0 <= yy {
                            yy
                        } else if tm.year < -TM_YEAR_BASE - year_adjust {
                            -yy
                        } else {
                            yy + 100
                        };
                        yearish(&mut spec, 2, false, v)
                    }
                    'G' => yearish(&mut spec, 4, tm.year < -TM_YEAR_BASE - year_adjust, tm.year + TM_YEAR_BASE + year_adjust),
                    _ => number(2, days / 7 + 1),
                }
            }
            Some('W') if modifier != Some('E') => number(2, (tm.yday - (tm.wday - 1 + 7) % 7 + 7) / 7),
            Some('w') if modifier != Some('E') => number(1, tm.wday),
            Some('Y') => match modifier {
                Some('E') => Then::Underlying('Y'),
                Some(_) => Then::BadFormat,
                None => yearish(&mut spec, 4, tm.year < -TM_YEAR_BASE, tm.year + TM_YEAR_BASE),
            },
            Some('y') => {
                if modifier == Some('E') {
                    Then::Underlying('y')
                } else {
                    let mut yy = tm.year % 100;
                    if yy < 0 {
                        yy = if tm.year < -TM_YEAR_BASE { -yy } else { yy + 100 };
                    }
                    yearish(&mut spec, 2, false, yy)
                }
            }
            Some('Z') => {
                if change_case {
                    spec.to_uppcase = false;
                    spec.to_lowcase = true;
                }
                spec.cpy(out, tm.zone);
                Then::Done
            }
            Some(':' | 'z') => {
                let mut colons = 0;
                while f.get(i + colons) == Some(&':') {
                    colons += 1;
                }
                if f.get(i + colons) != Some(&'z') {
                    Then::BadFormat
                } else {
                    i += colons;
                    if tm.isdst < 0 {
                        Then::Done
                    } else {
                        let diff = tm.gmtoff;
                        let negative = diff < 0 || (diff == 0 && tm.zone.starts_with('-'));
                        let (h, m, s) = (diff / 3600, diff / 60 % 60, diff % 60);
                        let offset = |digits, colon_mask, v: i64| {
                            Then::Number(Number { digits, negative, value: v.unsigned_abs(), always_sign: true, colon_mask })
                        };
                        match colons {
                            0 => offset(5, 0, h * 100 + m),
                            1 => offset(6, 0o4, h * 100 + m),
                            2 => offset(9, 0o24, h * 10000 + m * 100 + s),
                            3 if s != 0 => offset(9, 0o24, h * 10000 + m * 100 + s),
                            3 if m != 0 => offset(6, 0o4, h * 100 + m),
                            3 => offset(3, 0, h),
                            _ => Then::BadFormat,
                        }
                    }
                }
            }
            None => Then::BadPercent,
            _ => Then::BadFormat,
        };
        match then {
            Then::Done => {}
            Then::Number(n) => {
                if modifier == Some('O') && !n.negative {
                    let c = format_char.expect("a conversion character");
                    spec.cpy(out, &underlying(c, tm));
                } else {
                    let mut digits = String::new();
                    let (mut value, mut mask) = (n.value, n.colon_mask);
                    loop {
                        if mask & 1 != 0 {
                            digits.insert(0, ':');
                        }
                        mask >>= 1;
                        digits.insert(0, char::from(b'0' + (value % 10) as u8));
                        value /= 10;
                        if value == 0 && mask == 0 {
                            break;
                        }
                    }
                    number_sign_and_padding(out, &mut spec, n.digits, &digits, n.negative, n.always_sign);
                }
            }
            Then::Underlying(c) => spec.cpy(out, &underlying(c, tm)),
            Then::Subformat(subfmt, subwidth) => {
                let sub: Vec<char> = subfmt.chars().collect();
                let mut s = String::new();
                format_into(&mut s, &sub, tm, spec.to_uppcase, spec.pad, subwidth);
                spec.pad_to(out, s.chars().count() as i64, spec.width);
                out.push_str(&s);
            }
            Then::BadPercent => {
                // Back up to the last character of the specification.
                i -= 1;
                let text: String = f[percent..=i].iter().collect();
                spec.cpy(out, &text);
            }
            Then::BadFormat => {
                let text: String = f[percent..=i].iter().collect();
                spec.cpy(out, &text);
            }
        }
        i += 1;
        width = -1;
    }
}

/// The `do_number_sign_and_padding` tail of the numeric conversions.
fn number_sign_and_padding(out: &mut String, spec: &mut Spec, digits: i64, num: &str, negative: bool, always_sign: bool) {
    if spec.pad.is_none() {
        spec.pad = Some('0');
    }
    if spec.width < 0 {
        spec.width = digits;
    }
    let sign = if negative {
        Some('-')
    } else if always_sign {
        Some('+')
    } else {
        None
    };
    let numlen = num.len() as i64;
    let shortage = spec.width - sign.is_some() as i64 - numlen;
    let padding = if spec.pad == Some('-') || shortage <= 0 { 0 } else { shortage };
    if let Some(sign) = sign {
        if spec.pad == Some('_') {
            out.extend(std::iter::repeat_n(' ', padding as usize));
            spec.width -= padding;
        }
        out.push(sign);
        spec.width -= 1;
    }
    spec.cpy(out, num);
}

/// `iso_week_days` and the year adjustment of `%V`, `%g` and `%G`.
fn iso_week(tm: &Tm) -> (i64, i64) {
    fn iso_week_days(yday: i64, wday: i64) -> i64 {
        let big_enough_multiple_of_7 = (366 / 7 + 2) * 7;
        yday - (yday - wday + 4 + big_enough_multiple_of_7) % 7 + 4 - 1
    }
    fn is_leap(y: i64) -> i64 {
        (y % 4 == 0 && (y % 100 != 0 || y % 400 == 0)) as i64
    }
    let year = tm.year + if tm.year < 0 { TM_YEAR_BASE % 400 } else { TM_YEAR_BASE % 400 - 400 };
    let days = iso_week_days(tm.yday, tm.wday);
    if days < 0 {
        (-1, iso_week_days(tm.yday + (365 + is_leap(year - 1)), tm.wday))
    } else {
        let d = iso_week_days(tm.yday - (365 + is_leap(year)), tm.wday);
        if 0 <= d { (1, d) } else { (0, days) }
    }
}

/// Seconds since the epoch of the fields read as UTC, normalized like
/// `mktime`.
fn timegm(tm: &Tm) -> i64 {
    let year = tm.year + TM_YEAR_BASE + tm.mon.div_euclid(12);
    let mon = tm.mon.rem_euclid(12) + 1;
    // Howard Hinnant's days-from-civil algorithm.
    let y = if mon <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let mp = (mon + 9) % 12;
    let doy = (153 * mp + 2) / 5;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468 + tm.mday - 1;
    days * 86_400 + tm.hour * 3600 + tm.min * 60 + tm.sec
}

/// macOS's `strftime` in the C locale for one conversion, which ignores the
/// `E` and `O` modifiers.
fn underlying(c: char, tm: &Tm) -> String {
    let name = |names: &[&'static str], i: i64, abbreviated: bool| -> String {
        match usize::try_from(i).ok().and_then(|i| names.get(i)) {
            Some(n) if abbreviated => n[..3].to_string(),
            Some(n) => n.to_string(),
            None => "?".to_string(),
        }
    };
    let hour12 = if tm.hour % 12 != 0 { tm.hour % 12 } else { 12 };
    let sub = |fmt: &str| fmt.chars().map(|c| underlying(c, tm)).collect::<String>();
    match c {
        'a' => name(&DAYS, tm.wday, true),
        'A' => name(&DAYS, tm.wday, false),
        'b' | 'h' => name(&MONTHS, tm.mon, true),
        'B' => name(&MONTHS, tm.mon, false),
        'c' => format!("{} {} {} {}:{}:{} {}", sub("a"), sub("b"), sub("e"), sub("H"), sub("M"), sub("S"), sub("Y")),
        'C' => yconv(tm.year, true, false),
        'd' => format!("{:02}", tm.mday),
        'e' => format!("{:2}", tm.mday),
        'G' | 'g' | 'V' => {
            let (year_adjust, days) = iso_week(tm);
            match c {
                'V' => format!("{:02}", days / 7 + 1),
                'G' => yconv(tm.year + year_adjust, true, true),
                _ => yconv(tm.year + year_adjust, false, true),
            }
        }
        'H' => format!("{:02}", tm.hour),
        'I' => format!("{hour12:02}"),
        'j' => format!("{:03}", tm.yday + 1),
        'k' => format!("{:2}", tm.hour),
        'l' => format!("{hour12:2}"),
        'M' => format!("{:02}", tm.min),
        'm' => format!("{:02}", tm.mon + 1),
        'p' => (if tm.hour >= 12 { "PM" } else { "AM" }).to_string(),
        'r' => format!("{}:{}:{} {}", sub("I"), sub("M"), sub("S"), sub("p")),
        'S' => format!("{:02}", tm.sec),
        'u' => (if tm.wday == 0 { 7 } else { tm.wday }).to_string(),
        'U' => format!("{:02}", (tm.yday + 7 - tm.wday) / 7),
        'W' => format!("{:02}", (tm.yday + 7 - if tm.wday != 0 { tm.wday - 1 } else { 6 }) / 7),
        'w' => tm.wday.to_string(),
        'x' => format!("{}/{}/{}", sub("m"), sub("d"), sub("Y")),
        'X' => format!("{}:{}:{}", sub("H"), sub("M"), sub("S")),
        'Y' => yconv(tm.year, true, true),
        'y' => yconv(tm.year, false, true),
        // macOS takes the offset of the process's time zone, not
        // `tm_gmtoff`; LilyTub's local time is UTC.
        'z' => "+0000".to_string(),
        other => other.to_string(),
    }
}

/// macOS's `_yconv`: the century (`top`) and/or the two-digit year (`yy`)
/// of `year` + 1900, computed without overflowing.
fn yconv(year: i64, top: bool, yy: bool) -> String {
    let (mut lead, mut trail) = (year / 100 + TM_YEAR_BASE / 100, year % 100 + TM_YEAR_BASE % 100);
    lead += trail / 100;
    trail %= 100;
    if trail < 0 && lead > 0 {
        trail += 100;
        lead -= 1;
    } else if lead < 0 && trail > 0 {
        trail -= 100;
        lead += 1;
    }
    let mut s = String::new();
    if top {
        if lead == 0 && trail < 0 {
            s.push_str("-0");
        } else {
            s.push_str(&format!("{lead:02}"));
        }
    }
    if yy {
        s.push_str(&format!("{:02}", trail.abs()));
    }
    s
}
