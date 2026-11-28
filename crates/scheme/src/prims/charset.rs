//! Character sets (SRFI-14).
//!
//! A set is a sorted vector of disjoint, non-adjacent, inclusive code point
//! ranges, which keeps small explicit sets and the large Unicode category
//! sets equally cheap.  A bit mask answers membership tests for ASCII.

use std::cell::{Cell, RefCell};

use crate::error::{self, R};
use crate::eval::apply;
use crate::prims::{char_arg, opt_arg, proc_arg};
use crate::printer::write_string;
use crate::value::{Object, SString, Value};
use crate::{prim, sym};

type Range = (u32, u32);

const SURROGATES: Range = (0xD800, 0xDFFF);
const MAX: u32 = 0x10FFFF;
/// Every Unicode scalar value.
const FULL: [Range; 2] = [(0, SURROGATES.0 - 1), (SURROGATES.1 + 1, MAX)];
/// Guile cuts the printed form of a set short after the range with this index.
const PRINT_LIMIT: usize = 50;

pub struct CharSet {
    ranges: RefCell<Vec<Range>>,
    /// Membership of the code points below 128, as a bit mask.
    ascii: Cell<[u64; 2]>,
    /// The predefined sets cannot be modified.
    mutable: bool,
}

fn ascii_mask(ranges: &[Range]) -> [u64; 2] {
    let mut mask = 0u128;
    for &(lo, hi) in ranges {
        if lo > 127 {
            break;
        }
        let width = hi.min(127) - lo + 1;
        mask |= if width == 128 { u128::MAX } else { ((1u128 << width) - 1) << lo };
    }
    [mask as u64, (mask >> 64) as u64]
}

impl CharSet {
    fn new(ranges: Vec<Range>, mutable: bool) -> CharSet {
        let ascii = Cell::new(ascii_mask(&ranges));
        CharSet { ranges: RefCell::new(ranges), ascii, mutable }
    }

    #[inline]
    pub fn contains(&self, c: char) -> bool {
        let n = c as u32;
        if n < 128 { (self.ascii.get()[(n >> 6) as usize] >> (n & 63)) & 1 == 1 } else { contains(&self.ranges.borrow(), n) }
    }

    fn snapshot(&self) -> Vec<Range> {
        self.ranges.borrow().clone()
    }

    fn replace(&self, ranges: Vec<Range>) {
        self.ascii.set(ascii_mask(&ranges));
        *self.ranges.borrow_mut() = ranges;
    }
}

impl Object for CharSet {
    fn type_name(&self) -> &'static str {
        "charset"
    }
    fn print(&self, out: &mut String, _write: bool) {
        out.push_str("#<charset {");
        let ranges = self.ranges.borrow();
        for (i, &(lo, hi)) in ranges.iter().enumerate() {
            if i > 0 {
                out.push(' ');
            }
            out.push_str(&write_string(code_point(lo)));
            if hi > lo {
                out.push_str("..");
                out.push_str(&write_string(code_point(hi)));
            }
            if i == PRINT_LIMIT {
                out.push_str(" ...");
                break;
            }
        }
        out.push_str("}>");
    }
}

/// Position in a set, as handed out by `char-set-cursor`.
struct Cursor {
    /// Range index and code point; `None` past the last character.
    at: Cell<Option<(usize, u32)>>,
}

impl Object for Cursor {
    fn type_name(&self) -> &'static str {
        "charset-cursor"
    }
    fn print(&self, out: &mut String, _write: bool) {
        match self.at.get() {
            Some((range, n)) => out.push_str(&format!("#<charset-cursor {range}:{n}>")),
            None => out.push_str("#<charset-cursor (empty)>"),
        }
    }
}

fn code_point(n: u32) -> Value {
    Value::char(char::from_u32(n).unwrap_or('\u{fffd}'))
}

fn contains(ranges: &[Range], n: u32) -> bool {
    let i = ranges.partition_point(|&(_, hi)| hi < n);
    i < ranges.len() && ranges[i].0 <= n
}

/// Sorts ranges and merges overlapping or adjacent ones.
fn normalize(mut ranges: Vec<Range>) -> Vec<Range> {
    ranges.sort_unstable();
    let mut out: Vec<Range> = Vec::with_capacity(ranges.len());
    for (lo, hi) in ranges {
        match out.last_mut() {
            Some(last) if lo <= last.1 + 1 => last.1 = last.1.max(hi),
            _ => out.push((lo, hi)),
        }
    }
    out
}

fn union(a: &[Range], b: &[Range]) -> Vec<Range> {
    normalize(a.iter().chain(b).copied().collect())
}

fn intersection(a: &[Range], b: &[Range]) -> Vec<Range> {
    let mut out = Vec::new();
    let (mut i, mut j) = (0, 0);
    while i < a.len() && j < b.len() {
        let lo = a[i].0.max(b[j].0);
        let hi = a[i].1.min(b[j].1);
        if lo <= hi {
            out.push((lo, hi));
        }
        if a[i].1 < b[j].1 {
            i += 1;
        } else {
            j += 1;
        }
    }
    out
}

fn difference(a: &[Range], b: &[Range]) -> Vec<Range> {
    let mut out = Vec::new();
    let mut j = 0;
    'ranges: for &(mut lo, hi) in a {
        while j < b.len() && b[j].1 < lo {
            j += 1;
        }
        let mut k = j;
        while k < b.len() && b[k].0 <= hi {
            if b[k].0 > lo {
                out.push((lo, b[k].0 - 1));
            }
            if b[k].1 >= hi {
                continue 'ranges;
            }
            lo = b[k].1 + 1;
            k += 1;
        }
        out.push((lo, hi));
    }
    out
}

fn xor(a: &[Range], b: &[Range]) -> Vec<Range> {
    union(&difference(a, b), &difference(b, a))
}

fn size(ranges: &[Range]) -> usize {
    ranges.iter().map(|&(lo, hi)| (hi - lo + 1) as usize).sum()
}

fn chars(ranges: &[Range]) -> impl DoubleEndedIterator<Item = char> + '_ {
    ranges.iter().flat_map(|&(lo, hi)| (lo..=hi).filter_map(char::from_u32))
}

fn from_chars(chars: impl Iterator<Item = char>) -> Vec<Range> {
    normalize(chars.map(|c| (c as u32, c as u32)).collect())
}

fn make(ranges: Vec<Range>) -> Value {
    Value::foreign(CharSet::new(ranges, true))
}

pub fn as_charset(v: Value) -> Option<&'static CharSet> {
    v.downcast::<CharSet>()
}

fn set_arg(subr: &str, pos: usize, v: Value) -> R<&'static CharSet> {
    match as_charset(v) {
        Some(cs) => Ok(cs),
        None => error::wrong_type(subr, pos, v),
    }
}

fn mutable_arg(subr: &str, pos: usize, v: Value) -> R<&'static CharSet> {
    let cs = set_arg(subr, pos, v)?;
    if cs.mutable { Ok(cs) } else { error::wrong_type_expecting(subr, pos, "mutable charset", v) }
}

/// The optional base set at `a[idx]` whose members are included in the result.
fn base_arg(subr: &str, a: &[Value], idx: usize) -> R<Vec<Range>> {
    match opt_arg(a, idx) {
        Some(v) => Ok(set_arg(subr, idx + 1, v)?.snapshot()),
        None => Ok(Vec::new()),
    }
}

fn list_chars(subr: &str, list: Value) -> R<Vec<Range>> {
    let mut ranges = Vec::new();
    let mut items = list.iter();
    for v in items.by_ref() {
        match v.as_char() {
            Some(c) => ranges.push((c as u32, c as u32)),
            None => return error::scm_error(sym!("wrong-type-arg"), subr, "Wrong type: ~S", Value::list(&[v]), Value::list(&[v])),
        }
    }
    if items.rest().is_nil() { Ok(ranges) } else { error::wrong_type(subr, 1, list) }
}

fn string_chars(subr: &str, v: Value) -> R<Vec<Range>> {
    match v.get::<SString>() {
        Some(s) => Ok(s.s.borrow().chars().map(|c| (c as u32, c as u32)).collect()),
        None => error::wrong_type_expecting(subr, 1, "string", v),
    }
}

fn non_char<T>(subr: &str, proc: Value) -> R<T> {
    error::misc(subr, "procedure ~S returned non-char", &[proc])
}

/// Characters of the set at `a[idx]` for which the predicate `a[0]` holds.
fn filtered(subr: &str, a: &[Value]) -> R<Vec<Range>> {
    let pred = proc_arg(subr, 1, a[0])?;
    let ranges = set_arg(subr, 2, a[1])?.snapshot();
    let mut out = Vec::new();
    for c in chars(&ranges) {
        if apply(pred, &[Value::char(c)])?.is_true() {
            out.push((c as u32, c as u32));
        }
    }
    Ok(out)
}

/// `(char-set-unfold p f g seed)`: the characters `(f seed)`, `(f (g seed))`, ... until `p` holds.
fn unfolded(a: &[Value]) -> R<Vec<Range>> {
    let subr = "char-set-unfold";
    let (stop, mapper, successor) = (proc_arg(subr, 1, a[0])?, proc_arg(subr, 2, a[1])?, proc_arg(subr, 3, a[2])?);
    let mut seed = a[3];
    let mut out = Vec::new();
    while apply(stop, &[seed])?.is_false() {
        match apply(mapper, &[seed])?.as_char() {
            Some(c) => out.push((c as u32, c as u32)),
            None => return non_char(subr, mapper),
        }
        seed = apply(successor, &[seed])?;
    }
    Ok(out)
}

/// `(ucs-range->char-set lower upper [error base])`; `upper` is exclusive.
fn ucs_range(subr: &str, a: &[Value]) -> R<Vec<Range>> {
    let bound = |pos: usize| match a[pos].as_fixnum() {
        Some(n) if n >= 0 => Ok(n as u64),
        Some(_) => error::out_of_range(subr, pos + 1, a[pos]),
        None => error::wrong_type_expecting(subr, pos + 1, "exact integer", a[pos]),
    };
    let lower = bound(0)?;
    let upper = bound(1)?;
    if upper <= lower {
        return error::out_of_range(subr, 2, a[1]);
    }
    let last = upper - 1;
    if opt_arg(a, 2).is_some_and(|e| e.is_true()) {
        let scalar = |n: u64| n <= MAX as u64 && !(SURROGATES.0 as u64..=SURROGATES.1 as u64).contains(&n);
        if !scalar(lower) {
            return error::out_of_range(subr, 1, a[0]);
        }
        if !scalar(last) || (lower < SURROGATES.0 as u64 && last > SURROGATES.1 as u64) {
            return error::out_of_range(subr, 2, a[1]);
        }
    }
    let range = (lower.min(MAX as u64) as u32, last.min(MAX as u64) as u32);
    Ok(intersection(&[range], &FULL))
}

/// Applies a binary set operation across all arguments, left to right.
fn fold_sets(subr: &str, a: &[Value], op: fn(&[Range], &[Range]) -> Vec<Range>) -> R {
    let Some((first, rest)) = a.split_first() else { return Ok(make(Vec::new())) };
    let mut acc = set_arg(subr, 1, *first)?.snapshot();
    for (i, v) in rest.iter().enumerate() {
        acc = op(&acc, &set_arg(subr, i + 2, *v)?.ranges.borrow());
    }
    Ok(make(acc))
}

/// Whether `related` holds between each set and its successor.
fn compare_sets(subr: &str, a: &[Value], related: fn(&[Range], &[Range]) -> bool) -> R {
    let mut holds = true;
    for (i, v) in a.iter().enumerate() {
        let cs = set_arg(subr, i + 1, *v)?;
        if i > 0 && holds {
            holds = related(&as_charset(a[i - 1]).unwrap().ranges.borrow(), &cs.ranges.borrow());
        }
    }
    Ok(Value::bool(holds))
}

fn adjoin(subr: &str, target: &CharSet, a: &[Value], add: bool) -> R<()> {
    let mut changes = Vec::with_capacity(a.len() - 1);
    for v in &a[1..] {
        match v.as_char() {
            Some(c) => changes.push((c as u32, c as u32)),
            None => return error::wrong_type(subr, 1, *v),
        }
    }
    let changes = normalize(changes);
    let current = target.snapshot();
    target.replace(if add { union(&current, &changes) } else { difference(&current, &changes) });
    Ok(())
}

fn cursor_arg(subr: &str, pos: usize, v: Value) -> R<&'static Cursor> {
    match v.downcast::<Cursor>() {
        Some(c) => Ok(c),
        None => error::wrong_type(subr, pos, v),
    }
}

/// The position of a cursor that still points into `cs`.
fn cursor_position(subr: &str, cs: &CharSet, cursor: Value) -> R<(usize, u32)> {
    let position = cursor_arg(subr, 2, cursor)?.at.get();
    match position {
        Some((range, n)) if cs.ranges.borrow().get(range).is_some_and(|&(lo, hi)| (lo..=hi).contains(&n)) => Ok((range, n)),
        _ => error::misc(subr, "invalid character set cursor: ~A", &[cursor]),
    }
}

struct Standard {
    letter: &'static CharSet,
    digit: &'static CharSet,
    whitespace: &'static CharSet,
    upper_case: &'static CharSet,
    lower_case: &'static CharSet,
    graphic: &'static CharSet,
}

thread_local! {
    static STANDARD: Cell<Option<&'static Standard>> = const { Cell::new(None) };
}

/// Decodes a table of `(gap to the previous range, length - 1)` pairs.
fn decode(table: &[u32]) -> Vec<Range> {
    let mut ranges = Vec::with_capacity(table.len() / 2);
    let mut previous = 0;
    for &[gap, extent] in table.as_chunks::<2>().0 {
        let lo = previous + gap;
        previous = lo + extent;
        ranges.push((lo, previous));
    }
    ranges
}

/// Defines the predefined set `name` and returns it.
fn define(name: &str, ranges: Vec<Range>) -> &'static CharSet {
    let value = Value::foreign(CharSet::new(ranges, false));
    crate::module::defvar(name, value);
    as_charset(value).unwrap()
}

fn standard() -> &'static Standard {
    if let Some(sets) = STANDARD.with(Cell::get) {
        return sets;
    }
    let letter = decode(LETTER);
    let digit = decode(DIGIT);
    let whitespace = decode(WHITESPACE);
    let graphic = decode(GRAPHIC);
    define("char-set:letter+digit", union(&letter, &digit));
    define("char-set:printing", union(&graphic, &whitespace));
    define("char-set:title-case", decode(TITLE_CASE));
    define("char-set:punctuation", decode(PUNCTUATION));
    define("char-set:symbol", decode(SYMBOL));
    define("char-set:blank", decode(BLANK));
    define("char-set:hex-digit", vec![(0x30, 0x39), (0x41, 0x46), (0x61, 0x66)]);
    define("char-set:ascii", vec![(0, 127)]);
    define("char-set:iso-control", vec![(0, 31), (127, 159)]);
    define("char-set:empty", Vec::new());
    define("char-set:full", FULL.to_vec());
    define("char-set:designated", decode(DESIGNATED));
    let sets: &'static Standard = crate::heap::alloc(Standard {
        letter: define("char-set:letter", letter),
        digit: define("char-set:digit", digit),
        whitespace: define("char-set:whitespace", whitespace),
        upper_case: define("char-set:upper-case", decode(UPPER_CASE)),
        lower_case: define("char-set:lower-case", decode(LOWER_CASE)),
        graphic: define("char-set:graphic", graphic),
    });
    STANDARD.with(|s| s.set(Some(sets)));
    sets
}

/// `char-set:whitespace`, the default of the `string-trim` family.
pub fn whitespace() -> &'static CharSet {
    standard().whitespace
}

/// `char-set:graphic`, the default token set of `string-tokenize`.
pub fn graphic() -> &'static CharSet {
    standard().graphic
}

/// `char-alphabetic?`: membership in `char-set:letter`.
#[inline]
pub fn is_letter(c: char) -> bool {
    if c.is_ascii() { c.is_ascii_alphabetic() } else { standard().letter.contains(c) }
}

/// `char-numeric?`: membership in `char-set:digit`.
#[inline]
pub fn is_digit(c: char) -> bool {
    if c.is_ascii() { c.is_ascii_digit() } else { standard().digit.contains(c) }
}

/// `char-whitespace?`: membership in `char-set:whitespace`.
#[inline]
pub fn is_whitespace(c: char) -> bool {
    if c.is_ascii() { matches!(c, '\t'..='\r' | ' ') } else { standard().whitespace.contains(c) }
}

/// `char-upper-case?`: membership in `char-set:upper-case`.
#[inline]
pub fn is_upper_case(c: char) -> bool {
    if c.is_ascii() { c.is_ascii_uppercase() } else { standard().upper_case.contains(c) }
}

/// `char-lower-case?`: membership in `char-set:lower-case`.
#[inline]
pub fn is_lower_case(c: char) -> bool {
    if c.is_ascii() { c.is_ascii_lowercase() } else { standard().lower_case.contains(c) }
}

pub(crate) fn init() {
    standard();

    prim!("char-set?", 1, 0, false, |a| Ok(Value::bool(as_charset(a[0]).is_some())));
    prim!("char-set", 0, 0, true, |a| {
        let mut ranges = Vec::with_capacity(a.len());
        for (i, v) in a.iter().enumerate() {
            match v.as_char() {
                Some(c) => ranges.push((c as u32, c as u32)),
                None => return error::wrong_type("char-set", i + 1, *v),
            }
        }
        Ok(make(normalize(ranges)))
    });
    prim!("char-set-copy", 1, 0, false, |a| Ok(make(set_arg("char-set-copy", 1, a[0])?.snapshot())));
    prim!("char-set-contains?", 2, 0, false, |a| {
        let cs = set_arg("char-set-contains?", 1, a[0])?;
        Ok(Value::bool(cs.contains(char_arg("char-set-contains?", 2, a[1])?)))
    });
    prim!("char-set-size", 1, 0, false, |a| Ok(Value::int(size(&set_arg("char-set-size", 1, a[0])?.ranges.borrow()) as i64)));
    // Not in Guile; kept for SRFI-14 implementations that provide it.
    prim!("char-set-empty?", 1, 0, false, |a| Ok(Value::bool(set_arg("char-set-empty?", 1, a[0])?.ranges.borrow().is_empty())));
    prim!("char-set-hash", 1, 1, false, |a| {
        let ranges = set_arg("char-set-hash", 1, a[0])?.snapshot();
        let bound = match opt_arg(a, 1) {
            Some(b) => match b.as_fixnum() {
                Some(0) => 871,
                Some(n) if n > 0 => n as u64,
                _ => return error::wrong_type("char-set-hash", 2, b),
            },
            None => 871,
        };
        let hash = chars(&ranges).fold(0u64, |hash, c| (c as u64).wrapping_add(hash << 1));
        Ok(Value::int((hash % bound) as i64))
    });

    prim!("list->char-set", 1, 1, false, |a| {
        let base = base_arg("list->char-set", a, 1)?;
        Ok(make(union(&base, &normalize(list_chars("list->char-set", a[0])?))))
    });
    prim!("list->char-set!", 2, 0, false, |a| {
        let target = mutable_arg("list->char-set!", 2, a[1])?;
        target.replace(union(&target.snapshot(), &normalize(list_chars("list->char-set!", a[0])?)));
        Ok(a[1])
    });
    prim!("string->char-set", 1, 1, false, |a| {
        let chars = string_chars("string->char-set", a[0])?;
        Ok(make(union(&base_arg("string->char-set", a, 1)?, &normalize(chars))))
    });
    prim!("string->char-set!", 2, 0, false, |a| {
        let chars = string_chars("string->char-set!", a[0])?;
        let target = mutable_arg("string->char-set!", 2, a[1])?;
        target.replace(union(&target.snapshot(), &normalize(chars)));
        Ok(a[1])
    });
    prim!("ucs-range->char-set", 2, 2, false, |a| {
        let range = ucs_range("ucs-range->char-set", a)?;
        Ok(make(union(&base_arg("ucs-range->char-set", a, 3)?, &range)))
    });
    prim!("ucs-range->char-set!", 4, 0, false, |a| {
        let range = ucs_range("ucs-range->char-set!", a)?;
        let target = mutable_arg("ucs-range->char-set!", 4, a[3])?;
        target.replace(union(&target.snapshot(), &range));
        Ok(a[3])
    });
    prim!("->char-set", 1, 0, false, |a| {
        if as_charset(a[0]).is_some() {
            return Ok(a[0]);
        }
        if let Some(c) = a[0].as_char() {
            return Ok(make(vec![(c as u32, c as u32)]));
        }
        match a[0].get::<SString>() {
            Some(s) => Ok(make(from_chars(s.s.borrow().chars()))),
            None => error::scm_error(sym!("wrong-type-arg"), "", "Wrong type: ~S", Value::list(&[a[0]]), Value::list(&[a[0]])),
        }
    });
    prim!("char-set->list", 1, 0, false, |a| {
        let ranges = set_arg("char-set->list", 1, a[0])?.snapshot();
        Ok(chars(&ranges).rev().fold(Value::NIL, |list, c| Value::cons(Value::char(c), list)))
    });
    prim!("char-set->string", 1, 0, false, |a| {
        let ranges = set_arg("char-set->string", 1, a[0])?.snapshot();
        Ok(Value::string(chars(&ranges).collect()))
    });

    prim!("char-set-adjoin", 1, 0, true, |a| {
        let copy = make(set_arg("char-set-adjoin", 1, a[0])?.snapshot());
        adjoin("char-set-adjoin", as_charset(copy).unwrap(), a, true)?;
        Ok(copy)
    });
    prim!("char-set-delete", 1, 0, true, |a| {
        let copy = make(set_arg("char-set-delete", 1, a[0])?.snapshot());
        adjoin("char-set-delete", as_charset(copy).unwrap(), a, false)?;
        Ok(copy)
    });
    prim!("char-set-adjoin!", 1, 0, true, |a| {
        adjoin("char-set-adjoin!", mutable_arg("char-set-adjoin!", 1, a[0])?, a, true)?;
        Ok(a[0])
    });
    prim!("char-set-delete!", 1, 0, true, |a| {
        adjoin("char-set-delete!", mutable_arg("char-set-delete!", 1, a[0])?, a, false)?;
        Ok(a[0])
    });

    // As in Guile, the set-algebra `!` variants return a fresh set and leave their arguments alone.
    prim!("char-set-complement", 1, 0, false, |a| Ok(make(difference(&FULL, &set_arg("char-set-complement", 1, a[0])?.ranges.borrow()))));
    prim!("char-set-complement!", 1, 0, false, |a| Ok(make(difference(&FULL, &set_arg("char-set-complement!", 1, a[0])?.ranges.borrow()))));
    prim!("char-set-union", 0, 0, true, |a| fold_sets("char-set-union", a, union));
    prim!("char-set-union!", 1, 0, true, |a| fold_sets("char-set-union!", a, union));
    prim!("char-set-intersection", 0, 0, true, |a| fold_sets("char-set-intersection", a, intersection));
    prim!("char-set-intersection!", 1, 0, true, |a| fold_sets("char-set-intersection!", a, intersection));
    prim!("char-set-difference", 1, 0, true, |a| fold_sets("char-set-difference", a, difference));
    prim!("char-set-difference!", 1, 0, true, |a| fold_sets("char-set-difference!", a, difference));
    prim!("char-set-xor", 0, 0, true, |a| fold_sets("char-set-xor", a, xor));
    prim!("char-set-xor!", 1, 0, true, |a| fold_sets("char-set-xor!", a, xor));
    prim!("char-set=", 0, 0, true, |a| compare_sets("char-set=", a, |x, y| x == y));
    prim!("char-set<=", 0, 0, true, |a| compare_sets("char-set<=", a, |x, y| difference(x, y).is_empty()));

    prim!("char-set-fold", 3, 0, false, |a| {
        let kons = proc_arg("char-set-fold", 1, a[0])?;
        let ranges = set_arg("char-set-fold", 3, a[2])?.snapshot();
        let mut acc = a[1];
        for c in chars(&ranges) {
            acc = apply(kons, &[Value::char(c), acc])?;
        }
        Ok(acc)
    });
    prim!("char-set-unfold", 4, 1, false, |a| {
        let base = base_arg("char-set-unfold", a, 4)?;
        Ok(make(union(&base, &normalize(unfolded(a)?))))
    });
    prim!("char-set-unfold!", 5, 0, false, |a| {
        let target = mutable_arg("char-set-unfold!", 5, a[4])?;
        let added = normalize(unfolded(a)?);
        target.replace(union(&target.snapshot(), &added));
        Ok(a[4])
    });
    prim!("char-set-for-each", 2, 0, false, |a| {
        let proc = proc_arg("char-set-for-each", 1, a[0])?;
        let ranges = set_arg("char-set-for-each", 2, a[1])?.snapshot();
        for c in chars(&ranges) {
            apply(proc, &[Value::char(c)])?;
        }
        Ok(Value::UNSPECIFIED)
    });
    prim!("char-set-map", 2, 0, false, |a| {
        let proc = proc_arg("char-set-map", 1, a[0])?;
        let ranges = set_arg("char-set-map", 2, a[1])?.snapshot();
        let mut out = Vec::new();
        for c in chars(&ranges) {
            match apply(proc, &[Value::char(c)])?.as_char() {
                Some(mapped) => out.push((mapped as u32, mapped as u32)),
                None => return non_char("char-set-map", proc),
            }
        }
        Ok(make(normalize(out)))
    });
    prim!("char-set-filter", 2, 1, false, |a| {
        let base = base_arg("char-set-filter", a, 2)?;
        Ok(make(union(&base, &filtered("char-set-filter", a)?)))
    });
    prim!("char-set-filter!", 3, 0, false, |a| {
        let target = mutable_arg("char-set-filter!", 3, a[2])?;
        let added = filtered("char-set-filter!", a)?;
        target.replace(union(&target.snapshot(), &added));
        Ok(a[2])
    });
    prim!("char-set-count", 2, 0, false, |a| {
        let pred = proc_arg("char-set-count", 1, a[0])?;
        let ranges = set_arg("char-set-count", 2, a[1])?.snapshot();
        let mut count = 0;
        for c in chars(&ranges) {
            if apply(pred, &[Value::char(c)])?.is_true() {
                count += 1;
            }
        }
        Ok(Value::int(count))
    });
    prim!("char-set-any", 2, 0, false, |a| {
        let pred = proc_arg("char-set-any", 1, a[0])?;
        let ranges = set_arg("char-set-any", 2, a[1])?.snapshot();
        for c in chars(&ranges) {
            let result = apply(pred, &[Value::char(c)])?;
            if result.is_true() {
                return Ok(result);
            }
        }
        // Guile answers #t for the empty set.
        Ok(Value::bool(ranges.is_empty()))
    });
    prim!("char-set-every", 2, 0, false, |a| {
        let pred = proc_arg("char-set-every", 1, a[0])?;
        let ranges = set_arg("char-set-every", 2, a[1])?.snapshot();
        for c in chars(&ranges) {
            if apply(pred, &[Value::char(c)])?.is_false() {
                return Ok(Value::FALSE);
            }
        }
        Ok(Value::TRUE)
    });

    prim!("char-set-cursor", 1, 0, false, |a| {
        let cs = set_arg("char-set-cursor", 1, a[0])?;
        let at = cs.ranges.borrow().first().map(|&(lo, _)| (0, lo));
        Ok(Value::foreign(Cursor { at: Cell::new(at) }))
    });
    prim!("char-set-ref", 2, 0, false, |a| {
        let cs = set_arg("char-set-ref", 1, a[0])?;
        Ok(code_point(cursor_position("char-set-ref", cs, a[1])?.1))
    });
    // Advances the cursor in place, as Guile does.
    prim!("char-set-cursor-next", 2, 0, false, |a| {
        let cs = set_arg("char-set-cursor-next", 1, a[0])?;
        let (range, n) = cursor_position("char-set-cursor-next", cs, a[1])?;
        let ranges = cs.ranges.borrow();
        let next = if n < ranges[range].1 { Some((range, n + 1)) } else { ranges.get(range + 1).map(|&(lo, _)| (range + 1, lo)) };
        cursor_arg("char-set-cursor-next", 2, a[1])?.at.set(next);
        Ok(a[1])
    });
    prim!("end-of-char-set?", 1, 0, false, |a| Ok(Value::bool(cursor_arg("end-of-char-set?", 1, a[0])?.at.get().is_none())));
}

// Code point ranges of the Unicode category sets, extracted from Guile 3.0.11
// with `char-set->list` so that they agree with it exactly.  Each range is
// stored as its distance from the end of the previous range, followed by its
// length minus one.
const LETTER: &[u32] = &[
    65, 25, 7, 25, 48, 0, 11, 0, 5, 0, 6, 22, 2, 30, 2, 457, 5, 11, 15, 4, 8, 0, 2, 0, 130, 4, 2, 1, 3, 3, 2, 0, 7, 0, 2, 2, 2, 0, 2, 19,
    2, 82, 2, 138, 9, 165, 2, 37, 3, 0, 7, 40, 72, 26, 5, 3, 46, 42, 36, 1, 2, 98, 2, 0, 16, 1, 8, 1, 11, 2, 3, 0, 17, 0, 2, 29, 30, 88,
    12, 0, 25, 32, 10, 1, 5, 0, 6, 21, 5, 0, 10, 0, 4, 0, 24, 24, 8, 10, 6, 23, 2, 5, 18, 41, 59, 53, 4, 0, 19, 0, 8, 9, 16, 15, 5, 7, 3,
    1, 3, 21, 2, 6, 2, 0, 4, 3, 4, 0, 17, 0, 14, 1, 2, 2, 15, 1, 11, 0, 9, 5, 5, 1, 3, 21, 2, 6, 2, 1, 2, 1, 2, 1, 32, 3, 2, 0, 20, 2, 17,
    8, 2, 2, 2, 21, 2, 6, 2, 1, 2, 4, 4, 0, 19, 0, 16, 1, 24, 0, 12, 7, 3, 1, 3, 21, 2, 6, 2, 1, 2, 4, 4, 0, 31, 1, 2, 2, 16, 0, 18, 0, 2,
    5, 4, 2, 2, 3, 4, 1, 2, 0, 2, 1, 4, 1, 4, 2, 4, 11, 23, 0, 53, 7, 2, 2, 2, 22, 2, 15, 4, 0, 27, 2, 3, 0, 3, 1, 31, 0, 5, 7, 2, 2, 2,
    22, 2, 9, 2, 4, 4, 0, 32, 1, 2, 1, 16, 1, 18, 8, 2, 2, 2, 40, 3, 0, 17, 0, 6, 2, 9, 2, 25, 5, 6, 17, 4, 23, 2, 8, 2, 0, 3, 6, 59, 47,
    2, 1, 13, 6, 59, 1, 2, 0, 2, 4, 2, 23, 2, 0, 2, 9, 2, 1, 10, 0, 3, 4, 2, 0, 22, 3, 33, 0, 64, 7, 2, 35, 28, 4, 116, 42, 21, 0, 17, 5,
    5, 3, 4, 0, 4, 1, 8, 2, 5, 12, 13, 0, 18, 37, 2, 0, 6, 0, 3, 42, 2, 332, 2, 3, 3, 6, 2, 0, 2, 3, 3, 40, 2, 3, 3, 32, 2, 3, 3, 6, 2, 0,
    2, 3, 3, 14, 2, 56, 2, 3, 3, 66, 38, 15, 17, 85, 3, 5, 4, 619, 3, 16, 2, 25, 6, 74, 7, 7, 8, 17, 14, 18, 15, 17, 15, 12, 2, 2, 16, 51,
    36, 0, 5, 0, 68, 88, 8, 4, 3, 33, 2, 0, 6, 69, 11, 30, 50, 29, 3, 4, 12, 43, 5, 25, 55, 22, 10, 52, 83, 0, 94, 46, 18, 7, 55, 29, 14,
    1, 11, 43, 27, 35, 42, 2, 11, 35, 3, 8, 8, 42, 3, 2, 42, 3, 2, 5, 2, 1, 4, 0, 6, 191, 65, 277, 3, 5, 3, 37, 3, 5, 3, 7, 2, 0, 2, 0, 2,
    0, 2, 30, 3, 52, 2, 6, 2, 0, 4, 2, 2, 6, 4, 3, 3, 5, 5, 12, 6, 2, 2, 6, 117, 0, 14, 0, 17, 12, 102, 0, 5, 0, 3, 9, 2, 0, 4, 4, 7, 0, 2,
    0, 2, 0, 2, 3, 2, 10, 3, 3, 6, 4, 5, 0, 53, 1, 2684, 228, 7, 3, 4, 1, 13, 37, 2, 0, 6, 0, 3, 55, 8, 0, 17, 22, 10, 6, 2, 6, 2, 6, 2, 6,
    2, 6, 2, 6, 2, 6, 2, 6, 81, 0, 470, 1, 43, 4, 6, 1, 5, 85, 7, 2, 2, 89, 2, 3, 6, 42, 2, 93, 18, 31, 49, 15, 513, 6591, 65, 22156, 68,
    45, 3, 268, 4, 15, 11, 1, 21, 46, 17, 30, 3, 69, 50, 8, 3, 102, 3, 63, 6, 1, 2, 0, 2, 4, 25, 15, 2, 2, 2, 3, 2, 22, 30, 51, 15, 49, 63,
    5, 4, 0, 2, 1, 12, 27, 11, 22, 26, 28, 8, 46, 29, 0, 17, 4, 2, 9, 11, 4, 2, 40, 24, 2, 2, 7, 21, 22, 4, 0, 4, 49, 2, 0, 4, 1, 3, 4, 3,
    0, 2, 0, 25, 2, 3, 10, 8, 2, 13, 5, 3, 5, 3, 5, 10, 6, 2, 6, 2, 42, 2, 13, 7, 114, 30, 11171, 13, 22, 5, 48, 8453, 365, 3, 105, 39, 6,
    13, 4, 6, 0, 2, 9, 2, 12, 2, 4, 2, 0, 2, 1, 2, 1, 2, 107, 34, 362, 19, 63, 3, 53, 41, 11, 117, 4, 2, 134, 37, 25, 7, 25, 12, 88, 4, 5,
    3, 5, 3, 5, 3, 2, 36, 11, 2, 25, 2, 18, 2, 1, 2, 14, 3, 13, 35, 122, 390, 28, 4, 48, 48, 31, 14, 19, 2, 7, 7, 37, 11, 29, 3, 35, 5, 7,
    49, 157, 19, 35, 5, 35, 5, 39, 9, 51, 13, 10, 2, 14, 2, 6, 2, 1, 2, 10, 2, 14, 2, 6, 2, 1, 68, 310, 10, 21, 11, 7, 25, 5, 2, 41, 2, 8,
    70, 5, 3, 0, 2, 43, 2, 1, 4, 0, 3, 22, 11, 22, 10, 30, 66, 18, 2, 1, 11, 21, 11, 25, 71, 55, 7, 1, 65, 0, 16, 3, 2, 2, 2, 28, 43, 28,
    4, 28, 36, 7, 2, 27, 28, 53, 11, 21, 11, 18, 14, 17, 111, 72, 56, 50, 14, 50, 14, 35, 349, 41, 7, 1, 79, 28, 11, 0, 9, 21, 43, 17, 47,
    20, 28, 22, 13, 52, 58, 1, 3, 0, 14, 44, 33, 24, 27, 35, 30, 0, 3, 0, 9, 34, 4, 0, 13, 47, 15, 3, 22, 0, 2, 0, 36, 17, 2, 24, 85, 6, 2,
    0, 2, 3, 2, 14, 2, 9, 8, 46, 39, 7, 3, 1, 3, 21, 2, 6, 2, 1, 2, 4, 4, 0, 19, 0, 13, 4, 159, 52, 19, 3, 21, 2, 31, 47, 21, 1, 2, 0, 185,
    46, 42, 3, 37, 47, 21, 0, 60, 42, 14, 0, 72, 26, 38, 6, 186, 43, 117, 63, 32, 7, 3, 0, 3, 7, 2, 1, 2, 23, 16, 0, 2, 0, 95, 7, 3, 38,
    17, 0, 2, 0, 29, 0, 11, 39, 8, 0, 22, 0, 12, 45, 20, 0, 19, 72, 264, 8, 2, 36, 18, 0, 50, 29, 113, 6, 2, 1, 2, 37, 22, 0, 26, 5, 2, 1,
    2, 31, 15, 0, 328, 18, 190, 0, 80, 921, 231, 195, 2637, 96, 16, 1070, 4050, 582, 8634, 568, 8, 30, 18, 78, 18, 29, 19, 47, 17, 3, 32,
    20, 6, 18, 689, 63, 129, 74, 6, 0, 67, 12, 65, 1, 2, 0, 29, 6135, 9, 1237, 43, 8, 8936, 3, 2, 6, 2, 1, 2, 290, 46, 2, 18, 3, 9, 395,
    2309, 106, 6, 12, 4, 8, 8, 9, 5991, 84, 2, 70, 2, 1, 3, 0, 3, 1, 3, 3, 2, 11, 2, 0, 2, 6, 2, 64, 2, 3, 3, 7, 2, 6, 2, 27, 2, 3, 2, 4,
    2, 0, 4, 6, 2, 339, 3, 24, 2, 24, 2, 30, 2, 24, 2, 30, 2, 24, 2, 30, 2, 24, 2, 30, 2, 24, 2, 7, 1845, 30, 482, 44, 11, 6, 17, 0, 322,
    29, 19, 43, 1269, 6, 2, 3, 2, 1, 2, 14, 2, 196, 60, 67, 8, 0, 1205, 3, 2, 26, 2, 1, 2, 0, 3, 0, 2, 9, 2, 3, 2, 0, 2, 0, 7, 0, 5, 0, 2,
    0, 2, 0, 2, 2, 2, 1, 2, 0, 3, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 1, 2, 0, 3, 3, 2, 6, 2, 3, 2, 3, 2, 0, 2, 9, 2, 16, 6, 2, 2, 4, 2, 16,
    4421, 42719, 33, 4152, 8, 221, 3, 5761, 15, 7472, 3104, 541, 1507, 4938,
];
const DIGIT: &[u32] = &[
    48, 9, 1575, 9, 135, 9, 199, 9, 413, 9, 119, 9, 119, 9, 119, 9, 119, 9, 119, 9, 119, 9, 119, 9, 119, 9, 119, 9, 97, 9, 119, 9, 71, 9,
    279, 9, 71, 9, 1863, 9, 39, 9, 301, 9, 129, 9, 167, 9, 7, 9, 183, 9, 87, 9, 135, 9, 7, 9, 35271, 9, 679, 9, 39, 9, 199, 9, 23, 9, 87,
    9, 407, 9, 21271, 9, 1415, 9, 2183, 9, 813, 9, 129, 9, 61, 9, 145, 9, 279, 9, 343, 9, 119, 9, 375, 9, 103, 9, 103, 9, 423, 9, 103, 9,
    759, 9, 247, 9, 71, 9, 19639, 9, 87, 9, 135, 9, 27765, 49, 2369, 9, 423, 9, 1623, 9, 4759, 9,
];
const UPPER_CASE: &[u32] = &[
    65, 25, 102, 22, 2, 6, 34, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2,
    0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 3, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 3, 0, 2, 0, 2, 0, 2, 0, 2, 0,
    2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 1, 2, 0, 2, 0, 4, 1, 2,
    0, 2, 1, 2, 2, 3, 3, 2, 1, 2, 2, 4, 1, 2, 1, 2, 0, 2, 0, 2, 1, 2, 0, 3, 0, 2, 1, 2, 2, 2, 0, 2, 1, 4, 0, 8, 0, 3, 0, 3, 0, 3, 0, 2, 0,
    2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 3, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 3, 0, 3, 0, 2, 2, 2, 0, 2, 0, 2, 0, 2, 0, 2,
    0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0,
    2, 0, 2, 0, 8, 1, 2, 1, 3, 0, 2, 3, 2, 0, 2, 0, 2, 0, 2, 0, 290, 0, 2, 0, 4, 0, 9, 0, 7, 0, 2, 2, 2, 0, 2, 1, 2, 16, 2, 8, 36, 0, 9, 0,
    2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 6, 0, 3, 0, 2, 1, 3, 50, 49, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0,
    2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 10, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2,
    0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 1, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 3, 0,
    2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2,
    0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0,
    2, 0, 2, 0, 3, 37, 2890, 37, 2, 0, 6, 0, 723, 85, 2203, 42, 3, 2, 188, 0, 3, 0, 130, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0,
    2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2,
    0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0,
    2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 10, 0, 2,
    0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0,
    2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2,
    0, 2, 0, 2, 0, 10, 7, 9, 5, 11, 7, 9, 7, 9, 5, 12, 0, 2, 0, 2, 0, 2, 0, 9, 7, 25, 7, 9, 7, 9, 7, 9, 4, 12, 4, 12, 3, 13, 4, 12, 4,
    34372, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0,
    2, 0, 20, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 136, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0,
    4, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2,
    0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 11, 0, 2, 0, 2, 1, 2, 0, 2, 0, 2, 0, 2, 0, 5, 0, 2, 0, 3, 0, 2, 0, 4, 0, 2, 0, 2, 0,
    2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 4, 2, 4, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 3, 2, 0, 7, 0, 6, 0, 2, 0, 29, 0,
    22316, 25, 1222, 39, 137, 35, 157, 10, 2, 14, 2, 6, 2, 1, 1771, 50, 3054, 31, 21889, 31, 31393, 33, 2031, 28, 4, 25, 7, 25, 7, 26, 918,
    0, 789281, 25,
];
const LOWER_CASE: &[u32] = &[
    97, 25, 59, 0, 42, 23, 2, 7, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2,
    0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 1, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 1, 2, 0, 2, 0, 2, 0, 2, 0,
    2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 3, 0, 2, 0, 2, 2, 3,
    0, 2, 0, 3, 0, 4, 1, 5, 0, 3, 0, 4, 2, 3, 0, 3, 0, 2, 0, 2, 0, 3, 0, 3, 0, 2, 0, 3, 0, 4, 0, 2, 0, 3, 1, 3, 0, 2, 0, 7, 0, 3, 0, 3, 0,
    2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 1, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 1, 3, 0, 2, 0, 4, 0, 2, 0, 2, 0, 2,
    0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0,
    2, 0, 2, 0, 2, 0, 2, 6, 3, 0, 3, 1, 2, 0, 5, 0, 2, 0, 2, 0, 2, 0, 2, 18, 2, 16, 2, 0, 2, 9, 2, 12, 2, 3, 7, 0, 3, 1, 2, 0, 3, 8, 3, 1,
    150, 0, 30, 12, 2, 0, 2, 0, 4, 0, 4, 2, 19, 0, 28, 34, 2, 1, 4, 2, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2,
    4, 2, 0, 3, 0, 3, 0, 53, 47, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 10,
    0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0,
    2, 0, 2, 0, 2, 0, 2, 0, 3, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 1, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2,
    0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0,
    2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 49, 40, 2888, 42, 3, 2, 761, 5, 1331, 8, 391, 1,
    12, 2, 434, 8, 122, 0, 6, 1, 8, 3, 2, 1, 6, 2, 67, 21, 2, 1, 2, 1, 2, 27, 48, 0, 9, 7, 2, 1, 3, 0, 3, 17, 13, 0, 2, 0, 2, 0, 2, 0, 2,
    0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0,
    2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2,
    0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0,
    2, 0, 2, 0, 2, 8, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2,
    0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0,
    2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 8, 9, 5, 11, 7, 9, 7, 9, 5, 11, 7, 9, 7, 9, 13, 3, 7, 9, 7, 9, 7, 9, 4, 2, 1, 7, 0, 4, 2, 2, 1,
    9, 3, 3, 1, 9, 7, 11, 2, 2, 1, 34378, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2,
    0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 20, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 136, 0, 2,
    0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 4, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0,
    2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 4, 2, 1, 2, 0, 2, 0, 3, 0, 2, 0, 2, 0, 2, 0, 2,
    0, 5, 0, 2, 0, 3, 0, 2, 2, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 12, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0,
    5, 0, 2, 0, 7, 0, 2, 0, 2, 0, 2, 0, 2, 0, 29, 0, 3, 0, 823, 21, 2, 19, 6, 4, 2, 2, 8, 79, 20289, 6, 13, 4, 1066, 25, 1230, 39, 137, 35,
    156, 10, 2, 14, 2, 6, 2, 1, 1796, 50, 3022, 31, 21889, 31, 28801, 1, 2, 0, 2, 4, 2, 2, 4, 13, 2564, 33, 2146, 0, 892, 0, 789312, 25,
];
const TITLE_CASE: &[u32] = &[453, 0, 3, 0, 3, 0, 39, 0, 7574, 7, 9, 7, 9, 7, 13, 0, 16, 0, 48, 0];
const PUNCTUATION: &[u32] = &[
    33, 2, 2, 5, 2, 3, 11, 1, 4, 1, 27, 2, 2, 0, 28, 0, 2, 0, 36, 0, 6, 0, 4, 0, 11, 1, 4, 0, 4, 0, 703, 0, 9, 0, 467, 5, 42, 1, 52, 0, 2,
    0, 3, 0, 3, 0, 45, 1, 21, 1, 2, 1, 14, 0, 2, 2, 75, 3, 103, 0, 44, 13, 234, 2, 55, 14, 32, 0, 262, 1, 11, 0, 141, 0, 121, 0, 122, 0,
    391, 0, 13, 0, 368, 0, 91, 0, 11, 1, 169, 14, 2, 0, 38, 3, 72, 0, 75, 4, 5, 1, 112, 5, 172, 0, 613, 8, 152, 0, 622, 0, 45, 1, 79, 2,
    72, 1, 158, 2, 2, 2, 38, 10, 314, 1, 217, 1, 129, 6, 2, 5, 173, 6, 29, 1, 126, 3, 60, 4, 63, 1, 65, 7, 12, 0, 829, 23, 9, 19, 2, 12, 2,
    11, 31, 1, 15, 1, 634, 3, 30, 1, 1086, 13, 80, 1, 32, 9, 404, 21, 64, 3, 33, 1, 764, 3, 2, 1, 113, 0, 144, 46, 2, 31, 3, 11, 420, 2, 5,
    9, 3, 11, 17, 0, 13, 0, 99, 0, 91, 0, 29699, 1, 270, 2, 100, 0, 11, 0, 116, 5, 381, 3, 87, 1, 41, 2, 2, 0, 50, 1, 48, 0, 98, 12, 17, 1,
    125, 3, 127, 1, 17, 1, 250, 0, 20819, 1, 209, 9, 23, 34, 2, 13, 2, 0, 5, 0, 2, 1, 150, 2, 2, 5, 2, 3, 11, 1, 4, 1, 27, 2, 2, 0, 28, 0,
    2, 0, 2, 6, 411, 2, 669, 0, 49, 0, 415, 0, 744, 0, 200, 0, 32, 0, 273, 8, 39, 0, 113, 6, 67, 6, 90, 3, 785, 0, 168, 4, 45, 3, 190, 6,
    110, 1, 2, 3, 127, 3, 49, 1, 80, 3, 5, 0, 14, 0, 2, 2, 89, 5, 108, 0, 418, 4, 11, 1, 2, 0, 105, 0, 251, 22, 106, 2, 29, 12, 77, 0, 131,
    2, 253, 0, 265, 2, 156, 0, 93, 7, 84, 2, 2, 4, 415, 4, 43, 1, 646, 1, 263, 0, 1137, 4, 2941, 1, 14972, 1, 134, 0, 66, 4, 9, 0, 851, 3,
    328, 0, 19645, 0, 7656, 4, 3795, 1,
];
const SYMBOL: &[u32] = &[
    36, 0, 7, 0, 17, 2, 32, 0, 2, 0, 28, 0, 2, 0, 36, 4, 2, 1, 3, 0, 2, 3, 3, 0, 4, 0, 31, 0, 32, 0, 459, 3, 13, 13, 6, 6, 2, 0, 2, 16,
    118, 0, 15, 1, 113, 0, 140, 0, 267, 2, 119, 2, 3, 0, 3, 1, 207, 0, 11, 0, 20, 1, 248, 0, 8, 1, 137, 0, 362, 1, 7, 1, 246, 0, 127, 0,
    131, 7, 133, 0, 208, 0, 42, 0, 198, 0, 194, 2, 16, 0, 2, 2, 3, 5, 21, 0, 2, 0, 2, 0, 134, 7, 2, 5, 2, 1, 6, 3, 198, 1, 753, 9, 724, 0,
    366, 0, 357, 0, 158, 33, 354, 9, 10, 8, 1089, 0, 2, 2, 12, 2, 14, 2, 14, 2, 14, 1, 70, 0, 14, 0, 40, 2, 14, 2, 20, 32, 64, 1, 2, 3, 2,
    1, 11, 0, 2, 2, 6, 5, 2, 0, 2, 0, 2, 0, 5, 0, 12, 1, 5, 4, 6, 3, 2, 0, 59, 1, 5, 375, 5, 28, 3, 251, 26, 10, 82, 77, 23, 615, 45, 48,
    3, 30, 11, 402, 23, 62, 5, 31, 3, 373, 3, 31, 2, 104, 230, 5, 358, 1, 47, 25, 2, 88, 13, 213, 27, 11, 9, 0, 14, 1, 13, 0, 22, 1, 7, 1,
    92, 1, 244, 1, 5, 9, 33, 35, 29, 30, 12, 29, 9, 0, 16, 31, 11, 38, 16, 319, 6593, 63, 22161, 54, 570, 22, 10, 1, 104, 1, 158, 3, 11, 3,
    574, 2, 226, 0, 15, 1, 20414, 0, 137, 16, 382, 15, 128, 0, 45, 3, 99, 0, 2, 2, 3, 0, 155, 0, 7, 0, 17, 2, 32, 0, 2, 0, 28, 0, 2, 0,
    130, 6, 2, 6, 14, 1, 314, 8, 58, 16, 3, 2, 2, 12, 4, 0, 48, 44, 1659, 1, 592, 0, 3191, 0, 2198, 28, 19275, 3, 6, 0, 20823, 0, 4788,
    115, 61, 245, 11, 38, 3, 59, 6, 2, 23, 1, 8, 29, 5, 60, 22, 65, 4, 0, 187, 86, 875, 0, 26, 0, 32, 0, 26, 0, 32, 0, 26, 0, 32, 0, 26, 0,
    32, 0, 26, 0, 61, 511, 56, 3, 51, 7, 2, 13, 2, 1, 1737, 0, 432, 0, 2477, 0, 4, 0, 126, 0, 450, 1, 271, 43, 5, 99, 13, 14, 3, 14, 2, 14,
    2, 36, 24, 160, 57, 28, 14, 43, 5, 8, 8, 1, 15, 5, 155, 983, 6, 15, 4, 12, 4, 115, 13, 88, 8, 11, 5, 0, 16, 11, 5, 55, 9, 9, 7, 39, 9,
    29, 3, 1, 79, 339, 13, 13, 3, 4, 4, 4, 4, 6, 10, 28, 4, 10, 6, 5, 11, 9, 7, 7, 9, 6, 10, 146, 2, 54,
];
const GRAPHIC: &[u32] = &[
    33, 93, 35, 11, 2, 713, 3, 5, 5, 6, 2, 0, 2, 19, 2, 396, 2, 37, 3, 49, 3, 2, 2, 54, 9, 26, 5, 5, 18, 21, 2, 191, 2, 47, 3, 58, 3, 100,
    15, 58, 3, 48, 3, 14, 2, 27, 3, 0, 2, 10, 6, 30, 10, 73, 2, 160, 2, 7, 3, 1, 3, 21, 2, 6, 2, 0, 4, 3, 3, 8, 3, 1, 3, 3, 9, 0, 5, 1, 2,
    4, 3, 24, 3, 2, 2, 5, 5, 1, 3, 21, 2, 6, 2, 1, 2, 1, 2, 1, 3, 0, 2, 4, 5, 1, 3, 2, 4, 0, 8, 3, 2, 0, 8, 16, 11, 2, 2, 8, 2, 2, 2, 21,
    2, 6, 2, 1, 2, 4, 3, 9, 2, 2, 2, 2, 3, 0, 16, 3, 3, 11, 8, 6, 2, 2, 2, 7, 3, 1, 3, 21, 2, 6, 2, 1, 2, 4, 3, 8, 3, 1, 3, 2, 8, 2, 5, 1,
    2, 4, 3, 17, 11, 1, 2, 5, 4, 2, 2, 3, 4, 1, 2, 0, 2, 1, 4, 1, 4, 2, 4, 11, 5, 4, 4, 2, 2, 3, 3, 0, 7, 0, 15, 20, 6, 12, 2, 2, 2, 22, 2,
    15, 3, 8, 2, 2, 2, 3, 8, 1, 2, 2, 3, 0, 3, 3, 3, 9, 8, 21, 2, 2, 2, 22, 2, 9, 2, 4, 3, 8, 2, 2, 2, 3, 8, 1, 7, 1, 2, 3, 3, 9, 2, 1, 14,
    12, 2, 2, 2, 50, 2, 2, 2, 5, 5, 15, 3, 25, 2, 2, 2, 17, 4, 23, 2, 8, 2, 0, 3, 6, 4, 0, 5, 5, 2, 0, 2, 7, 7, 9, 3, 2, 13, 57, 5, 28, 38,
    1, 2, 0, 2, 4, 2, 23, 2, 0, 2, 22, 3, 4, 2, 0, 2, 5, 3, 9, 3, 3, 33, 71, 2, 35, 5, 38, 2, 35, 2, 14, 2, 12, 38, 197, 2, 0, 6, 0, 3,
    376, 2, 3, 3, 6, 2, 0, 2, 3, 3, 40, 2, 3, 3, 32, 2, 3, 3, 6, 2, 0, 2, 3, 3, 14, 2, 56, 2, 3, 3, 66, 3, 31, 4, 25, 7, 85, 3, 5, 3, 639,
    2, 27, 4, 88, 8, 21, 10, 23, 10, 19, 13, 12, 2, 2, 2, 1, 13, 93, 3, 9, 7, 9, 7, 13, 2, 10, 7, 88, 8, 42, 6, 69, 11, 30, 2, 11, 5, 11,
    5, 0, 4, 41, 3, 4, 12, 43, 5, 25, 7, 10, 4, 61, 3, 64, 2, 28, 3, 10, 7, 9, 7, 13, 3, 30, 50, 76, 4, 46, 2, 115, 9, 59, 4, 14, 4, 59, 8,
    42, 3, 10, 9, 42, 6, 533, 3, 5, 3, 37, 3, 5, 3, 7, 2, 0, 2, 0, 2, 0, 2, 30, 3, 52, 2, 14, 2, 13, 3, 5, 2, 18, 3, 2, 2, 8, 18, 23, 9,
    46, 18, 1, 3, 26, 2, 12, 4, 32, 16, 32, 16, 139, 5, 662, 26, 10, 22, 1811, 3, 31, 2, 348, 6, 44, 2, 0, 6, 0, 3, 55, 8, 1, 15, 23, 10,
    6, 2, 6, 2, 6, 2, 6, 2, 6, 2, 6, 2, 6, 2, 6, 2, 125, 35, 25, 2, 88, 13, 213, 27, 11, 6, 62, 2, 85, 3, 102, 6, 42, 2, 93, 2, 83, 13, 46,
    2, 29292, 4, 54, 10, 347, 21, 183, 9, 202, 6, 1, 2, 0, 2, 4, 25, 58, 4, 9, 7, 55, 9, 69, 9, 11, 7, 115, 12, 29, 4, 77, 2, 10, 5, 32, 2,
    54, 10, 13, 3, 9, 3, 102, 25, 27, 11, 5, 3, 5, 3, 5, 10, 6, 2, 6, 2, 59, 5, 125, 3, 9, 7, 11171, 13, 22, 5, 48, 8453, 365, 3, 105, 39,
    6, 13, 4, 6, 25, 2, 4, 2, 0, 2, 1, 2, 1, 2, 124, 17, 444, 3, 53, 8, 0, 33, 41, 7, 50, 2, 18, 2, 3, 5, 4, 2, 134, 5, 189, 4, 5, 3, 5, 3,
    5, 3, 2, 4, 6, 2, 6, 14, 1, 3, 11, 2, 25, 2, 18, 2, 1, 2, 14, 3, 13, 35, 122, 6, 2, 5, 44, 4, 87, 2, 12, 4, 0, 48, 45, 131, 28, 4, 48,
    16, 27, 5, 35, 10, 29, 6, 42, 6, 29, 2, 36, 5, 13, 43, 157, 3, 9, 7, 35, 5, 35, 5, 39, 9, 51, 12, 11, 2, 14, 2, 6, 2, 1, 2, 10, 2, 14,
    2, 6, 2, 1, 68, 310, 10, 21, 11, 7, 25, 5, 2, 41, 2, 8, 70, 5, 3, 0, 2, 43, 2, 1, 4, 0, 3, 22, 2, 71, 9, 8, 49, 18, 2, 1, 6, 32, 4, 26,
    6, 0, 65, 55, 5, 19, 3, 49, 2, 1, 6, 7, 2, 2, 2, 28, 3, 2, 5, 9, 8, 8, 8, 63, 33, 38, 5, 11, 10, 53, 4, 28, 3, 26, 6, 25, 8, 3, 13, 6,
    81, 72, 56, 50, 14, 50, 8, 45, 9, 9, 295, 30, 2, 41, 2, 2, 3, 1, 79, 39, 9, 41, 23, 25, 39, 27, 21, 22, 10, 77, 5, 35, 10, 61, 2, 4,
    14, 24, 8, 9, 7, 52, 2, 17, 9, 38, 10, 95, 2, 19, 12, 17, 2, 43, 66, 6, 2, 0, 2, 3, 2, 14, 2, 10, 7, 58, 6, 9, 7, 3, 2, 7, 3, 1, 3, 21,
    2, 6, 2, 1, 2, 4, 2, 9, 3, 1, 3, 2, 3, 0, 7, 0, 6, 6, 3, 6, 4, 4, 140, 91, 2, 4, 31, 71, 9, 9, 167, 53, 3, 37, 35, 68, 12, 9, 7, 12,
    20, 57, 7, 9, 55, 26, 3, 14, 5, 22, 186, 59, 101, 82, 13, 7, 3, 0, 3, 7, 2, 1, 2, 29, 2, 1, 3, 11, 10, 9, 71, 7, 3, 45, 3, 10, 28, 71,
    9, 82, 14, 72, 264, 8, 2, 44, 2, 13, 11, 28, 4, 31, 3, 21, 2, 13, 74, 6, 2, 1, 2, 43, 4, 0, 2, 1, 2, 8, 9, 9, 7, 5, 2, 1, 2, 36, 2, 1,
    2, 5, 8, 9, 311, 24, 184, 0, 16, 49, 14, 922, 103, 110, 2, 4, 12, 195, 2637, 98, 14, 1070, 4050, 582, 8634, 568, 8, 30, 2, 9, 5, 80, 2,
    9, 7, 29, 3, 5, 11, 69, 11, 9, 2, 6, 2, 20, 6, 18, 689, 90, 102, 74, 5, 56, 8, 16, 65, 4, 12, 1, 15, 6135, 9, 1237, 43, 8, 8936, 3, 2,
    6, 2, 1, 2, 290, 46, 2, 18, 3, 9, 395, 2309, 106, 6, 12, 4, 8, 8, 9, 3, 3, 4705, 45, 3, 22, 10, 115, 61, 245, 11, 38, 3, 73, 9, 111,
    22, 69, 155, 19, 13, 86, 10, 24, 136, 84, 2, 70, 2, 1, 3, 0, 3, 1, 3, 3, 2, 11, 2, 0, 2, 6, 2, 64, 2, 3, 3, 7, 2, 6, 2, 27, 2, 3, 2, 4,
    2, 0, 4, 6, 2, 339, 3, 291, 3, 701, 16, 4, 2, 14, 1105, 30, 226, 6, 2, 16, 3, 6, 2, 1, 2, 4, 214, 44, 4, 13, 3, 9, 5, 1, 321, 30, 18,
    57, 6, 0, 1249, 6, 2, 3, 2, 1, 2, 14, 2, 196, 3, 15, 42, 75, 5, 9, 5, 1, 786, 67, 77, 60, 195, 3, 2, 26, 2, 1, 2, 0, 3, 0, 2, 9, 2, 3,
    2, 0, 2, 0, 7, 0, 5, 0, 2, 0, 2, 0, 2, 2, 2, 1, 2, 0, 3, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 1, 2, 0, 3, 3, 2, 6, 2, 3, 2, 3, 2, 0, 2, 9, 2,
    16, 6, 2, 2, 4, 2, 16, 53, 1, 271, 43, 5, 99, 13, 14, 3, 14, 2, 14, 2, 36, 11, 173, 57, 28, 14, 43, 5, 8, 8, 1, 15, 5, 155, 983, 6, 15,
    4, 12, 4, 115, 13, 88, 8, 11, 5, 0, 16, 11, 5, 55, 9, 9, 7, 39, 9, 29, 3, 1, 79, 339, 13, 13, 3, 4, 4, 4, 4, 6, 10, 28, 4, 10, 6, 5,
    11, 9, 7, 7, 9, 6, 10, 146, 2, 54, 38, 9, 1031, 42719, 33, 4152, 8, 221, 3, 5761, 15, 7472, 3104, 541, 1507, 4938, 716214, 239,
];
const DESIGNATED: &[u32] = &[
    0, 887, 3, 5, 5, 6, 2, 0, 2, 19, 2, 396, 2, 37, 3, 49, 3, 2, 2, 54, 9, 26, 5, 5, 12, 269, 2, 59, 3, 100, 15, 58, 3, 48, 3, 14, 2, 27,
    3, 0, 2, 10, 6, 30, 2, 1, 7, 235, 2, 7, 3, 1, 3, 21, 2, 6, 2, 0, 4, 3, 3, 8, 3, 1, 3, 3, 9, 0, 5, 1, 2, 4, 3, 24, 3, 2, 2, 5, 5, 1, 3,
    21, 2, 6, 2, 1, 2, 1, 2, 1, 3, 0, 2, 4, 5, 1, 3, 2, 4, 0, 8, 3, 2, 0, 8, 16, 11, 2, 2, 8, 2, 2, 2, 21, 2, 6, 2, 1, 2, 4, 3, 9, 2, 2, 2,
    2, 3, 0, 16, 3, 3, 11, 8, 6, 2, 2, 2, 7, 3, 1, 3, 21, 2, 6, 2, 1, 2, 4, 3, 8, 3, 1, 3, 2, 8, 2, 5, 1, 2, 4, 3, 17, 11, 1, 2, 5, 4, 2,
    2, 3, 4, 1, 2, 0, 2, 1, 4, 1, 4, 2, 4, 11, 5, 4, 4, 2, 2, 3, 3, 0, 7, 0, 15, 20, 6, 12, 2, 2, 2, 22, 2, 15, 3, 8, 2, 2, 2, 3, 8, 1, 2,
    2, 3, 0, 3, 3, 3, 9, 8, 21, 2, 2, 2, 22, 2, 9, 2, 4, 3, 8, 2, 2, 2, 3, 8, 1, 7, 1, 2, 3, 3, 9, 2, 1, 14, 12, 2, 2, 2, 50, 2, 2, 2, 5,
    5, 15, 3, 25, 2, 2, 2, 17, 4, 23, 2, 8, 2, 0, 3, 6, 4, 0, 5, 5, 2, 0, 2, 7, 7, 9, 3, 2, 13, 57, 5, 28, 38, 1, 2, 0, 2, 4, 2, 23, 2, 0,
    2, 22, 3, 4, 2, 0, 2, 5, 3, 9, 3, 3, 33, 71, 2, 35, 5, 38, 2, 35, 2, 14, 2, 12, 38, 197, 2, 0, 6, 0, 3, 376, 2, 3, 3, 6, 2, 0, 2, 3, 3,
    40, 2, 3, 3, 32, 2, 3, 3, 6, 2, 0, 2, 3, 3, 14, 2, 56, 2, 3, 3, 66, 3, 31, 4, 25, 7, 85, 3, 5, 3, 668, 4, 88, 8, 21, 10, 23, 10, 19,
    13, 12, 2, 2, 2, 1, 13, 93, 3, 9, 7, 9, 7, 25, 7, 88, 8, 42, 6, 69, 11, 30, 2, 11, 5, 11, 5, 0, 4, 41, 3, 4, 12, 43, 5, 25, 7, 10, 4,
    61, 3, 64, 2, 28, 3, 10, 7, 9, 7, 13, 3, 30, 50, 76, 4, 46, 2, 115, 9, 59, 4, 14, 4, 59, 8, 42, 3, 10, 9, 42, 6, 533, 3, 5, 3, 37, 3,
    5, 3, 7, 2, 0, 2, 0, 2, 0, 2, 30, 3, 52, 2, 14, 2, 13, 3, 5, 2, 18, 3, 2, 2, 8, 2, 100, 2, 11, 3, 26, 2, 12, 4, 32, 16, 32, 16, 139, 5,
    662, 26, 10, 22, 1811, 3, 31, 2, 348, 6, 44, 2, 0, 6, 0, 3, 55, 8, 1, 15, 23, 10, 6, 2, 6, 2, 6, 2, 6, 2, 6, 2, 6, 2, 6, 2, 6, 2, 125,
    35, 25, 2, 88, 13, 213, 27, 11, 5, 63, 2, 85, 3, 102, 6, 42, 2, 93, 2, 83, 13, 46, 2, 29292, 4, 54, 10, 347, 21, 183, 9, 202, 6, 1, 2,
    0, 2, 4, 25, 58, 4, 9, 7, 55, 9, 69, 9, 11, 7, 115, 12, 29, 4, 77, 2, 10, 5, 32, 2, 54, 10, 13, 3, 9, 3, 102, 25, 27, 11, 5, 3, 5, 3,
    5, 10, 6, 2, 6, 2, 59, 5, 125, 3, 9, 7, 11171, 13, 22, 5, 48, 2053, 6765, 3, 105, 39, 6, 13, 4, 6, 25, 2, 4, 2, 0, 2, 1, 2, 1, 2, 124,
    17, 444, 3, 53, 8, 0, 33, 41, 7, 50, 2, 18, 2, 3, 5, 4, 2, 134, 3, 0, 2, 189, 4, 5, 3, 5, 3, 5, 3, 2, 4, 6, 2, 6, 11, 4, 3, 11, 2, 25,
    2, 18, 2, 1, 2, 14, 3, 13, 35, 122, 6, 2, 5, 44, 4, 87, 2, 12, 4, 0, 48, 45, 131, 28, 4, 48, 16, 27, 5, 35, 10, 29, 6, 42, 6, 29, 2,
    36, 5, 13, 43, 157, 3, 9, 7, 35, 5, 35, 5, 39, 9, 51, 12, 11, 2, 14, 2, 6, 2, 1, 2, 10, 2, 14, 2, 6, 2, 1, 68, 310, 10, 21, 11, 7, 25,
    5, 2, 41, 2, 8, 70, 5, 3, 0, 2, 43, 2, 1, 4, 0, 3, 22, 2, 71, 9, 8, 49, 18, 2, 1, 6, 32, 4, 26, 6, 0, 65, 55, 5, 19, 3, 49, 2, 1, 6, 7,
    2, 2, 2, 28, 3, 2, 5, 9, 8, 8, 8, 63, 33, 38, 5, 11, 10, 53, 4, 28, 3, 26, 6, 25, 8, 3, 13, 6, 81, 72, 56, 50, 14, 50, 8, 45, 9, 9,
    295, 30, 2, 41, 2, 2, 3, 1, 79, 39, 9, 41, 23, 25, 39, 27, 21, 22, 10, 77, 5, 35, 10, 67, 11, 0, 3, 24, 8, 9, 7, 52, 2, 17, 9, 38, 10,
    95, 2, 19, 12, 17, 2, 43, 66, 6, 2, 0, 2, 3, 2, 14, 2, 10, 7, 58, 6, 9, 7, 3, 2, 7, 3, 1, 3, 21, 2, 6, 2, 1, 2, 4, 2, 9, 3, 1, 3, 2, 3,
    0, 7, 0, 6, 6, 3, 6, 4, 4, 140, 91, 2, 4, 31, 71, 9, 9, 167, 53, 3, 37, 35, 68, 12, 9, 7, 12, 20, 57, 7, 9, 55, 26, 3, 14, 5, 22, 186,
    59, 101, 82, 13, 7, 3, 0, 3, 7, 2, 1, 2, 29, 2, 1, 3, 11, 10, 9, 71, 7, 3, 45, 3, 10, 28, 71, 9, 82, 14, 72, 264, 8, 2, 44, 2, 13, 11,
    28, 4, 31, 3, 21, 2, 13, 74, 6, 2, 1, 2, 43, 4, 0, 2, 1, 2, 8, 9, 9, 7, 5, 2, 1, 2, 36, 2, 1, 2, 5, 8, 9, 311, 24, 184, 0, 16, 49, 14,
    922, 103, 110, 2, 4, 12, 195, 2637, 98, 14, 1070, 2, 8, 4040, 582, 8634, 568, 8, 30, 2, 9, 5, 80, 2, 9, 7, 29, 3, 5, 11, 69, 11, 9, 2,
    6, 2, 20, 6, 18, 689, 90, 102, 74, 5, 56, 8, 16, 65, 4, 12, 1, 15, 6135, 9, 1237, 43, 8, 8936, 3, 2, 6, 2, 1, 2, 290, 46, 2, 18, 3, 9,
    395, 2309, 106, 6, 12, 4, 8, 8, 9, 3, 7, 4701, 45, 3, 22, 10, 115, 61, 245, 11, 38, 3, 193, 22, 69, 155, 19, 13, 86, 10, 24, 136, 84,
    2, 70, 2, 1, 3, 0, 3, 1, 3, 3, 2, 11, 2, 0, 2, 6, 2, 64, 2, 3, 3, 7, 2, 6, 2, 27, 2, 3, 2, 4, 2, 0, 4, 6, 2, 339, 3, 291, 3, 701, 16,
    4, 2, 14, 1105, 30, 226, 6, 2, 16, 3, 6, 2, 1, 2, 4, 214, 44, 4, 13, 3, 9, 5, 1, 321, 30, 18, 57, 6, 0, 1249, 6, 2, 3, 2, 1, 2, 14, 2,
    196, 3, 15, 42, 75, 5, 9, 5, 1, 786, 67, 77, 60, 195, 3, 2, 26, 2, 1, 2, 0, 3, 0, 2, 9, 2, 3, 2, 0, 2, 0, 7, 0, 5, 0, 2, 0, 2, 0, 2, 2,
    2, 1, 2, 0, 3, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 1, 2, 0, 3, 3, 2, 6, 2, 3, 2, 3, 2, 0, 2, 9, 2, 16, 6, 2, 2, 4, 2, 16, 53, 1, 271, 43, 5,
    99, 13, 14, 3, 14, 2, 14, 2, 36, 11, 173, 57, 28, 14, 43, 5, 8, 8, 1, 15, 5, 155, 983, 6, 15, 4, 12, 4, 115, 13, 88, 8, 11, 5, 0, 16,
    11, 5, 55, 9, 9, 7, 39, 9, 29, 3, 1, 79, 339, 13, 13, 3, 4, 4, 4, 4, 6, 10, 28, 4, 10, 6, 5, 11, 9, 7, 7, 9, 6, 10, 146, 2, 54, 38, 9,
    1031, 42719, 33, 4152, 8, 221, 3, 5761, 15, 7472, 3104, 541, 1507, 4938, 715959, 0, 31, 95, 129, 239, 65041, 65533, 3, 65533,
];
const WHITESPACE: &[u32] = &[9, 4, 19, 0, 128, 0, 5600, 0, 2432, 10, 30, 1, 6, 0, 48, 0, 4001, 0];
const BLANK: &[u32] = &[9, 0, 23, 0, 128, 0, 5600, 0, 2432, 10, 37, 0, 48, 0, 4001, 0];
