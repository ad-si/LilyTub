//! Strings, characters, symbols and keywords (R5RS, Guile core, SRFI-13).
//!
//! Scheme indexes strings by character while the contents are stored as
//! UTF-8, so every procedure first resolves its optional start/end arguments
//! into a [`Span`] that carries both character and byte positions.  For ASCII
//! strings the two coincide and no scanning is needed.

use std::cell::RefCell;
use std::cmp::Ordering;
use std::ops::Range;
use std::rc::Rc;

use crate::error::{self, R};
use crate::eval::apply;
use crate::prims::charset::{self, CharSet};
use crate::prims::{char_arg, int_arg, native, opt_arg, proc_arg, string_arg, symbol_arg};
use crate::value::{Keyword, SString, Text, Value, gensym, intern, keyword, make_uninterned};
use crate::{number, prim, sym};

fn sstring(subr: &str, pos: usize, v: Value) -> R<&'static SString> {
    match v.get::<SString>() {
        Some(s) => Ok(s),
        None => error::scm_error(
            sym!("wrong-type-arg"),
            subr,
            "Wrong type argument in position ~A (expecting ~A): ~S",
            Value::list(&[Value::int(pos as i64), Value::str("string"), v]),
            Value::list(&[v]),
        ),
    }
}

/// Byte offset of the `index`-th character.
pub fn char_offset(s: &str, index: usize) -> usize {
    nth_offset(s, index, s.is_ascii())
}

pub fn char_len(s: &str) -> usize {
    if s.is_ascii() { s.len() } else { s.chars().count() }
}

/// Byte offset of the `n`-th character of `s`, given whether `s` is ASCII.
pub fn nth_offset(s: &str, n: usize, ascii: bool) -> usize {
    if ascii { n.min(s.len()) } else { s.char_indices().nth(n).map_or(s.len(), |(i, _)| i) }
}

fn range_error<T>(lo: usize, hi: usize, v: Value) -> R<T> {
    error::scm_error(
        sym!("out-of-range"),
        "",
        "Value out of range ~S to< ~S: ~S",
        Value::list(&[Value::int(lo as i64), Value::int(hi.min(i64::MAX as usize) as i64), v]),
        Value::list(&[v]),
    )
}

/// An exact integer within `lo..=hi`.
fn bounded(v: Value, lo: usize, hi: usize) -> R<usize> {
    match v.as_fixnum() {
        Some(n) if n >= 0 && (lo..=hi).contains(&(n as usize)) => Ok(n as usize),
        Some(_) => range_error(lo, hi, v),
        None if number::is_exact_integer(v) => range_error(lo, hi, v),
        None => error::scm_error(
            sym!("wrong-type-arg"),
            "",
            "Wrong type (expecting ~A): ~S",
            Value::list(&[Value::str("exact integer"), v]),
            Value::list(&[v]),
        ),
    }
}

/// Part of a string selected by optional start/end arguments.
#[derive(Clone, Copy)]
struct Span {
    /// Index of the first character and of the one past the last.
    start: usize,
    end: usize,
    /// The same positions as byte offsets.
    bstart: usize,
    bend: usize,
    /// Whether the whole string is ASCII, so that both kinds of positions coincide.
    ascii: bool,
}

impl Span {
    fn len(&self) -> usize {
        self.end - self.start
    }

    /// Character index within the whole string of byte offset `b` of `part`.
    fn char_index(&self, part: &str, b: usize) -> usize {
        self.start + if self.ascii { b } else { part[..b].chars().count() }
    }
}

/// Resolves the optional start/end character indices at `a[idx]` and `a[idx + 1]`.
fn span(s: &str, a: &[Value], idx: usize) -> R<Span> {
    span_of(s, s.is_ascii(), a, idx)
}

/// `span`, given whether `s` is ASCII.
fn span_of(s: &str, ascii: bool, a: &[Value], idx: usize) -> R<Span> {
    let len = if ascii { s.len() } else { s.chars().count() };
    let start = match opt_arg(a, idx) {
        Some(v) => bounded(v, 0, len)?,
        None => 0,
    };
    let end = match opt_arg(a, idx + 1) {
        Some(v) => bounded(v, start, len)?,
        None => len,
    };
    let bstart = nth_offset(s, start, ascii);
    let bend = if end == len { s.len() } else { bstart + nth_offset(&s[bstart..], end - start, ascii) };
    Ok(Span { start, end, bstart, bend, ascii })
}

/// Resolves optional `start`/`end` character indices at argument positions
/// `idx` and `idx + 1` into byte offsets.
pub fn substring_range(_subr: &str, s: &str, a: &[Value], idx: usize) -> R<(usize, usize)> {
    let sp = span(s, a, idx)?;
    Ok((sp.bstart, sp.bend))
}

/// The string at `a[idx]` and its part selected by the optional start/end
/// arguments at `a[range]` and `a[range + 1]`.
fn text_arg(subr: &str, a: &[Value], idx: usize, range: usize) -> R<(&'static SString, Span)> {
    let s = sstring(subr, idx + 1, a[idx])?;
    let text = s.s.borrow();
    let sp = span_of(&text, text.is_ascii(), a, range)?;
    Ok((s, sp))
}

fn copy_part(s: &SString, sp: Span) -> String {
    s.s.borrow()[sp.bstart..sp.bend].to_owned()
}

/// Runs `f` on part of a string.  The part is copied first if `f` may call
/// back into Scheme, since the callee is free to modify the string.
fn with_part<T>(s: &SString, sp: Span, copy: bool, f: impl FnOnce(&str) -> R<T>) -> R<T> {
    if copy { f(&copy_part(s, sp)) } else { f(&s.s.borrow()[sp.bstart..sp.bend]) }
}

/// Runs `f` on the parts of the strings `a[0]` and `a[1]` selected by the
/// optional start/end arguments from `a[idx]` on.
fn with_two_parts<T>(subr: &str, a: &[Value], idx: usize, f: impl FnOnce(&str, &str, Span, Span) -> T) -> R<T> {
    let s1 = sstring(subr, 1, a[0])?;
    let s2 = sstring(subr, 2, a[1])?;
    let (t1, t2) = (s1.s.borrow(), s2.s.borrow());
    let sp1 = span_of(&t1, t1.is_ascii(), a, idx)?;
    let sp2 = span_of(&t2, t2.is_ascii(), a, idx + 2)?;
    Ok(f(&t1[sp1.bstart..sp1.bend], &t2[sp2.bstart..sp2.bend], sp1, sp2))
}

/// Replaces the characters `start..end` of a string.  The positions are
/// resolved afresh because Scheme code may have run since they were checked.
fn replace_chars(s: &SString, start: usize, end: usize, with: &str) {
    let mut text = s.s.borrow_mut();
    let ascii = text.is_ascii();
    let bstart = nth_offset(&text, start, ascii);
    let bend = bstart + nth_offset(&text[bstart..], end.saturating_sub(start), ascii);
    text.to_mut().replace_range(bstart..bend, with);
}

// ---- case mapping -----------------------------------------------------------
//
// Guile maps case one character at a time, so mappings that change the number
// of characters (ß -> SS) or depend on context (final sigma) do not apply.

pub fn char_upcase(c: char) -> char {
    if c.is_ascii() {
        return c.to_ascii_uppercase();
    }
    let mut mapped = c.to_uppercase();
    match (mapped.next(), mapped.next()) {
        (Some(u), None) => u,
        // The full mapping is a sequence; these still have a simple one.
        _ => match c as u32 {
            0x1F80..=0x1F87 | 0x1F90..=0x1F97 | 0x1FA0..=0x1FA7 => char::from_u32(c as u32 + 8).unwrap_or(c),
            0x1FB3 | 0x1FC3 | 0x1FF3 => char::from_u32(c as u32 + 9).unwrap_or(c),
            _ => c,
        },
    }
}

pub fn char_downcase(c: char) -> char {
    if c.is_ascii() { c.to_ascii_lowercase() } else { c.to_lowercase().next().unwrap_or(c) }
}

pub fn char_titlecase(c: char) -> char {
    match c as u32 {
        0x01C4..=0x01C6 => '\u{01C5}',
        0x01C7..=0x01C9 => '\u{01C8}',
        0x01CA..=0x01CC => '\u{01CB}',
        0x01F1..=0x01F3 => '\u{01F2}',
        // Georgian has upper-case letters but no title-case ones.
        0x10D0..=0x10FA | 0x10FD..=0x10FF => c,
        _ => char_upcase(c),
    }
}

/// Capitalises the first letter of every word and lower-cases the others.
pub fn titlecase(part: &str) -> String {
    let mut in_word = false;
    part.chars()
        .map(|c| {
            if !charset::is_letter(c) {
                in_word = false;
                c
            } else if in_word {
                char_downcase(c)
            } else {
                in_word = true;
                char_titlecase(c)
            }
        })
        .collect()
}

/// `(subr s [start end])`: a copy of `s` with the selected part transformed.
fn mapped_copy(subr: &str, a: &[Value], f: impl FnOnce(&str) -> String) -> R {
    let (s, sp) = text_arg(subr, a, 0, 1)?;
    let text = s.s.borrow();
    let mut out = String::with_capacity(text.len());
    out.push_str(&text[..sp.bstart]);
    out.push_str(&f(&text[sp.bstart..sp.bend]));
    out.push_str(&text[sp.bend..]);
    Ok(Value::string(out))
}

/// Transforms the part of the string `a[0]` selected by `a[range]` and
/// `a[range + 1]` in place.
fn map_in_place(subr: &str, a: &[Value], range: usize, f: impl FnOnce(&str) -> String) -> R<()> {
    let (s, sp) = text_arg(subr, a, 0, range)?;
    let mapped = f(&s.s.borrow()[sp.bstart..sp.bend]);
    s.s.borrow_mut().to_mut().replace_range(sp.bstart..sp.bend, &mapped);
    Ok(())
}

// ---- comparison -------------------------------------------------------------

/// Orders two strings by code point, optionally ignoring case.
fn compare(x: &str, y: &str, ci: bool) -> Ordering {
    // UTF-8 preserves code point order.
    if ci { x.chars().map(char_downcase).cmp(y.chars().map(char_downcase)) } else { x.cmp(y) }
}

/// Number of leading characters two strings share and how the strings compare.
fn mismatch(x: &str, y: &str, ci: bool) -> (usize, Ordering) {
    let fold = |c: char| if ci { char_downcase(c) } else { c };
    let (mut xs, mut ys) = (x.chars(), y.chars());
    let mut shared = 0;
    loop {
        match (xs.next(), ys.next()) {
            (Some(c), Some(d)) => match fold(c).cmp(&fold(d)) {
                Ordering::Equal => shared += 1,
                unequal => return (shared, unequal),
            },
            (None, None) => return (shared, Ordering::Equal),
            (None, Some(_)) => return (shared, Ordering::Less),
            (Some(_), None) => return (shared, Ordering::Greater),
        }
    }
}

fn common_suffix(x: &str, y: &str, ci: bool) -> usize {
    let fold = |c: char| if ci { char_downcase(c) } else { c };
    x.chars().rev().zip(y.chars().rev()).take_while(|&(c, d)| fold(c) == fold(d)).count()
}

fn compare_strings(subr: &'static str, a: &[Value], ci: bool, ok: fn(Ordering) -> bool) -> R {
    let mut prev = sstring(subr, 1, a[0])?;
    for (i, v) in a.iter().enumerate().skip(1) {
        let next = sstring(subr, i + 1, *v)?;
        if !ok(compare(&prev.s.borrow(), &next.s.borrow(), ci)) {
            return Ok(Value::FALSE);
        }
        prev = next;
    }
    Ok(Value::TRUE)
}

/// Characters compare case-insensitively by their upper-case forms.
fn compare_chars(subr: &'static str, a: &[Value], ci: bool, ok: fn(Ordering) -> bool) -> R {
    let fold = |c: char| if ci { char_upcase(c) } else { c };
    let mut prev = fold(char_arg(subr, 1, a[0])?);
    for (i, v) in a.iter().enumerate().skip(1) {
        let next = fold(char_arg(subr, i + 1, *v)?);
        if !ok(prev.cmp(&next)) {
            return Ok(Value::FALSE);
        }
        prev = next;
    }
    Ok(Value::TRUE)
}

/// SRFI-13 comparison: `(subr s1 s2 [start1 end1 start2 end2])`.
fn compare_parts(subr: &str, a: &[Value], ci: bool, ok: fn(Ordering) -> bool) -> R {
    with_two_parts(subr, a, 2, |x, y, _, _| Value::bool(ok(compare(x, y, ci))))
}

/// `(subr s1 s2 proc< proc= proc> [start1 end1 start2 end2])`.
fn string_compare(subr: &str, a: &[Value], ci: bool) -> R {
    let (index, order) = with_two_parts(subr, a, 5, |x, y, sp, _| {
        let (shared, order) = mismatch(x, y, ci);
        (sp.start + shared, order)
    })?;
    let proc = match order {
        Ordering::Less => a[2],
        Ordering::Equal => a[3],
        Ordering::Greater => a[4],
    };
    apply(proc, &[Value::int(index as i64)])
}

fn is_prefix(x: &str, y: &str, ci: bool) -> bool {
    if !ci {
        return y.starts_with(x);
    }
    let mut ys = y.chars();
    x.chars().all(|c| ys.next().is_some_and(|d| char_downcase(c) == char_downcase(d)))
}

fn is_suffix(x: &str, y: &str, ci: bool) -> bool {
    if !ci {
        return y.ends_with(x);
    }
    let mut ys = y.chars().rev();
    x.chars().rev().all(|c| ys.next().is_some_and(|d| char_downcase(c) == char_downcase(d)))
}

/// A `string-contains` in a shared buffer: the buffer, the searched bytes
/// in it, the needle and the byte offset found.
type SharedSearch = (Rc<str>, Range<usize>, Box<str>, Option<usize>);

thread_local! {
    /// Recent searches in shared buffers, which are never modified (a
    /// string that shares one copies it before changing), so the result of
    /// a search stays valid; holding the buffer keeps its address from
    /// being reused.  `svg-defs` in `output-svg.scm` searches the whole
    /// SVG font for `</defs>` for each glyph it draws.
    static SHARED_SEARCHES: RefCell<Vec<SharedSearch>> = const { RefCell::new(Vec::new()) };
}

const SHARED_SEARCHES_MAX: usize = 8;

/// `memmem::find`, remembering the result when `hay` lies in `buf`.
fn find_bytes(buf: Option<&Rc<str>>, hay: &str, needle: &str) -> Option<usize> {
    // Short haystacks are cheaper to search than to look up.
    let Some(buf) = buf.filter(|_| hay.len() >= 4096) else {
        return memchr::memmem::find(hay.as_bytes(), needle.as_bytes());
    };
    let start = hay.as_ptr() as usize - buf.as_ptr() as usize;
    let range = start..start + hay.len();
    SHARED_SEARCHES.with(|cache| {
        let mut cache = cache.borrow_mut();
        if let Some((.., found)) = cache.iter().find(|(b, r, n, _)| Rc::ptr_eq(b, buf) && *r == range && **n == *needle) {
            return *found;
        }
        let found = memchr::memmem::find(hay.as_bytes(), needle.as_bytes());
        if cache.len() == SHARED_SEARCHES_MAX {
            cache.remove(0);
        }
        cache.push((buf.clone(), range, needle.into(), found));
        found
    })
}

/// `(subr s1 s2 [start1 end1 start2 end2])`: where `s2` occurs in `s1`.
fn search(subr: &str, a: &[Value], ci: bool) -> R {
    let buf = match &*sstring(subr, 1, a[0])?.s.borrow() {
        Text::Shared { buf, .. } if !ci => Some(buf.clone()),
        _ => None,
    };
    with_two_parts(subr, a, 2, |x, y, sp, _| {
        let found = if ci {
            // Folding maps each character to exactly one character, so
            // positions in the folded text are positions in the original.
            let folded: String = x.chars().map(char_downcase).collect();
            let needle: String = y.chars().map(char_downcase).collect();
            folded.find(&needle).map(|b| folded[..b].chars().count())
        } else {
            find_bytes(buf.as_ref(), x, y).map(|b| if sp.ascii { b } else { x[..b].chars().count() })
        };
        found.map_or(Value::FALSE, |i| Value::int((sp.start + i) as i64))
    })
}

// ---- character predicates ---------------------------------------------------

/// The `char_pred` argument of SRFI-13: a character, a set or a procedure.
enum Pred {
    Char(char),
    Set(&'static CharSet),
    Proc(Value),
}

fn pred_arg(subr: &str, pos: usize, v: Value) -> R<Pred> {
    if let Some(c) = v.as_char() {
        Ok(Pred::Char(c))
    } else if let Some(set) = charset::as_charset(v) {
        Ok(Pred::Set(set))
    } else if v.is_procedure() {
        Ok(Pred::Proc(v))
    } else {
        error::wrong_type(subr, pos, v)
    }
}

impl Pred {
    #[inline]
    fn test(&self, c: char) -> R<bool> {
        Ok(match self {
            Pred::Char(x) => *x == c,
            Pred::Set(set) => set.contains(c),
            Pred::Proc(f) => apply(*f, &[Value::char(c)])?.is_true(),
        })
    }

    fn calls_scheme(&self) -> bool {
        matches!(self, Pred::Proc(_))
    }
}

/// Byte offset of the first character whose predicate result is `want`.
fn scan(text: &str, pred: &Pred, want: bool) -> R<Option<usize>> {
    if let (Pred::Char(c), true) = (pred, want) {
        return Ok(text.find(*c));
    }
    for (i, c) in text.char_indices() {
        if pred.test(c)? == want {
            return Ok(Some(i));
        }
    }
    Ok(None)
}

/// Byte offset of the last character whose predicate result is `want`.
fn scan_back(text: &str, pred: &Pred, want: bool) -> R<Option<usize>> {
    if let (Pred::Char(c), true) = (pred, want) {
        return Ok(text.rfind(*c));
    }
    for (i, c) in text.char_indices().rev() {
        if pred.test(c)? == want {
            return Ok(Some(i));
        }
    }
    Ok(None)
}

/// `(subr s char_pred [start end])`: index of a character selected by the predicate.
fn index_of(subr: &str, a: &[Value], backward: bool, want: bool) -> R {
    let (s, sp) = text_arg(subr, a, 0, 2)?;
    let pred = pred_arg(subr, 2, a[1])?;
    with_part(s, sp, pred.calls_scheme(), |part| {
        let found = if backward { scan_back(part, &pred, want)? } else { scan(part, &pred, want)? };
        Ok(found.map_or(Value::FALSE, |b| Value::int(sp.char_index(part, b) as i64)))
    })
}

/// `(subr s [char_pred start end])`: removes matching characters at the ends.
fn trim(subr: &str, a: &[Value], left: bool, right: bool) -> R {
    let (s, sp) = text_arg(subr, a, 0, 2)?;
    let pred = match opt_arg(a, 1) {
        Some(v) => pred_arg(subr, 2, v)?,
        None => Pred::Set(charset::whitespace()),
    };
    with_part(s, sp, pred.calls_scheme(), |part| {
        let mut kept = part;
        if left {
            match scan(kept, &pred, false)? {
                Some(b) => kept = &kept[b..],
                None => return Ok(Value::str("")),
            }
        }
        if right {
            match scan_back(kept, &pred, false)? {
                Some(b) => kept = &kept[..b + kept[b..].chars().next().map_or(0, char::len_utf8)],
                None => return Ok(Value::str("")),
            }
        }
        Ok(Value::str(kept))
    })
}

/// `(subr char_pred s [start end])`: the characters for which the predicate is `keep`.
fn filter(subr: &str, a: &[Value], keep: bool) -> R {
    let (s, sp) = text_arg(subr, a, 1, 2)?;
    let pred = pred_arg(subr, 1, a[0])?;
    with_part(s, sp, pred.calls_scheme(), |part| {
        let mut out = String::with_capacity(part.len());
        for c in part.chars() {
            if pred.test(c)? == keep {
                out.push(c);
            }
        }
        Ok(Value::string(out))
    })
}

/// `(subr char_pred s [start end])` for `string-any` and `string-every`.
fn any_every(subr: &str, a: &[Value], every: bool) -> R {
    let (s, sp) = text_arg(subr, a, 1, 2)?;
    match pred_arg(subr, 1, a[0])? {
        // A procedure's own result is returned, not just a boolean.
        Pred::Proc(f) => {
            let mut last = Value::bool(every);
            for c in copy_part(s, sp).chars() {
                last = apply(f, &[Value::char(c)])?;
                if last.is_true() != every {
                    return Ok(last);
                }
            }
            Ok(if every { last } else { Value::FALSE })
        }
        pred => with_part(s, sp, false, |part| {
            for c in part.chars() {
                if pred.test(c)? != every {
                    return Ok(Value::bool(!every));
                }
            }
            Ok(Value::bool(every))
        }),
    }
}

// ---- construction and selection ---------------------------------------------

fn append_string(out: &mut String, v: Value) -> R<()> {
    match v.get::<SString>() {
        Some(s) => {
            out.push_str(&s.s.borrow());
            Ok(())
        }
        None => error::scm_error(
            sym!("wrong-type-arg"),
            "string-append",
            "Wrong type (expecting ~A): ~S",
            Value::list(&[Value::str("string"), v]),
            Value::list(&[v]),
        ),
    }
}

fn append_all(a: &[Value]) -> R {
    let mut out = String::new();
    for v in a {
        append_string(&mut out, *v)?;
    }
    Ok(Value::string(out))
}

fn push_char(out: &mut String, subr: &str, v: Value) -> R<()> {
    match v.as_char() {
        Some(c) => {
            out.push(c);
            Ok(())
        }
        None => error::scm_error(
            sym!("wrong-type-arg"),
            subr,
            "Wrong type (expecting ~A): ~S",
            Value::list(&[Value::str("character"), v]),
            Value::list(&[v]),
        ),
    }
}

fn non_char<T>(subr: &str, proc: Value) -> R<T> {
    error::misc(subr, "procedure ~S returned non-char", &[proc])
}

/// The results of applying `a[0]` to each character of the selected part of the string `a[1]`.
fn map_chars(subr: &str, a: &[Value]) -> R<(&'static SString, Span, String)> {
    let proc = proc_arg(subr, 1, a[0])?;
    let (s, sp) = text_arg(subr, a, 1, 2)?;
    let part = copy_part(s, sp);
    let mut out = String::with_capacity(part.len());
    for c in part.chars() {
        match apply(proc, &[Value::char(c)])?.as_char() {
            Some(mapped) => out.push(mapped),
            None => return non_char(subr, proc),
        }
    }
    Ok((s, sp, out))
}

/// Substrings of at least this many bytes share the buffer of the string
/// they are taken from (see [`Text`](crate::value::Text)).
const SHARE_MIN_BYTES: usize = 1024;

fn substring(subr: &str, a: &[Value]) -> R {
    let (s, sp) = text_arg(subr, a, 0, 1)?;
    if sp.bend - sp.bstart >= SHARE_MIN_BYTES
        && let Ok(mut text) = s.s.try_borrow_mut()
    {
        return Ok(Value::text(text.share(sp.bstart, sp.bend)));
    }
    Ok(Value::string(copy_part(s, sp)))
}

/// `(string-concatenate list)` and `(string-concatenate-reverse list [final end])`.
fn concatenate(subr: &str, a: &[Value], reverse: bool) -> R {
    let Some(mut items) = a[0].list_to_vec() else { return error::wrong_type(subr, 1, a[0]) };
    if reverse {
        items.reverse();
    }
    let mut out = String::new();
    for v in items {
        append_string(&mut out, v)?;
    }
    if let Some(last) = opt_arg(a, 1) {
        let text = sstring(subr, 2, last)?.s.borrow();
        let end = match opt_arg(a, 2) {
            Some(v) => char_offset(&text, bounded(v, 0, char_len(&text))?),
            None => text.len(),
        };
        out.push_str(&text[..end]);
    }
    Ok(Value::string(out))
}

/// `(subr s n)`: the first or last `n` characters, or the rest.
fn take_drop(subr: &str, a: &[Value], take: bool, from_right: bool) -> R {
    let text = sstring(subr, 1, a[0])?.s.borrow();
    let ascii = text.is_ascii();
    let len = if ascii { text.len() } else { text.chars().count() };
    let n = bounded(a[1], 0, len)?;
    let split = nth_offset(&text, if from_right { len - n } else { n }, ascii);
    Ok(Value::str(if take == from_right { &text[split..] } else { &text[..split] }))
}

/// `(subr s len [char start end])`: pads or truncates to `len` characters.
fn pad(subr: &str, a: &[Value], right: bool) -> R {
    let (s, sp) = text_arg(subr, a, 0, 3)?;
    let len = bounded(a[1], 0, usize::MAX >> 1)?;
    let fill = match opt_arg(a, 2) {
        Some(c) => char_arg(subr, 3, c)?,
        None => ' ',
    };
    let text = s.s.borrow();
    let part = &text[sp.bstart..sp.bend];
    let have = sp.len();
    let mut out = String::with_capacity(part.len());
    if have >= len {
        let cut = nth_offset(part, if right { len } else { have - len }, sp.ascii);
        out.push_str(if right { &part[..cut] } else { &part[cut..] });
    } else if right {
        out.push_str(part);
        out.extend(std::iter::repeat_n(fill, len - have));
    } else {
        out.extend(std::iter::repeat_n(fill, len - have));
        out.push_str(part);
    }
    Ok(Value::string(out))
}

/// `(string-join list [delimiter grammar])`.
fn join(a: &[Value]) -> R {
    let subr = "string-join";
    let Some(items) = a[0].list_to_vec() else { return error::wrong_type(subr, 1, a[0]) };
    let delimiter = match opt_arg(a, 1) {
        Some(d) => string_arg(subr, 2, d)?,
        None => " ".to_owned(),
    };
    let grammar = match opt_arg(a, 2) {
        Some(g) => match g.symbol_name() {
            Some(name @ ("infix" | "strict-infix" | "prefix" | "suffix")) => name,
            _ => return error::wrong_type(subr, 3, g),
        },
        None => "infix",
    };
    if items.is_empty() && grammar == "strict-infix" {
        return error::misc(subr, "strict-infix grammar requires non-empty list", &[]);
    }
    let mut out = String::new();
    for (i, v) in items.iter().enumerate() {
        if grammar == "prefix" || (i > 0 && grammar != "suffix") {
            out.push_str(&delimiter);
        }
        append_string(&mut out, *v)?;
        if grammar == "suffix" {
            out.push_str(&delimiter);
        }
    }
    Ok(Value::string(out))
}

/// `(subr stop? mapper successor seed [base make-final])`.
fn unfold(subr: &str, a: &[Value], right: bool) -> R {
    let (stop, mapper, successor) = (proc_arg(subr, 1, a[0])?, proc_arg(subr, 2, a[1])?, proc_arg(subr, 3, a[2])?);
    let mut seed = a[3];
    let mut generated = String::new();
    while apply(stop, &[seed])?.is_false() {
        match apply(mapper, &[seed])?.as_char() {
            Some(c) => generated.push(c),
            None => return non_char(subr, mapper),
        }
        seed = apply(successor, &[seed])?;
    }
    let base = match opt_arg(a, 4) {
        Some(b) => string_arg(subr, 5, b)?,
        None => String::new(),
    };
    let last = match opt_arg(a, 5) {
        Some(f) => string_arg(subr, 6, apply(f, &[seed])?)?,
        None => String::new(),
    };
    Ok(Value::string(if right {
        let reversed: String = generated.chars().rev().collect();
        last + &reversed + &base
    } else {
        base + &generated + &last
    }))
}

// ---- hashing ----------------------------------------------------------------

/// Guile's string hash: Bob Jenkins' lookup3 `hashword2` over the code points.
fn guile_hash(chars: &[u32]) -> u64 {
    /// One line of lookup3's `mix`.
    macro_rules! mix {
        ($x:ident, $y:ident, $z:ident, $k:literal) => {
            $x = $x.wrapping_sub($z);
            $x ^= $z.rotate_left($k);
            $z = $z.wrapping_add($y);
        };
    }
    /// One line of lookup3's `final`.
    macro_rules! finish {
        ($x:ident, $y:ident, $k:literal) => {
            $x ^= $y;
            $x = $x.wrapping_sub($y.rotate_left($k));
        };
    }
    let seed = 0xdead_beef_u32.wrapping_add((chars.len() as u32) << 2).wrapping_add(47);
    let (mut a, mut b, mut c) = (seed, seed, seed);
    let mut rest = chars;
    while rest.len() > 3 {
        a = a.wrapping_add(rest[0]);
        b = b.wrapping_add(rest[1]);
        c = c.wrapping_add(rest[2]);
        mix!(a, b, c, 4);
        mix!(b, c, a, 6);
        mix!(c, a, b, 8);
        mix!(a, b, c, 16);
        mix!(b, c, a, 19);
        mix!(c, a, b, 4);
        rest = &rest[3..];
    }
    if !rest.is_empty() {
        a = a.wrapping_add(rest[0]);
        b = b.wrapping_add(rest.get(1).copied().unwrap_or(0));
        c = c.wrapping_add(rest.get(2).copied().unwrap_or(0));
        finish!(c, b, 14);
        finish!(a, c, 11);
        finish!(b, a, 25);
        finish!(c, b, 16);
        finish!(a, c, 4);
        finish!(b, a, 14);
        finish!(c, b, 24);
    }
    // Two bits are dropped so that the result fits a fixnum.
    (((c as u64) << 32) | b as u64) >> 2
}

/// `(subr s [bound start end])`.
fn hash(subr: &str, a: &[Value], ci: bool) -> R {
    /// Guile's `most-positive-fixnum`, the default bound.
    const DEFAULT_BOUND: u64 = (1 << 61) - 1;
    let (s, sp) = text_arg(subr, a, 0, 2)?;
    let bound = match opt_arg(a, 1) {
        Some(b) => match number::to_i64(b) {
            Some(n) if n > 0 => n as u64,
            _ => return range_error(1, usize::MAX, b),
        },
        None => DEFAULT_BOUND,
    };
    let fold = |c: char| if ci { char_downcase(c) } else { c };
    let chars: Vec<u32> = s.s.borrow()[sp.bstart..sp.bend].chars().map(|c| fold(c) as u32).collect();
    Ok(Value::int((guile_hash(&chars) % bound) as i64))
}

#[derive(Clone, Copy)]
enum NormalForm {
    Nfc,
    Nfd,
    Nfkc,
    Nfkd,
}

fn normalize(subr: &str, a: &[Value], form: NormalForm) -> R {
    use unicode_normalization::UnicodeNormalization;
    let s = sstring(subr, 1, a[0])?.s.borrow();
    let normalized: String = match form {
        NormalForm::Nfc => s.nfc().collect(),
        NormalForm::Nfd => s.nfd().collect(),
        NormalForm::Nfkc => s.nfkc().collect(),
        NormalForm::Nfkd => s.nfkd().collect(),
    };
    Ok(Value::string(normalized))
}

pub(crate) fn init() {
    use std::cmp::Ordering::{Equal, Greater, Less};

    // (ice-9 unicode)
    prim!("char->formal-name", 1, 0, false, |a| {
        let Some(c) = a[0].as_char() else { return error::wrong_type("char->formal-name", 1, a[0]) };
        Ok(unicode_names2::name(c).map_or(Value::FALSE, |name| Value::string(name.to_string())))
    });
    prim!("formal-name->char", 1, 0, false, |a| {
        let name = string_arg("formal-name->char", 1, a[0])?;
        Ok(unicode_names2::character(&name).map_or(Value::FALSE, Value::char))
    });
    prim!("string?", 1, 0, false, |a| Ok(Value::bool(a[0].is_string())));
    prim!("symbol?", 1, 0, false, |a| Ok(Value::bool(a[0].is_symbol())));
    prim!("char?", 1, 0, false, |a| Ok(Value::bool(a[0].as_char().is_some())));
    prim!("keyword?", 1, 0, false, |a| Ok(Value::bool(a[0].is::<Keyword>())));

    // ---- symbols and keywords ----

    prim!("symbol->string", 1, 0, false, |a| Ok(Value::str(symbol_arg("symbol->string", 1, a[0])?)));
    prim!("string->symbol", 1, 0, false, |a| Ok(intern(&string_arg("string->symbol", 1, a[0])?)));
    prim!("string->uninterned-symbol", 1, 0, false, |a| Ok(make_uninterned(&string_arg("string->uninterned-symbol", 1, a[0])?)));
    prim!("make-symbol", 1, 0, false, |a| Ok(make_uninterned(&string_arg("make-symbol", 1, a[0])?)));
    prim!("symbol-interned?", 1, 0, false, |a| match a[0].get::<crate::value::Symbol>() {
        Some(s) => Ok(Value::bool(s.interned)),
        None => error::wrong_type("symbol-interned?", 1, a[0]),
    });
    prim!("symbol-append", 0, 0, true, |a| {
        let mut name = String::new();
        for (i, v) in a.iter().enumerate() {
            name.push_str(symbol_arg("symbol-append", i + 1, *v)?);
        }
        Ok(intern(&name))
    });
    prim!("symbol-prefix-proc", 1, 0, false, |a| {
        let prefix = a[0];
        Ok(native("symbol-prefix-proc", move |args| match args {
            [symbol] => {
                let name = [symbol_arg("symbol-append", 1, prefix)?, symbol_arg("symbol-append", 2, *symbol)?].concat();
                Ok(intern(&name))
            }
            _ => error::misc("symbol-prefix-proc", "Wrong number of arguments", &[]),
        }))
    });
    prim!("list->symbol", 1, 0, false, |a| {
        let mut name = String::new();
        for v in a[0].iter() {
            push_char(&mut name, "string", v)?;
        }
        Ok(intern(&name))
    });
    prim!("gensym", 0, 1, false, |a| {
        let prefix = match opt_arg(a, 0) {
            Some(p) => string_arg("gensym", 1, p)?,
            None => " g".to_owned(),
        };
        Ok(gensym(&prefix))
    });
    prim!("symbol->keyword", 1, 0, false, |a| {
        symbol_arg("symbol->keyword", 1, a[0])?;
        Ok(keyword(a[0]))
    });
    prim!("keyword->symbol", 1, 0, false, |a| match a[0].get::<Keyword>() {
        Some(k) => Ok(k.symbol),
        None => error::wrong_type("keyword->symbol", 1, a[0]),
    });

    // ---- construction, access and mutation ----

    prim!("string-length", 1, 0, false, |a| Ok(Value::int(char_len(&sstring("string-length", 1, a[0])?.s.borrow()) as i64)));
    prim!("string-null?", 1, 0, false, |a| Ok(Value::bool(sstring("string-null?", 1, a[0])?.s.borrow().is_empty())));
    prim!("string-ref", 2, 0, false, |a| {
        let s = sstring("string-ref", 1, a[0])?.s.borrow();
        let c = match a[1].as_fixnum() {
            Some(k) if k >= 0 && s.is_ascii() => s.as_bytes().get(k as usize).map(|b| *b as char),
            Some(k) if k >= 0 => s.chars().nth(k as usize),
            Some(_) => None,
            None => return error::wrong_type("string-ref", 2, a[1]),
        };
        match c {
            Some(c) => Ok(Value::char(c)),
            None => range_error(0, char_len(&s).saturating_sub(1), a[1]),
        }
    });
    prim!("string-set!", 3, 0, false, |a| {
        let cell = sstring("string-set!", 1, a[0])?;
        let c = char_arg("string-set!", 3, a[2])?;
        let len = char_len(&cell.s.borrow());
        if len == 0 {
            return range_error(0, 0, a[1]);
        }
        let k = bounded(a[1], 0, len - 1)?;
        replace_chars(cell, k, k + 1, c.encode_utf8(&mut [0; 4]));
        Ok(Value::UNSPECIFIED)
    });
    prim!("string", 0, 0, true, |a| {
        let mut out = String::with_capacity(a.len());
        for v in a {
            push_char(&mut out, "string", *v)?;
        }
        Ok(Value::string(out))
    });
    prim!("list->string", 1, 0, false, |a| {
        let mut out = String::new();
        for v in a[0].iter() {
            push_char(&mut out, "string", v)?;
        }
        Ok(Value::string(out))
    });
    prim!("reverse-list->string", 1, 0, false, |a| {
        let Some(items) = a[0].list_to_vec() else { return error::wrong_type("reverse-list->string", 1, a[0]) };
        let mut out = String::with_capacity(items.len());
        for v in items.into_iter().rev() {
            push_char(&mut out, "reverse-list->string", v)?;
        }
        Ok(Value::string(out))
    });
    prim!("make-string", 1, 1, false, |a| {
        let n = bounded(a[0], 0, usize::MAX >> 1)?;
        // Guile leaves the contents unspecified; in practice they are NULs.
        let c = match opt_arg(a, 1) {
            Some(c) => char_arg("make-string", 2, c)?,
            None => '\0',
        };
        Ok(Value::string(std::iter::repeat_n(c, n).collect()))
    });
    prim!("string-tabulate", 2, 0, false, |a| {
        let proc = proc_arg("string-tabulate", 1, a[0])?;
        let Some(len) = a[1].as_fixnum().filter(|n| *n >= 0) else { return error::out_of_range("string-tabulate", 2, a[1]) };
        let mut out = String::new();
        for i in 0..len {
            match apply(proc, &[Value::int(i)])?.as_char() {
                Some(c) => out.push(c),
                None => return non_char("string-tabulate", proc),
            }
        }
        Ok(Value::string(out))
    });
    prim!("string-unfold", 4, 2, false, |a| unfold("string-unfold", a, false));
    prim!("string-unfold-right", 4, 2, false, |a| unfold("string-unfold-right", a, true));
    prim!("string->list", 1, 2, false, |a| {
        let (s, sp) = text_arg("string->list", a, 0, 1)?;
        Ok(s.s.borrow()[sp.bstart..sp.bend].chars().rev().fold(Value::NIL, |list, c| Value::cons(Value::char(c), list)))
    });
    prim!("string-copy", 1, 2, false, |a| substring("string-copy", a));
    prim!("substring", 2, 1, false, |a| substring("substring", a));
    // Strings are never shared here, so these variants copy as well.
    prim!("substring/shared", 2, 1, false, |a| substring("substring/shared", a));
    prim!("substring/copy", 2, 1, false, |a| substring("substring/copy", a));
    prim!("substring/read-only", 2, 1, false, |a| substring("substring/read-only", a));
    prim!("string-take", 2, 0, false, |a| take_drop("string-take", a, true, false));
    prim!("string-drop", 2, 0, false, |a| take_drop("string-drop", a, false, false));
    prim!("string-take-right", 2, 0, false, |a| take_drop("string-take-right", a, true, true));
    prim!("string-drop-right", 2, 0, false, |a| take_drop("string-drop-right", a, false, true));
    prim!("string-pad", 2, 3, false, |a| pad("string-pad", a, false));
    prim!("string-pad-right", 2, 3, false, |a| pad("string-pad-right", a, true));
    prim!("xsubstring", 2, 3, false, |a| {
        let (s, sp) = text_arg("xsubstring", a, 0, 3)?;
        let from = int_arg("xsubstring", 2, a[1])?;
        let period = sp.len() as i64;
        let to = match opt_arg(a, 2) {
            Some(t) => int_arg("xsubstring", 3, t)?,
            None => from + period,
        };
        if period == 0 && from != to {
            return error::misc("xsubstring", "start and end indices must not be equal", &[]);
        }
        if to < from {
            return error::numerical_overflow("xsubstring");
        }
        // Like Guile, cycle through the first `end - start` characters of
        // the string rather than through the selected part.
        let cycle: Vec<char> = s.s.borrow().chars().take(period as usize).collect();
        Ok(Value::string((from..to).map(|i| cycle[i.rem_euclid(period) as usize]).collect()))
    });
    prim!("string-append", 0, 0, true, |a| append_all(a));
    prim!("string-append/shared", 0, 0, true, |a| append_all(a));
    prim!("string-concatenate", 1, 0, false, |a| concatenate("string-concatenate", a, false));
    prim!("string-concatenate/shared", 1, 0, false, |a| concatenate("string-concatenate/shared", a, false));
    prim!("string-concatenate-reverse", 1, 2, false, |a| concatenate("string-concatenate-reverse", a, true));
    prim!("string-concatenate-reverse/shared", 1, 2, false, |a| concatenate("string-concatenate-reverse/shared", a, true));
    prim!("string-join", 1, 2, false, |a| join(a));
    prim!("string-replace", 2, 4, false, |a| {
        let s1 = sstring("string-replace", 1, a[0])?.s.borrow();
        let s2 = sstring("string-replace", 2, a[1])?.s.borrow();
        let sp1 = span(&s1, a, 2)?;
        let sp2 = span(&s2, a, 4)?;
        Ok(Value::string([&s1[..sp1.bstart], &s2[sp2.bstart..sp2.bend], &s1[sp1.bend..]].concat()))
    });
    prim!("string-copy!", 3, 2, false, |a| {
        let target = sstring("string-copy!", 1, a[0])?;
        let (s, sp) = text_arg("string-copy!", a, 2, 3)?;
        let source = copy_part(s, sp);
        let target_len = char_len(&target.s.borrow());
        let at = bounded(a[1], 0, target_len)?;
        if at + sp.len() > target_len {
            return error::out_of_range("string-copy!", 3, a[2]);
        }
        replace_chars(target, at, at + sp.len(), &source);
        Ok(Value::UNSPECIFIED)
    });
    prim!("string-fill!", 2, 2, false, |a| {
        let c = char_arg("string-fill!", 2, a[1])?;
        map_in_place("string-fill!", a, 2, |part| part.chars().map(|_| c).collect())?;
        Ok(Value::UNSPECIFIED)
    });
    prim!("string-reverse", 1, 2, false, |a| mapped_copy("string-reverse", a, |part| part.chars().rev().collect()));
    prim!("string-reverse!", 1, 2, false, |a| {
        map_in_place("string-reverse!", a, 1, |part| part.chars().rev().collect())?;
        Ok(Value::UNSPECIFIED)
    });

    // ---- splitting and searching ----

    prim!("string-split", 2, 0, false, |a| {
        let (s, sp) = text_arg("string-split", a, 0, 2)?;
        let pred = pred_arg("string-split", 2, a[1])?;
        with_part(s, sp, pred.calls_scheme(), |text| {
            let mut fields = Vec::new();
            if let Pred::Char(c) = pred {
                fields.extend(text.split(c).map(Value::str));
            } else {
                let mut from = 0;
                for (i, c) in text.char_indices() {
                    if pred.test(c)? {
                        fields.push(Value::str(&text[from..i]));
                        from = i + c.len_utf8();
                    }
                }
                fields.push(Value::str(&text[from..]));
            }
            Ok(Value::list(&fields))
        })
    });
    prim!("string-tokenize", 1, 3, false, |a| {
        let (s, sp) = text_arg("string-tokenize", a, 0, 2)?;
        let set = match opt_arg(a, 1) {
            Some(v) => match charset::as_charset(v) {
                Some(set) => set,
                None => return error::wrong_type("string-tokenize", 2, v),
            },
            None => charset::graphic(),
        };
        let text = s.s.borrow();
        let part = &text[sp.bstart..sp.bend];
        let mut tokens = Vec::new();
        let mut token_start = None;
        for (i, c) in part.char_indices() {
            match (set.contains(c), token_start) {
                (true, None) => token_start = Some(i),
                (false, Some(from)) => {
                    tokens.push(Value::str(&part[from..i]));
                    token_start = None;
                }
                _ => {}
            }
        }
        if let Some(from) = token_start {
            tokens.push(Value::str(&part[from..]));
        }
        Ok(Value::list(&tokens))
    });
    prim!("string-index", 2, 2, false, |a| index_of("string-index", a, false, true));
    prim!("string-rindex", 2, 2, false, |a| index_of("string-rindex", a, true, true));
    prim!("string-index-right", 2, 2, false, |a| index_of("string-index-right", a, true, true));
    prim!("string-skip", 2, 2, false, |a| index_of("string-skip", a, false, false));
    prim!("string-skip-right", 2, 2, false, |a| index_of("string-skip-right", a, true, false));
    prim!("string-count", 2, 2, false, |a| {
        let (s, sp) = text_arg("string-count", a, 0, 2)?;
        let pred = pred_arg("string-count", 2, a[1])?;
        with_part(s, sp, pred.calls_scheme(), |part| {
            let mut count = 0;
            for c in part.chars() {
                if pred.test(c)? {
                    count += 1;
                }
            }
            Ok(Value::int(count))
        })
    });
    prim!("string-contains", 2, 4, false, |a| search("string-contains", a, false));
    prim!("string-contains-ci", 2, 4, false, |a| search("string-contains-ci", a, true));
    // MIT Scheme's searches, which Guile lacks: `(pattern string start)`
    // answers where the match begins, `(pattern string end)` where it ends.
    prim!("string-search-forward", 3, 0, false, |a| {
        let pattern = sstring("string-search-forward", 1, a[0])?.s.borrow();
        let (s, sp) = text_arg("string-search-forward", a, 1, 2)?;
        let text = s.s.borrow();
        let part = &text[sp.bstart..];
        Ok(part.find(&**pattern).map_or(Value::FALSE, |b| Value::int(sp.char_index(part, b) as i64)))
    });
    prim!("string-search-backward", 3, 0, false, |a| {
        let pattern = sstring("string-search-backward", 1, a[0])?.s.borrow();
        let s = sstring("string-search-backward", 2, a[1])?.s.borrow();
        let end = bounded(a[2], 0, char_len(&s))?;
        let part = &s[..char_offset(&s, end)];
        Ok(part.rfind(&**pattern).map_or(Value::FALSE, |b| Value::int(char_len(&part[..b + pattern.len()]) as i64)))
    });
    prim!("string-prefix?", 2, 4, false, |a| with_two_parts("string-prefix?", a, 2, |x, y, _, _| Value::bool(is_prefix(x, y, false))));
    prim!("string-prefix-ci?", 2, 4, false, |a| with_two_parts("string-prefix-ci?", a, 2, |x, y, _, _| Value::bool(is_prefix(x, y, true))));
    prim!("string-suffix?", 2, 4, false, |a| with_two_parts("string-suffix?", a, 2, |x, y, _, _| Value::bool(is_suffix(x, y, false))));
    prim!("string-suffix-ci?", 2, 4, false, |a| with_two_parts("string-suffix-ci?", a, 2, |x, y, _, _| Value::bool(is_suffix(x, y, true))));
    prim!("string-prefix-length", 2, 4, false, |a| {
        with_two_parts("string-prefix-length", a, 2, |x, y, _, _| Value::int(mismatch(x, y, false).0 as i64))
    });
    prim!("string-prefix-length-ci", 2, 4, false, |a| {
        with_two_parts("string-prefix-length-ci", a, 2, |x, y, _, _| Value::int(mismatch(x, y, true).0 as i64))
    });
    prim!("string-suffix-length", 2, 4, false, |a| {
        with_two_parts("string-suffix-length", a, 2, |x, y, _, _| Value::int(common_suffix(x, y, false) as i64))
    });
    prim!("string-suffix-length-ci", 2, 4, false, |a| {
        with_two_parts("string-suffix-length-ci", a, 2, |x, y, _, _| Value::int(common_suffix(x, y, true) as i64))
    });
    prim!("string-trim", 1, 3, false, |a| trim("string-trim", a, true, false));
    prim!("string-trim-right", 1, 3, false, |a| trim("string-trim-right", a, false, true));
    prim!("string-trim-both", 1, 3, false, |a| trim("string-trim-both", a, true, true));
    prim!("string-delete", 2, 2, false, |a| filter("string-delete", a, false));
    prim!("string-filter", 2, 2, false, |a| filter("string-filter", a, true));
    prim!("string-any", 2, 2, false, |a| any_every("string-any", a, false));
    prim!("string-every", 2, 2, false, |a| any_every("string-every", a, true));

    // ---- iteration ----

    prim!("string-map", 2, 2, false, |a| Ok(Value::string(map_chars("string-map", a)?.2)));
    prim!("string-map!", 2, 2, false, |a| {
        let (s, sp, mapped) = map_chars("string-map!", a)?;
        replace_chars(s, sp.start, sp.end, &mapped);
        Ok(Value::UNSPECIFIED)
    });
    prim!("string-for-each", 2, 2, false, |a| {
        let proc = proc_arg("string-for-each", 1, a[0])?;
        let (s, sp) = text_arg("string-for-each", a, 1, 2)?;
        for c in copy_part(s, sp).chars() {
            apply(proc, &[Value::char(c)])?;
        }
        Ok(Value::UNSPECIFIED)
    });
    prim!("string-for-each-index", 2, 2, false, |a| {
        let proc = proc_arg("string-for-each-index", 1, a[0])?;
        let (_, sp) = text_arg("string-for-each-index", a, 1, 2)?;
        for i in sp.start..sp.end {
            apply(proc, &[Value::int(i as i64)])?;
        }
        Ok(Value::UNSPECIFIED)
    });
    prim!("string-fold", 3, 2, false, |a| {
        let kons = proc_arg("string-fold", 1, a[0])?;
        let (s, sp) = text_arg("string-fold", a, 2, 3)?;
        let mut acc = a[1];
        for c in copy_part(s, sp).chars() {
            acc = apply(kons, &[Value::char(c), acc])?;
        }
        Ok(acc)
    });
    prim!("string-fold-right", 3, 2, false, |a| {
        let kons = proc_arg("string-fold-right", 1, a[0])?;
        let (s, sp) = text_arg("string-fold-right", a, 2, 3)?;
        let mut acc = a[1];
        for c in copy_part(s, sp).chars().rev() {
            acc = apply(kons, &[Value::char(c), acc])?;
        }
        Ok(acc)
    });

    // ---- comparison ----

    prim!("string=?", 1, 0, true, |a| compare_strings("string=?", a, false, |o| o == Equal));
    prim!("string<?", 1, 0, true, |a| compare_strings("string<?", a, false, |o| o == Less));
    prim!("string>?", 1, 0, true, |a| compare_strings("string>?", a, false, |o| o == Greater));
    prim!("string<=?", 1, 0, true, |a| compare_strings("string<=?", a, false, |o| o != Greater));
    prim!("string>=?", 1, 0, true, |a| compare_strings("string>=?", a, false, |o| o != Less));
    prim!("string-ci=?", 1, 0, true, |a| compare_strings("string-ci=?", a, true, |o| o == Equal));
    prim!("string-ci<?", 1, 0, true, |a| compare_strings("string-ci<?", a, true, |o| o == Less));
    prim!("string-ci>?", 1, 0, true, |a| compare_strings("string-ci>?", a, true, |o| o == Greater));
    prim!("string-ci<=?", 1, 0, true, |a| compare_strings("string-ci<=?", a, true, |o| o != Greater));
    prim!("string-ci>=?", 1, 0, true, |a| compare_strings("string-ci>=?", a, true, |o| o != Less));
    prim!("string=", 2, 4, false, |a| compare_parts("string=", a, false, |o| o == Equal));
    prim!("string<>", 2, 4, false, |a| compare_parts("string<>", a, false, |o| o != Equal));
    prim!("string<", 2, 4, false, |a| compare_parts("string<", a, false, |o| o == Less));
    prim!("string>", 2, 4, false, |a| compare_parts("string>", a, false, |o| o == Greater));
    prim!("string<=", 2, 4, false, |a| compare_parts("string<=", a, false, |o| o != Greater));
    prim!("string>=", 2, 4, false, |a| compare_parts("string>=", a, false, |o| o != Less));
    prim!("string-ci=", 2, 4, false, |a| compare_parts("string-ci=", a, true, |o| o == Equal));
    prim!("string-ci<>", 2, 4, false, |a| compare_parts("string-ci<>", a, true, |o| o != Equal));
    prim!("string-ci<", 2, 4, false, |a| compare_parts("string-ci<", a, true, |o| o == Less));
    prim!("string-ci>", 2, 4, false, |a| compare_parts("string-ci>", a, true, |o| o == Greater));
    prim!("string-ci<=", 2, 4, false, |a| compare_parts("string-ci<=", a, true, |o| o != Greater));
    prim!("string-ci>=", 2, 4, false, |a| compare_parts("string-ci>=", a, true, |o| o != Less));
    prim!("string-compare", 5, 4, false, |a| string_compare("string-compare", a, false));
    prim!("string-compare-ci", 5, 4, false, |a| string_compare("string-compare-ci", a, true));
    prim!("string-hash", 1, 3, false, |a| hash("string-hash", a, false));
    prim!("string-hash-ci", 1, 3, false, |a| hash("string-hash-ci", a, true));

    // ---- case and encoding ----

    prim!("string-upcase", 1, 2, false, |a| mapped_copy("string-upcase", a, |part| part.chars().map(char_upcase).collect()));
    prim!("string-downcase", 1, 2, false, |a| mapped_copy("string-downcase", a, |part| part.chars().map(char_downcase).collect()));
    prim!("string-titlecase", 1, 2, false, |a| mapped_copy("string-titlecase", a, titlecase));
    prim!("string-capitalize", 1, 0, false, |a| mapped_copy("string-capitalize", a, titlecase));
    prim!("string-upcase!", 1, 2, false, |a| {
        map_in_place("string-upcase!", a, 1, |part| part.chars().map(char_upcase).collect())?;
        Ok(a[0])
    });
    prim!("string-downcase!", 1, 2, false, |a| {
        map_in_place("string-downcase!", a, 1, |part| part.chars().map(char_downcase).collect())?;
        Ok(a[0])
    });
    prim!("string-titlecase!", 1, 2, false, |a| {
        map_in_place("string-titlecase!", a, 1, titlecase)?;
        Ok(a[0])
    });
    prim!("string-capitalize!", 1, 0, false, |a| {
        map_in_place("string-capitalize!", a, 1, titlecase)?;
        Ok(a[0])
    });
    prim!("string-normalize-nfc", 1, 0, false, |a| normalize("string-normalize-nfc", a, NormalForm::Nfc));
    prim!("string-normalize-nfd", 1, 0, false, |a| normalize("string-normalize-nfd", a, NormalForm::Nfd));
    prim!("string-normalize-nfkc", 1, 0, false, |a| normalize("string-normalize-nfkc", a, NormalForm::Nfkc));
    prim!("string-normalize-nfkd", 1, 0, false, |a| normalize("string-normalize-nfkd", a, NormalForm::Nfkd));
    // Guile stores a string as Latin-1 if it can and as UTF-32 otherwise.
    prim!("string-bytes-per-char", 1, 0, false, |a| {
        let s = sstring("string-bytes-per-char", 1, a[0])?.s.borrow();
        Ok(Value::int(if s.chars().all(|c| (c as u32) < 256) { 1 } else { 4 }))
    });

    // ---- characters ----

    prim!("char->integer", 1, 0, false, |a| Ok(Value::int(char_arg("char->integer", 1, a[0])? as i64)));
    prim!("integer->char", 1, 0, false, |a| {
        match a[0].as_fixnum().and_then(|n| u32::try_from(n).ok()).and_then(char::from_u32) {
            Some(c) => Ok(Value::char(c)),
            None => error::scm_error(
                sym!("out-of-range"),
                "integer->char",
                "Value out of range: ~S",
                Value::list(&[a[0]]),
                Value::list(&[a[0]]),
            ),
        }
    });
    prim!("char=?", 1, 0, true, |a| compare_chars("char=?", a, false, |o| o == Equal));
    prim!("char<?", 1, 0, true, |a| compare_chars("char<?", a, false, |o| o == Less));
    prim!("char>?", 1, 0, true, |a| compare_chars("char>?", a, false, |o| o == Greater));
    prim!("char<=?", 1, 0, true, |a| compare_chars("char<=?", a, false, |o| o != Greater));
    prim!("char>=?", 1, 0, true, |a| compare_chars("char>=?", a, false, |o| o != Less));
    prim!("char-ci=?", 1, 0, true, |a| compare_chars("char-ci=?", a, true, |o| o == Equal));
    prim!("char-ci<?", 1, 0, true, |a| compare_chars("char-ci<?", a, true, |o| o == Less));
    prim!("char-ci>?", 1, 0, true, |a| compare_chars("char-ci>?", a, true, |o| o == Greater));
    prim!("char-ci<=?", 1, 0, true, |a| compare_chars("char-ci<=?", a, true, |o| o != Greater));
    prim!("char-ci>=?", 1, 0, true, |a| compare_chars("char-ci>=?", a, true, |o| o != Less));
    prim!("char-upcase", 1, 0, false, |a| Ok(Value::char(char_upcase(char_arg("char-upcase", 1, a[0])?))));
    prim!("char-downcase", 1, 0, false, |a| Ok(Value::char(char_downcase(char_arg("char-downcase", 1, a[0])?))));
    prim!("char-titlecase", 1, 0, false, |a| Ok(Value::char(char_titlecase(char_arg("char-titlecase", 1, a[0])?))));
    prim!("char-alphabetic?", 1, 0, false, |a| Ok(Value::bool(charset::is_letter(char_arg("char-alphabetic?", 1, a[0])?))));
    prim!("char-numeric?", 1, 0, false, |a| Ok(Value::bool(charset::is_digit(char_arg("char-numeric?", 1, a[0])?))));
    prim!("char-whitespace?", 1, 0, false, |a| Ok(Value::bool(charset::is_whitespace(char_arg("char-whitespace?", 1, a[0])?))));
    prim!("char-upper-case?", 1, 0, false, |a| Ok(Value::bool(charset::is_upper_case(char_arg("char-upper-case?", 1, a[0])?))));
    prim!("char-lower-case?", 1, 0, false, |a| Ok(Value::bool(charset::is_lower_case(char_arg("char-lower-case?", 1, a[0])?))));
    prim!("char-is-both?", 1, 0, false, |a| {
        let c = char_arg("char-is-both?", 1, a[0])?;
        Ok(Value::bool(charset::is_upper_case(c) || charset::is_lower_case(c)))
    });
    // MIT Scheme's digit conversions, which Guile lacks.
    prim!("char->digit", 1, 1, false, |a| {
        let c = char_arg("char->digit", 1, a[0])?;
        let radix = match opt_arg(a, 1) {
            Some(r) => bounded(r, 2, 36)? as u32,
            None => 10,
        };
        Ok(c.to_digit(radix).map_or(Value::FALSE, |d| Value::int(d as i64)))
    });
    prim!("digit->char", 1, 1, false, |a| {
        let radix = match opt_arg(a, 1) {
            Some(r) => bounded(r, 2, 36)? as u32,
            None => 10,
        };
        let digit = a[0].as_fixnum().and_then(|d| u32::try_from(d).ok());
        Ok(digit.and_then(|d| char::from_digit(d, radix)).map_or(Value::FALSE, Value::char))
    });
}
