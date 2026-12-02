//! `simple-format` and `format`.
//!
//! `simple-format` follows Guile's C implementation (`libguile/print.c`).
//! `format` is `(ice-9 format)`, which LilyPond loads and which then replaces
//! the core binding; it is a step-by-step port of Guile 3.0.11's
//! `module/ice-9/format.scm`, including its quirks: the shared `%pos` and
//! `%arg-pos` state that error reports print, output written to the port as
//! it is produced, the error report on the current error port followed by
//! the "INTERNAL ERROR" lines that the report's own `error` call triggers,
//! and the digit-buffer algorithm behind `~F`, `~E`, `~G` and `~$`.

mod radix;
mod words;

use std::cmp::Ordering;

use num_bigint::BigInt;
use num_integer::Integer;
use num_rational::BigRational;
use num_traits::{One, Signed, ToPrimitive, Zero};

use crate::error::{self, R};
use crate::number::{self, Num};
use crate::port::{self, Port};
use crate::prims::charset;
use crate::prims::pretty;
use crate::prims::string::{char_downcase, char_upcase, titlecase};
use crate::printer::{self, display_string, write_string};
use crate::sym;
use crate::value::{V, Value};

// ---- simple-format ----------------------------------------------------------

/// Lenient `simple-format` for rendering error messages: `None` for a
/// directive other than `~A`, `~S`, `~%` and `~~` or a missing argument.
pub fn simple_format(fmt: &str, args: &[Value]) -> Option<String> {
    let mut out = String::new();
    let mut args = args.iter();
    let mut chars = fmt.chars();
    while let Some(c) = chars.next() {
        if c != '~' {
            out.push(c);
            continue;
        }
        match chars.next()? {
            'a' | 'A' => out.push_str(&display_string(*args.next()?)),
            's' | 'S' => out.push_str(&write_string(*args.next()?)),
            '%' => out.push('\n'),
            '~' => out.push('~'),
            _ => return None,
        }
    }
    Some(out)
}

/// Where `simple-format` writes.
enum SimpleSink {
    Buf(String),
    Port(&'static Port),
}

impl SimpleSink {
    fn write(&mut self, s: &str) -> R<()> {
        match self {
            SimpleSink::Buf(b) => {
                b.push_str(s);
                Ok(())
            }
            SimpleSink::Port(p) => p.write_str(s),
        }
    }

    /// Writes `v` as `display` (or with `writing`, `write`) would; into a
    /// buffer, without making a string of it first.
    fn print(&mut self, v: Value, writing: bool) -> R<()> {
        match self {
            SimpleSink::Buf(b) => {
                printer::print(v, b, writing);
                Ok(())
            }
            SimpleSink::Port(p) => p.write_str(&if writing { write_string(v) } else { display_string(v) }),
        }
    }
}

/// `scm_simple_format` on a sink: the text between directives is written as
/// the directives are reached, so a port sees the output up to an error.
/// LilyPond's backends call it for every grob, so the text between
/// directives is written as slices of `message`, without copies.
fn simple_format_into(sink: &mut SimpleSink, message: &str, args: &[Value]) -> R<()> {
    let subr = "simple-format";
    let mut args = args.iter();
    // `start`: the first byte not yet written; `p`: where to look for the
    // next `~`.  Every directive is ASCII, so `~` and it take two bytes.
    let mut start = 0;
    let mut p = 0;
    while let Some(offset) = message[p..].find('~') {
        let tilde = p + offset;
        // A `~` at the end is written as it is.
        let Some(c) = message[tilde + 1..].chars().next() else { break };
        let writing = match c {
            'A' | 'a' => false,
            'S' | 's' => true,
            '~' => {
                sink.write(&message[start..=tilde])?;
                start = tilde + 2;
                p = start;
                continue;
            }
            '%' => {
                sink.write(&message[start..tilde])?;
                sink.write("\n")?;
                start = tilde + 2;
                p = start;
                continue;
            }
            _ => {
                return error::misc(subr, "FORMAT: Unsupported format option ~~~A - use (ice-9 format) instead", &[Value::char(c)]);
            }
        };
        let Some(&arg) = args.next() else {
            return error::misc(subr, "FORMAT: Missing argument for ~~~A", &[Value::char(c)]);
        };
        sink.write(&message[start..tilde])?;
        sink.print(arg, writing)?;
        start = tilde + 2;
        p = start;
    }
    sink.write(&message[start..])?;
    let rest = args.len();
    if rest > 0 {
        return error::misc(subr, "FORMAT: ~A superfluous arguments", &[Value::int(rest as i64)]);
    }
    Ok(())
}

/// `(simple-format #f message arg ...)`.
pub fn simple_format_string(message: &str, args: &[Value]) -> R<String> {
    let mut sink = SimpleSink::Buf(String::with_capacity(message.len()));
    simple_format_into(&mut sink, message, args)?;
    match sink {
        SimpleSink::Buf(b) => Ok(b),
        SimpleSink::Port(_) => unreachable!(),
    }
}

fn simple_format_prim(a: &[Value]) -> R {
    let subr = "simple-format";
    let destination = a[0];
    let mut sink = if destination.is_false() {
        SimpleSink::Buf(String::new())
    } else {
        let port = if destination == Value::TRUE { port::current_output_port() } else { destination };
        match port::as_port(port) {
            Some(p) if p.is_output() => SimpleSink::Port(p),
            _ => return error::wrong_type(subr, 1, port),
        }
    };
    let Some(message) = a[1].as_string() else { return error::wrong_type_expecting(subr, 2, "string", a[1]) };
    if let SimpleSink::Buf(b) = &mut sink {
        b.reserve(message.len());
    }
    simple_format_into(&mut sink, &message, &a[2..])?;
    Ok(match sink {
        SimpleSink::Buf(b) => Value::string(b),
        SimpleSink::Port(_) => Value::UNSPECIFIED,
    })
}

// ---- errors raised by the primitives that format.scm calls -------------------

fn throw<T>(key: Value, subr: Value, message: &str, args: Value, data: Value) -> R<T> {
    error::throw(key, Value::list(&[subr, Value::str(message), args, data]))
}

/// `scm_to_unsigned_integer` and friends: `Value out of range LO to< HI: V`.
fn range_error<T>(lo: Value, hi: Value, v: Value) -> R<T> {
    throw(sym!("out-of-range"), Value::FALSE, "Value out of range ~S to< ~S: ~S", Value::list(&[lo, hi, v]), Value::list(&[v]))
}

/// A negative size or index where a `size_t` is expected.
fn size_error<T>(v: i64) -> R<T> {
    range_error(Value::int(0), Num::Big(BigInt::from(u64::MAX)).into_value(), Value::int(v))
}

fn exact_integer_error<T>(v: Value) -> R<T> {
    throw(
        sym!("wrong-type-arg"),
        Value::FALSE,
        "Wrong type (expecting ~A): ~S",
        Value::list(&[Value::str("exact integer"), v]),
        Value::list(&[v]),
    )
}

/// `car` or `cdr` of the empty list in compiled code.
fn pair_error<T>(subr: &str) -> R<T> {
    throw(
        sym!("wrong-type-arg"),
        Value::str(subr),
        "Wrong type argument in position 1 (expecting pair): ~S",
        Value::list(&[Value::NIL]),
        Value::list(&[Value::NIL]),
    )
}

/// `list-head` or `list-tail` running off the end of the list.
fn list_end_error<T>(subr: &str) -> R<T> {
    throw(
        sym!("wrong-type-arg"),
        Value::str(subr),
        "Wrong type argument in position ~A (expecting ~A): ~S",
        Value::list(&[Value::int(1), Value::str("pair"), Value::NIL]),
        Value::list(&[Value::NIL]),
    )
}

fn list_ref_error<T>(k: i64) -> R<T> {
    let k = Value::int(k);
    throw(sym!("out-of-range"), Value::str("list-ref"), "Argument ~A out of range: ~S", Value::list(&[Value::int(2), k]), Value::list(&[k]))
}

fn string_length_error<T>(v: Value) -> R<T> {
    throw(
        sym!("wrong-type-arg"),
        Value::str("string-length"),
        "Wrong type argument in position 1 (expecting string): ~S",
        Value::list(&[v]),
        Value::list(&[v]),
    )
}

fn length_error<T>(v: Value) -> R<T> {
    throw(
        sym!("wrong-type-arg"),
        Value::str("length"),
        "Wrong type argument in position ~A: ~S",
        Value::list(&[Value::int(1), v]),
        Value::list(&[v]),
    )
}

/// `string-ref` or `string-set!` outside a digit buffer.
fn buffer_error<T>(subr: &str, i: i64) -> R<T> {
    let i = Value::int(i);
    throw(sym!("out-of-range"), Value::str(subr), "Argument 2 out of range: ~S", Value::list(&[i]), Value::list(&[i]))
}

/// Guile's `integer->char`.
fn integer_to_char(v: Value) -> R<char> {
    match v.as_fixnum() {
        Some(n) => match u32::try_from(n).ok().and_then(char::from_u32) {
            Some(c) => Ok(c),
            None => throw(
                sym!("out-of-range"),
                Value::str("integer->char"),
                "Argument 1 out of range: ~S",
                Value::list(&[v]),
                Value::list(&[v]),
            ),
        },
        None => throw(
            sym!("wrong-type-arg"),
            Value::str("integer->char"),
            "Wrong type argument in position 1 (expecting small integer): ~S",
            Value::list(&[v]),
            Value::list(&[v]),
        ),
    }
}

/// A directive parameter used as an exact integer.  Parameters other than
/// fixnums can only come from `~V`; they are rejected here even where
/// format.scm's generic arithmetic would accept them.
fn int(v: Value) -> R<i64> {
    match v.as_fixnum() {
        Some(n) => Ok(n),
        None => exact_integer_error(v),
    }
}

fn opt_int(v: Value) -> R<Option<i64>> {
    if v.is_false() { Ok(None) } else { int(v).map(Some) }
}

fn less(a: Value, b: Value, subr: &'static str) -> R<bool> {
    Ok(number::compare(subr, a, b)? == Some(Ordering::Less))
}

/// `(substring s start end)` as format-error calls it.
fn substring(s: &[char], start: usize, end: usize) -> R<Value> {
    let len = s.len();
    if start > len {
        return range_error(Value::int(0), Value::int(len as i64), Value::int(start as i64));
    }
    if end > len || end < start {
        return range_error(Value::int(start as i64), Value::int(len as i64), Value::int(end as i64));
    }
    Ok(Value::string(s[start..end].iter().collect()))
}

/// `(list-head l k)` or `(list-tail l k)`.
fn list_part(l: &[Value], k: i64, head: bool) -> R<Value> {
    if k < 0 {
        return size_error(k);
    }
    if k as usize > l.len() {
        return list_end_error(if head { "list-head" } else { "list-tail" });
    }
    let k = k as usize;
    Ok(Value::list(if head { &l[..k] } else { &l[k..] }))
}

/// `(number->string n radix)` for an integer `n`.
fn number_to_string(n: Value, radix: Value) -> R<String> {
    let r = match radix.as_fixnum() {
        Some(r) if (2..=36).contains(&r) => r as u32,
        Some(_) => return range_error(Value::int(2), Value::int(36), radix),
        None => return exact_integer_error(radix),
    };
    match n.view() {
        V::Real(f) if r != 10 => Ok(radix::flonum_to_string(f, r)),
        _ => Ok(number::to_string_radix(n, r).unwrap_or_default()),
    }
}

/// Column of a string port holding `s`, counted as ports count it.
fn text_column(s: &str) -> usize {
    let tail = &s[s.rfind(['\n', '\r']).map_or(0, |i| i + 1)..];
    let mut column = 0usize;
    for c in tail.chars() {
        column = match c {
            '\t' => column + 8 - column % 8,
            '\x08' => column.saturating_sub(1),
            '\x07' => column,
            _ => column + 1,
        };
    }
    column
}

// ---- (ice-9 format) ----------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq)]
enum Modifier {
    None,
    Colon,
    At,
    ColonAt,
}

impl Modifier {
    /// `(memq modifier '(colon colon-at))`
    fn colon(self) -> bool {
        matches!(self, Modifier::Colon | Modifier::ColonAt)
    }
    /// `(memq modifier '(at colon-at))`
    fn at(self) -> bool {
        matches!(self, Modifier::At | Modifier::ColonAt)
    }
}

#[derive(Clone, Copy)]
enum Case {
    Downcase,
    Capitalize,
    CapitalizeFirst,
    Upcase,
    /// `string-copy`, installed by `~^` inside `~( ~)`.
    Copy,
}

fn convert_case(case: Case, s: &str) -> String {
    match case {
        Case::Downcase => s.chars().map(char_downcase).collect(),
        Case::Upcase => s.chars().map(char_upcase).collect(),
        Case::Capitalize => titlecase(s),
        Case::CapitalizeFirst => {
            let mut non_first_alpha = false;
            s.chars()
                .map(|c| {
                    if !charset::is_letter(c) {
                        c
                    } else if non_first_alpha {
                        char_downcase(c)
                    } else {
                        non_first_alpha = true;
                        char_upcase(c)
                    }
                })
                .collect()
        }
        Case::Copy => s.to_owned(),
    }
}

enum Sink {
    /// The string port of a `#f` destination.
    Buf(String),
    Port(&'static Port),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CondType {
    IfThen,
    IfElseThen,
    NumCase,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum IterType {
    List,
    Sublists,
    RestArgs,
    RestSublists,
}

/// `clause-default`: `#f`, `#t` while scanning, then the default clause.
enum ClauseDefault {
    No,
    Pending,
    Clause(Vec<char>),
}

/// The body of an iteration: text from the format string, or (for an empty
/// body) a format string taken from the arguments.
enum IterStr {
    Chars(Vec<char>),
    Value(Value),
}

const PARAMETER_CHARS: &str = "0123456789-+v#'";
const FN_MAX: usize = 400;
const EN_MAX: usize = 10;
const SPACE: i64 = ' ' as i64;

/// The local state of one `format:format-work` call.
struct Work<'a> {
    fs: &'a [char],
    args: &'a [Value],
    arg_pos: i64,
    arg_len: i64,
    modifier: Modifier,
    params: Vec<Value>,
    param_value_found: bool,
    conditional_nest: i64,
    clause_pos: usize,
    clause_default: ClauseDefault,
    clauses: Vec<Vec<char>>,
    conditional_type: CondType,
    conditional_arg: Value,
    iteration_nest: i64,
    iteration_pos: usize,
    iteration_type: IterType,
    max_iterations: Value,
}

/// The state shared by one `format` call.
struct Fmt {
    destination: Value,
    top: Vec<char>,
    format_args: Vec<Value>,
    sink: Sink,
    output_col: i64,
    flush_output: bool,
    case_conversion: Option<Case>,
    /// `%pos`
    pos: usize,
    /// `%arg-pos`
    arg_pos: i64,
    read_proof: bool,
    fn_str: Vec<char>,
    fn_len: i64,
    fn_dot: i64,
    fn_pos: bool,
    en_str: Vec<char>,
    en_len: i64,
    en_pos: bool,
}

impl Fmt {
    // ---- output

    fn write_raw(&mut self, s: &str) -> R<()> {
        match &mut self.sink {
            Sink::Buf(b) => {
                b.push_str(s);
                Ok(())
            }
            Sink::Port(p) => p.write_str(s),
        }
    }

    fn put_string(&mut self, s: &str) -> R<()> {
        match self.case_conversion {
            Some(case) => self.write_raw(&convert_case(case, s))?,
            None => self.write_raw(s)?,
        }
        self.output_col += s.chars().count() as i64;
        Ok(())
    }

    fn put_char(&mut self, ch: char) -> R<()> {
        let mut buf = [0u8; 4];
        let s: &str = ch.encode_utf8(&mut buf);
        match self.case_conversion {
            Some(case) => self.write_raw(&convert_case(case, s))?,
            None => self.write_raw(s)?,
        }
        self.output_col = if ch == '\n' { 0 } else { self.output_col + 1 };
        Ok(())
    }

    fn put_chars(&mut self, s: &[char]) -> R<()> {
        let s: String = s.iter().collect();
        self.put_string(&s)
    }

    fn put_fill_chars(&mut self, n: i64, ch: char) -> R<()> {
        if n < 0 {
            return size_error(n);
        }
        let s: String = std::iter::repeat_n(ch, n as usize).collect();
        self.put_string(&s)
    }

    // ---- errors

    /// `format-error`: reports the call on the current error port and
    /// throws; the throw handler around the report prints the "INTERNAL
    /// ERROR" lines for whatever the report throws.
    fn format_error<T>(&mut self, message: &str, args: &[Value]) -> R<T> {
        let thrown = match self.report_error(message, args) {
            Ok(()) => unreachable!("report_error always throws"),
            Err(_) => error::pending(),
        };
        if let Some(out) = port::as_port(port::current_output_port()) {
            let args_list = Value::list(&self.format_args);
            let format_string = Value::string(self.top.iter().collect());
            let lines = [
                "FORMAT: INTERNAL ERROR IN FORMAT-ERROR!".to_owned(),
                "\n".to_owned(),
                "        destination: ".to_owned(),
                write_string(self.destination),
                "\n".to_owned(),
                "        format string: ".to_owned(),
                write_string(format_string),
                "\n".to_owned(),
                "        format args: ".to_owned(),
                write_string(args_list),
                "\n".to_owned(),
                "        error args:  ".to_owned(),
                write_string(thrown.1),
                "\n".to_owned(),
            ];
            for line in &lines {
                out.write_str(line)?;
            }
        }
        error::rethrow(thrown)
    }

    fn report_error(&mut self, message: &str, args: &[Value]) -> R<()> {
        let port = port::current_error_port();
        if self.arg_pos != 0 {
            self.arg_pos -= 1;
        }
        let len = self.top.len();
        let before = substring(&self.top, 0, self.pos)?;
        let after = substring(&self.top, self.pos, len)?;
        let used = list_part(&self.format_args, self.arg_pos, true)?;
        let unused = list_part(&self.format_args, self.arg_pos, false)?;
        format_to(
            port,
            Value::str("~%FORMAT: error with call: (format ~a \"~a<===~a\" ~{~a ~}===>~{~a ~})~%        "),
            &[self.destination, before, after, used, unused],
        )?;
        format_to(port, Value::str(message), args)?;
        match port::as_port(port) {
            Some(p) => p.write_str("\n")?,
            None => return error::wrong_type("newline", 1, port),
        }
        error::misc("", "error in format", &[])
    }

    // ---- format:format-work

    fn next_char(&mut self, w: &Work) -> R<char> {
        let ch = self.peek_next_char(w)?;
        self.pos += 1;
        Ok(ch)
    }

    fn peek_next_char(&mut self, w: &Work) -> R<char> {
        match w.fs.get(self.pos) {
            Some(&c) => Ok(c),
            None => self.format_error("illegal format string", &[]),
        }
    }

    fn one_positive_integer(&mut self, w: &Work) -> R<bool> {
        let Some(&first) = w.params.first() else { return Ok(false) };
        if number::is_integer(first) && !less(first, Value::int(0), ">=")? && w.params.len() == 1 {
            Ok(true)
        } else {
            self.format_error("one positive integer parameter expected", &[])
        }
    }

    fn add_arg_pos(&mut self, w: &mut Work, n: i64) {
        w.arg_pos += n;
        self.arg_pos = w.arg_pos;
    }

    fn next_arg(&mut self, w: &mut Work) -> R {
        if w.arg_pos >= w.arg_len {
            self.arg_pos = w.arg_len + 1;
            return self.format_error("missing argument(s)", &[]);
        }
        self.add_arg_pos(w, 1);
        Ok(w.args[(w.arg_pos - 1) as usize])
    }

    fn prev_arg(&mut self, w: &mut Work) -> R {
        self.add_arg_pos(w, -1);
        if w.arg_pos < 0 {
            return self.format_error("missing backward argument(s)", &[]);
        }
        match w.args.get(w.arg_pos as usize) {
            Some(&v) => Ok(v),
            None => list_ref_error(w.arg_pos),
        }
    }

    fn rest_args<'a>(&self, w: &Work<'a>) -> R<&'a [Value]> {
        if w.arg_pos > w.arg_len {
            return pair_error("cdr");
        }
        Ok(&w.args[w.arg_pos as usize..])
    }

    /// `format:format-work` on a format string and an argument list given
    /// as values, checked as its `string-length` and `length` calls do.
    fn work_values(&mut self, fs: Value, args: Value) -> R<i64> {
        let Some(s) = fs.as_string() else { return string_length_error(fs) };
        if !args.is_list() {
            return length_error(args);
        }
        let chars: Vec<char> = s.chars().collect();
        let args = args.list_to_vec().unwrap_or_default();
        self.format_work(&chars, &args)
    }

    fn work_iter(&mut self, body: &IterStr, args: &[Value]) -> R<i64> {
        match body {
            IterStr::Chars(chars) => self.format_work(chars, args),
            IterStr::Value(v) => match v.as_string() {
                Some(s) => {
                    let chars: Vec<char> = s.chars().collect();
                    self.format_work(&chars, args)
                }
                None => string_length_error(*v),
            },
        }
    }

    fn format_work(&mut self, fs: &[char], args: &[Value]) -> R<i64> {
        let mut w = Work {
            fs,
            args,
            arg_pos: 0,
            arg_len: args.len() as i64,
            modifier: Modifier::None,
            params: Vec::new(),
            param_value_found: false,
            conditional_nest: 0,
            clause_pos: 0,
            clause_default: ClauseDefault::No,
            clauses: Vec::new(),
            conditional_type: CondType::NumCase,
            conditional_arg: Value::FALSE,
            iteration_nest: 0,
            iteration_pos: 0,
            iteration_type: IterType::List,
            max_iterations: Value::FALSE,
        };
        let recursive_pos_save = self.pos;
        self.pos = 0;
        self.arg_pos = 0;
        self.dispatch(&mut w)?;
        self.pos = recursive_pos_save;
        Ok(w.arg_pos)
    }

    /// `anychar-dispatch` and `tilde-dispatch`.
    fn dispatch(&mut self, w: &mut Work) -> R<()> {
        let len = w.fs.len();
        'anychar: loop {
            if self.pos >= len {
                return Ok(());
            }
            let ch = self.next_char(w)?;
            if ch != '~' {
                if w.conditional_nest == 0 && w.iteration_nest == 0 {
                    if self.case_conversion.is_none() {
                        // A run of plain characters at once; the column
                        // comes out as with one `put-char` per character.
                        let start = self.pos - 1;
                        let mut end = self.pos;
                        while end < len && w.fs[end] != '~' {
                            end += 1;
                        }
                        let text: String = w.fs[start..end].iter().collect();
                        self.write_raw(&text)?;
                        match w.fs[start..end].iter().rposition(|&c| c == '\n') {
                            Some(nl) => self.output_col = (end - start - nl - 1) as i64,
                            None => self.output_col += (end - start) as i64,
                        }
                        self.pos = end;
                    } else {
                        self.put_char(ch)?;
                    }
                }
                continue;
            }
            w.modifier = Modifier::None;
            w.params.clear();
            w.param_value_found = false;
            // tilde-dispatch
            loop {
                if self.pos >= len {
                    self.put_string("~")?;
                    return Ok(());
                }
                let peek = w.fs[self.pos];
                let in_set = |set: &str| set.contains(peek) || PARAMETER_CHARS.contains(peek);
                if !((w.conditional_nest == 0 || in_set("[];:@^")) && (w.iteration_nest == 0 || in_set("{}:@^"))) {
                    continue 'anychar;
                }
                let c = char_upcase(self.next_char(w)?);
                match c {
                    '@' => {
                        if w.modifier.at() {
                            return self.format_error("double `@' modifier", &[]);
                        }
                        w.modifier = if w.modifier == Modifier::Colon { Modifier::ColonAt } else { Modifier::At };
                        continue;
                    }
                    ':' => {
                        if w.modifier.colon() {
                            return self.format_error("double `:' modifier", &[]);
                        }
                        w.modifier = if w.modifier == Modifier::At { Modifier::ColonAt } else { Modifier::Colon };
                        continue;
                    }
                    '\'' => {
                        if w.modifier != Modifier::None {
                            return self.format_error("misplaced modifier", &[]);
                        }
                        let pc = self.next_char(w)?;
                        w.params.push(Value::int(pc as i64));
                        w.param_value_found = true;
                        continue;
                    }
                    '0'..='9' | '-' | '+' => {
                        if w.modifier != Modifier::None {
                            return self.format_error("misplaced modifier", &[]);
                        }
                        let begin = self.pos - 1;
                        let mut end = self.pos;
                        while charset::is_digit(self.peek_next_char(w)?) {
                            self.next_char(w)?;
                            end += 1;
                        }
                        let text: String = w.fs[begin..end].iter().collect();
                        w.params.push(number::parse(&text, 10).unwrap_or(Value::FALSE));
                        w.param_value_found = true;
                        continue;
                    }
                    'V' => {
                        if w.modifier != Modifier::None {
                            return self.format_error("misplaced modifier", &[]);
                        }
                        let v = self.next_arg(w)?;
                        w.params.push(v);
                        w.param_value_found = true;
                        continue;
                    }
                    '#' => {
                        if w.param_value_found {
                            return self.format_error("misplaced '#'", &[]);
                        }
                        if w.modifier != Modifier::None {
                            return self.format_error("misplaced modifier", &[]);
                        }
                        let n = self.rest_args(w)?.len();
                        w.params.push(Value::int(n as i64));
                        w.param_value_found = true;
                        continue;
                    }
                    ',' => {
                        if w.modifier != Modifier::None {
                            return self.format_error("misplaced modifier", &[]);
                        }
                        if !w.param_value_found {
                            w.params.push(Value::FALSE);
                        }
                        w.param_value_found = false;
                        continue;
                    }
                    _ => {}
                }
                if self.directive(w, c)? {
                    continue 'anychar;
                }
                return Ok(());
            }
        }
    }

    /// One directive; returns whether dispatching continues.
    fn directive(&mut self, w: &mut Work, c: char) -> R<bool> {
        let modifier = w.modifier;
        let params = w.params.clone();
        match c {
            'A' | 'S' => {
                self.read_proof = modifier.colon();
                let arg = self.next_arg(w)?;
                self.out_obj_padded(modifier.at(), arg, c == 'S', &params)?;
            }
            'D' => {
                let arg = self.next_arg(w)?;
                self.out_num_padded(modifier, arg, &params, Value::int(10))?;
            }
            'H' => self.localized_number(w, &params)?,
            'X' => {
                let arg = self.next_arg(w)?;
                self.out_num_padded(modifier, arg, &params, Value::int(16))?;
            }
            'O' => {
                let arg = self.next_arg(w)?;
                self.out_num_padded(modifier, arg, &params, Value::int(8))?;
            }
            'B' => {
                let arg = self.next_arg(w)?;
                self.out_num_padded(modifier, arg, &params, Value::int(2))?;
            }
            'R' => {
                let arg = self.next_arg(w)?;
                if params.is_empty() {
                    let text = match modifier {
                        Modifier::At => self.num_to_roman(arg, false)?,
                        Modifier::ColonAt => self.num_to_roman(arg, true)?,
                        Modifier::Colon => self.num_to_words(arg, true)?,
                        Modifier::None => self.num_to_words(arg, false)?,
                    };
                    self.put_string(&text)?;
                } else {
                    self.out_num_padded(modifier, arg, &params[1..], params[0])?;
                }
            }
            'F' => {
                let arg = self.next_arg(w)?;
                self.out_fixed(modifier, arg, &params)?;
            }
            'E' => {
                let arg = self.next_arg(w)?;
                self.out_expon(modifier, arg, &params)?;
            }
            'G' => {
                let arg = self.next_arg(w)?;
                self.out_general(modifier, arg, &params)?;
            }
            '$' => {
                let arg = self.next_arg(w)?;
                self.out_dollar(modifier, arg, &params)?;
            }
            'I' => {
                let z = self.next_arg(w)?;
                if !number::is_number(z) {
                    return self.format_error("argument not a complex number", &[]);
                }
                let (re, im) = match z.view() {
                    V::Complex(c) => (Value::real(c.re), Value::real(c.im)),
                    _ => (z, Value::int(0)),
                };
                self.out_fixed(modifier, re, &params)?;
                self.out_fixed(Modifier::At, im, &params)?;
                self.put_char('i')?;
            }
            'C' => {
                let ch = if self.one_positive_integer(w)? { Value::char(integer_to_char(params[0])?) } else { self.next_arg(w)? };
                let Some(ch) = ch.as_char() else { return self.format_error("~~c expects a character", &[]) };
                match modifier {
                    Modifier::At => self.put_string(&write_string(Value::char(ch)))?,
                    Modifier::Colon => {
                        let code = ch as u32;
                        if code < 0x20 {
                            self.put_char('^')?;
                            self.put_char(char::from_u32(code + 0x40).unwrap_or('?'))?;
                        } else if code >= 0x7f {
                            self.put_string("#\\")?;
                            self.put_string(&format!("{code:o}"))?;
                        } else {
                            self.put_char(ch)?;
                        }
                    }
                    _ => self.put_char(ch)?,
                }
            }
            'P' => {
                if modifier.colon() {
                    self.prev_arg(w)?;
                }
                let arg = self.next_arg(w)?;
                if !number::is_number(arg) {
                    return self.format_error("~~p expects a number argument", &[]);
                }
                if number::num_eq(arg, Value::int(1))? {
                    if modifier.at() {
                        self.put_char('y')?;
                    }
                } else if modifier.at() {
                    self.put_string("ies")?;
                } else {
                    self.put_char('s')?;
                }
            }
            '~' | '%' | '_' | '/' | '|' => {
                let fill = match c {
                    '~' => '~',
                    '%' => '\n',
                    '_' => ' ',
                    '/' => '\t',
                    _ => '\u{c}',
                };
                if self.one_positive_integer(w)? {
                    self.put_fill_chars(int(params[0])?, fill)?;
                } else {
                    self.put_char(fill)?;
                }
                if matches!(c, '%' | '|') {
                    self.output_col = 0;
                }
            }
            '&' => {
                if self.one_positive_integer(w)? {
                    let n = int(params[0])?;
                    if n > 0 {
                        self.put_fill_chars(n - if self.output_col > 0 { 0 } else { 1 }, '\n')?;
                    }
                    self.output_col = 0;
                } else if self.output_col > 0 {
                    self.put_char('\n')?;
                }
            }
            'T' => self.tabulate(modifier, &params)?,
            'Y' => {
                let width = if self.one_positive_integer(w)? { int(params[0])? } else { 79 };
                match modifier {
                    Modifier::At => {
                        let arg = self.next_arg(w)?;
                        let text = pretty::truncated_print_string(arg, width)?;
                        self.put_string(&text)?;
                    }
                    Modifier::ColonAt => {
                        let arg = self.next_arg(w)?;
                        let text = pretty::truncated_print_string(arg, (width - self.output_col).max(1))?;
                        self.put_string(&text)?;
                    }
                    Modifier::Colon => return self.format_error("illegal modifier in ~~?", &[]),
                    Modifier::None => {
                        let arg = self.next_arg(w)?;
                        let column = match &self.sink {
                            Sink::Buf(b) => text_column(b),
                            Sink::Port(p) => p.out_column.get().max(0) as usize,
                        };
                        let text = pretty::pretty_print_string(arg, column, width);
                        self.write_raw(&text)?;
                        self.output_col = 0;
                    }
                }
            }
            '?' | 'K' => match modifier {
                Modifier::Colon | Modifier::ColonAt => return self.format_error("illegal modifier in ~~?", &[]),
                Modifier::At => {
                    let frmt = self.next_arg(w)?;
                    let args = self.rest_args(w)?;
                    let used = self.work_values(frmt, Value::list(args))?;
                    self.add_arg_pos(w, used);
                }
                Modifier::None => {
                    let frmt = self.next_arg(w)?;
                    let args = self.next_arg(w)?;
                    self.work_values(frmt, args)?;
                }
            },
            '!' => self.flush_output = true,
            '\n' => {
                if modifier == Modifier::At {
                    self.put_char('\n')?;
                }
                let len = w.fs.len();
                if self.pos < len {
                    loop {
                        let ch = self.peek_next_char(w)?;
                        if !charset::is_whitespace(ch) || self.pos == len - 1 {
                            break;
                        }
                        let ch = self.next_char(w)?;
                        if modifier == Modifier::Colon {
                            self.put_char(ch)?;
                        }
                    }
                }
            }
            '*' => match modifier {
                Modifier::Colon => {
                    if self.one_positive_integer(w)? {
                        for _ in 0..int(params[0])? {
                            self.prev_arg(w)?;
                        }
                    } else {
                        self.prev_arg(w)?;
                    }
                }
                Modifier::At => {
                    w.arg_pos = if self.one_positive_integer(w)? { int(params[0])? } else { 0 };
                }
                Modifier::ColonAt => return self.format_error("illegal modifier `:@' in ~~* directive", &[]),
                Modifier::None => {
                    if self.one_positive_integer(w)? {
                        for _ in 0..int(params[0])? {
                            self.next_arg(w)?;
                        }
                    } else {
                        self.next_arg(w)?;
                    }
                }
            },
            '(' => {
                self.case_conversion = Some(match modifier {
                    Modifier::At => Case::CapitalizeFirst,
                    Modifier::Colon => Case::Capitalize,
                    Modifier::ColonAt => Case::Upcase,
                    Modifier::None => Case::Downcase,
                });
            }
            ')' => {
                if self.case_conversion.is_none() {
                    return self.format_error("missing ~~(", &[]);
                }
                self.case_conversion = None;
            }
            '[' => {
                w.conditional_nest += 1;
                if w.conditional_nest == 1 {
                    w.clause_pos = self.pos;
                    w.clause_default = ClauseDefault::No;
                    w.clauses.clear();
                    w.conditional_type = match modifier {
                        Modifier::At => CondType::IfThen,
                        Modifier::Colon => CondType::IfElseThen,
                        Modifier::ColonAt => return self.format_error("illegal modifier in ~~[", &[]),
                        Modifier::None => CondType::NumCase,
                    };
                    w.conditional_arg = if self.one_positive_integer(w)? { params[0] } else { self.next_arg(w)? };
                }
            }
            ';' => {
                if w.conditional_nest == 0 {
                    return self.format_error("~~; not in ~~[~~] conditional", &[]);
                }
                if !params.is_empty() {
                    return self.format_error("no parameter allowed in ~~;", &[]);
                }
                if w.conditional_nest == 1 {
                    let clause = match modifier {
                        Modifier::Colon => {
                            w.clause_default = ClauseDefault::Pending;
                            self.clause(w, 3)?
                        }
                        Modifier::At | Modifier::ColonAt => return self.format_error("illegal modifier in ~~;", &[]),
                        Modifier::None => self.clause(w, 2)?,
                    };
                    w.clauses.push(clause);
                    w.clause_pos = self.pos;
                }
            }
            ']' => {
                if w.conditional_nest == 0 {
                    return self.format_error("missing ~~[", &[]);
                }
                w.conditional_nest -= 1;
                if modifier != Modifier::None {
                    return self.format_error("no modifier allowed in ~~]", &[]);
                }
                if !params.is_empty() {
                    return self.format_error("no parameter allowed in ~~]", &[]);
                }
                if w.conditional_nest == 0 {
                    self.end_conditional(w)?;
                }
            }
            '{' => {
                w.iteration_nest += 1;
                if w.iteration_nest == 1 {
                    w.iteration_pos = self.pos;
                    w.iteration_type = match modifier {
                        Modifier::At => IterType::RestArgs,
                        Modifier::Colon => IterType::Sublists,
                        Modifier::ColonAt => IterType::RestSublists,
                        Modifier::None => IterType::List,
                    };
                    w.max_iterations = if self.one_positive_integer(w)? { params[0] } else { Value::FALSE };
                }
            }
            '}' => {
                if w.iteration_nest == 0 {
                    return self.format_error("missing ~~{", &[]);
                }
                w.iteration_nest -= 1;
                match modifier {
                    Modifier::Colon => {
                        if w.max_iterations.is_false() {
                            w.max_iterations = Value::int(1);
                        }
                    }
                    Modifier::ColonAt | Modifier::At => return self.format_error("illegal modifier", &[]),
                    Modifier::None => {}
                }
                if !params.is_empty() {
                    return self.format_error("no parameters allowed in ~~}", &[]);
                }
                if w.iteration_nest == 0 {
                    self.end_iteration(w)?;
                }
            }
            '^' => {
                let go_on = if !params.is_empty() {
                    let stop = match params.len() {
                        // Guile compiles `(zero? x)` to `(= x 0)`.
                        1 => number::compare("=", params[0], Value::int(0))? == Some(Ordering::Equal),
                        2 => number::compare("=", params[0], params[1])? == Some(Ordering::Equal),
                        3 => {
                            let le = |o: Option<Ordering>| matches!(o, Some(Ordering::Less | Ordering::Equal));
                            le(number::compare("<=", params[0], params[1])?) && le(number::compare("<=", params[1], params[2])?)
                        }
                        _ => return self.format_error("too much parameters", &[]),
                    };
                    !stop
                } else if self.case_conversion.is_some() {
                    self.case_conversion = Some(Case::Copy);
                    true
                } else if w.iteration_nest == 1 || w.conditional_nest == 1 {
                    true
                } else if w.arg_pos >= w.arg_len {
                    self.pos = w.fs.len();
                    false
                } else {
                    true
                };
                return Ok(go_on);
            }
            'Q' => {
                if modifier == Modifier::Colon {
                    self.put_string("3.0")?;
                } else {
                    self.put_string(
                        "SLIB Common LISP format version 3.0\n  (C) copyright 1992-1994 by Dirk Lutzebaeck\n  please send bug reports to `lutzeb@cs.tu-berlin.de'\n",
                    )?;
                }
            }
            _ => {
                let ch = w.fs[self.pos - 1];
                return self.format_error("unknown control character `~c'", &[Value::char(ch)]);
            }
        }
        Ok(true)
    }

    /// The clause text before a `~;` directive of `width` characters.
    fn clause(&self, w: &Work, width: usize) -> R<Vec<char>> {
        let end = self.pos.saturating_sub(width);
        if w.clause_pos > end {
            return range_error(Value::int(w.clause_pos as i64), Value::int(w.fs.len() as i64), Value::int(end as i64));
        }
        Ok(w.fs[w.clause_pos..end].to_vec())
    }

    fn end_conditional(&mut self, w: &mut Work) -> R<()> {
        let clause = self.clause(w, 2)?;
        if matches!(w.clause_default, ClauseDefault::No) {
            w.clauses.push(clause);
        } else {
            w.clause_default = ClauseDefault::Clause(clause);
        }
        match w.conditional_type {
            CondType::IfThen => {
                if w.conditional_arg.is_true() {
                    let first = w.clauses[0].clone();
                    self.format_work(&first, &[w.conditional_arg])?;
                }
            }
            CondType::IfElseThen => {
                let chosen = if w.conditional_arg.is_true() {
                    match w.clauses.get(1) {
                        Some(c) => c.clone(),
                        None => return pair_error("car"),
                    }
                } else {
                    w.clauses[0].clone()
                };
                let rest = self.rest_args(w)?;
                let used = self.format_work(&chosen, rest)?;
                self.add_arg_pos(w, used);
            }
            CondType::NumCase => {
                let arg = w.conditional_arg;
                if !number::is_integer(arg) || less(arg, Value::int(0), "<")? {
                    return self.format_error("argument not a positive integer", &[]);
                }
                let count = Value::int(w.clauses.len() as i64);
                let beyond = !less(arg, count, ">=")?;
                let default = match &w.clause_default {
                    ClauseDefault::Clause(c) => Some(c.clone()),
                    _ => None,
                };
                if !(beyond && default.is_none()) {
                    let chosen = if beyond {
                        default.unwrap_or_default()
                    } else {
                        match arg.as_fixnum() {
                            Some(i) => w.clauses[i as usize].clone(),
                            None => return exact_integer_error(arg),
                        }
                    };
                    let rest = self.rest_args(w)?;
                    let used = self.format_work(&chosen, rest)?;
                    self.add_arg_pos(w, used);
                }
            }
        }
        Ok(())
    }

    /// `(>= i max-iterations)`
    fn iterations_done(i: i64, max: Value) -> R<bool> {
        Ok(max.is_true() && !less(Value::int(i), max, ">=")?)
    }

    fn end_iteration(&mut self, w: &mut Work) -> R<()> {
        let width = if w.modifier != Modifier::None { 3 } else { 2 };
        let end = self.pos.saturating_sub(width);
        if w.iteration_pos > end {
            return range_error(Value::int(w.iteration_pos as i64), Value::int(w.fs.len() as i64), Value::int(end as i64));
        }
        let body =
            if end == w.iteration_pos { IterStr::Value(self.next_arg(w)?) } else { IterStr::Chars(w.fs[w.iteration_pos..end].to_vec()) };
        let max = w.max_iterations;
        match w.iteration_type {
            IterType::List | IterType::Sublists => {
                let args = self.next_arg(w)?;
                if !args.is_list() {
                    return self.format_error("expected a list argument", &[]);
                }
                let args = args.list_to_vec().unwrap_or_default();
                let len = args.len() as i64;
                if w.iteration_type == IterType::List {
                    let mut pos = 0i64;
                    let mut i = 0i64;
                    while !(pos >= len || Self::iterations_done(i, max)?) {
                        pos += self.work_iter(&body, &args[pos as usize..])?;
                        i += 1;
                    }
                } else {
                    let mut pos = 0i64;
                    while !(pos >= len || Self::iterations_done(pos, max)?) {
                        let sublist = args[pos as usize];
                        if !sublist.is_list() {
                            return self.format_error("expected a list of lists argument", &[]);
                        }
                        let sub = sublist.list_to_vec().unwrap_or_default();
                        self.work_iter(&body, &sub)?;
                        pos += 1;
                    }
                }
            }
            IterType::RestArgs => {
                let args = self.rest_args(w)?;
                let len = args.len() as i64;
                let mut pos = 0i64;
                let mut i = 0i64;
                while !(pos >= len || Self::iterations_done(i, max)?) {
                    pos += self.work_iter(&body, &args[pos as usize..])?;
                    i += 1;
                }
                self.add_arg_pos(w, pos);
            }
            IterType::RestSublists => {
                let args = self.rest_args(w)?;
                let len = args.len() as i64;
                let mut pos = 0i64;
                while !(pos >= len || Self::iterations_done(pos, max)?) {
                    let sublist = args[pos as usize];
                    if !sublist.is_list() {
                        return self.format_error("expected list arguments", &[]);
                    }
                    let sub = sublist.list_to_vec().unwrap_or_default();
                    self.work_iter(&body, &sub)?;
                    pos += 1;
                }
                self.add_arg_pos(w, pos);
            }
        }
        Ok(())
    }

    // ---- objects and integers

    /// `format:par`
    fn par(&mut self, pars: &[Value], index: usize, default: Value, name: Option<&str>) -> R {
        match pars.get(index) {
            Some(&par) if par.is_true() => {
                if let Some(name) = name
                    && less(par, Value::int(0), "<")?
                {
                    return self.format_error("~s parameter must be a positive integer", &[Value::str(name)]);
                }
                Ok(par)
            }
            _ => Ok(default),
        }
    }

    fn obj_to_str(&self, obj: Value, slashify: bool) -> String {
        let res = if slashify { write_string(obj) } else { display_string(obj) };
        if self.read_proof && res.starts_with("#<") { write_string(Value::string(res)) } else { res }
    }

    fn out_obj_padded(&mut self, pad_left: bool, obj: Value, slashify: bool, pars: &[Value]) -> R<()> {
        if pars.is_empty() {
            let s = self.obj_to_str(obj, slashify);
            return self.put_string(&s);
        }
        let mincol = int(self.par(pars, 0, Value::int(0), Some("mincol"))?)?;
        let colinc = int(self.par(pars, 1, Value::int(1), Some("colinc"))?)?;
        let minpad = int(self.par(pars, 2, Value::int(0), Some("minpad"))?)?;
        let padchar = integer_to_char(self.par(pars, 3, Value::int(SPACE), None)?)?;
        let objstr = self.obj_to_str(obj, slashify);
        if !pad_left {
            self.put_string(&objstr)?;
        }
        let objstr_len = objstr.chars().count() as i64;
        let mut i = minpad;
        while objstr_len + i < mincol {
            i += colinc;
        }
        self.put_fill_chars(i, padchar)?;
        if pad_left {
            self.put_string(&objstr)?;
        }
        Ok(())
    }

    fn out_num_padded(&mut self, modifier: Modifier, number: Value, pars: &[Value], radix: Value) -> R<()> {
        if !number::is_integer(number) {
            return self.format_error("argument not an integer", &[]);
        }
        let numstr: Vec<char> = number_to_string(number, radix)?.chars().collect();
        if pars.is_empty() && modifier == Modifier::None {
            return self.put_chars(&numstr);
        }
        let mincol = self.par(pars, 0, Value::FALSE, Some("mincol"))?;
        let padchar = integer_to_char(self.par(pars, 1, Value::int(SPACE), None)?)?;
        let commachar = integer_to_char(self.par(pars, 2, Value::int(',' as i64), None)?)?;
        let commawidth = self.par(pars, 3, Value::int(3), Some("commawidth"))?;
        let numstr_len = numstr.len() as i64;
        let negative = less(number, Value::int(0), "<")?;
        if mincol.is_true() {
            let mincol = int(mincol)?;
            let mut numlen = numstr_len;
            if modifier.at() && !negative {
                numlen += 1;
            }
            if modifier.colon() {
                let width = int(commawidth)?;
                if width == 0 {
                    return error::numerical_overflow("truncate-quotient");
                }
                numlen += (numstr_len - if negative { 2 } else { 1 }) / width;
            }
            if mincol > numlen {
                self.put_fill_chars(mincol - numlen, padchar)?;
            }
        }
        if modifier.at() && !negative {
            self.put_char('+')?;
        }
        if modifier.colon() {
            let width = int(commawidth)?;
            if width == 0 {
                return error::numerical_overflow("truncate-remainder");
            }
            let start = numstr_len % width;
            let ns = if negative { 1 } else { 0 };
            self.put_chars(&numstr[..start as usize])?;
            let mut i = start;
            while i < numstr_len {
                if i > ns {
                    self.put_char(commachar)?;
                }
                self.put_chars(&numstr[i as usize..((i + width).min(numstr_len)) as usize])?;
                i += width;
            }
            Ok(())
        } else {
            self.put_chars(&numstr)
        }
    }

    fn tabulate(&mut self, modifier: Modifier, pars: &[Value]) -> R<()> {
        let colnum = int(self.par(pars, 0, Value::int(1), Some("colnum"))?)?;
        let colinc = int(self.par(pars, 1, Value::int(1), Some("colinc"))?)?;
        let padch = integer_to_char(self.par(pars, 2, Value::int(SPACE), None)?)?;
        let col = self.output_col;
        let n = match modifier {
            Modifier::Colon | Modifier::ColonAt => return self.format_error("unsupported modifier for ~~t", &[]),
            Modifier::At => {
                if colinc == 0 {
                    colnum
                } else {
                    let target = col + colnum;
                    let mut c = 0;
                    while c < target {
                        c += colinc;
                    }
                    c - col
                }
            }
            Modifier::None => {
                if col < colnum {
                    colnum - col
                } else if colinc == 0 {
                    0
                } else {
                    let mut c = colnum;
                    while c < col {
                        c += colinc;
                    }
                    c - col
                }
            }
        };
        self.put_fill_chars(n, padch)
    }

    /// `~R` without parameters: cardinals and ordinals.
    fn num_to_words(&mut self, n: Value, ordinal: bool) -> R<String> {
        if !number::is_integer(n) {
            let what = if ordinal { "ordinals" } else { "cardinals" };
            return self.format_error(&format!("only integers can be converted to English {what}"), &[]);
        }
        match n.view() {
            V::Real(f) => {
                let zero = if ordinal { "zeroth" } else { "zero" };
                if f == 0.0 {
                    return Ok(zero.to_owned());
                }
                let a = f.abs();
                let index = if ordinal { words::ordinal_float_index(a) } else { words::cardinal_float_index(a) };
                exact_integer_error(Value::real(index))
            }
            _ => {
                let big = match Num::from_value(n) {
                    Some(Num::Int(i)) => BigInt::from(i),
                    Some(Num::Big(b)) => b,
                    _ => BigInt::zero(),
                };
                Ok(if ordinal { words::ordinal(&big) } else { words::cardinal(&big) })
            }
        }
    }

    /// `~@R` and `~:@R`.
    fn num_to_roman(&mut self, n: Value, old: bool) -> R<String> {
        let positive = number::is_integer(n) && !less(n, Value::int(1), "<")?;
        if !positive {
            return self.format_error("only positive integers can be romanized", &[]);
        }
        let value = match n.view() {
            V::Int(i) => i as u64,
            V::Real(f) => f as u64,
            _ => return exact_integer_error(n),
        };
        Ok(if old { words::old_roman(value) } else { words::roman(value) })
    }

    /// `~H`: `number->locale-string` in the C locale.
    fn localized_number(&mut self, w: &mut Work, params: &[Value]) -> R<()> {
        let num = self.next_arg(w)?;
        if w.modifier == Modifier::Colon {
            // The locale argument; only the C locale is supported.
            self.next_arg(w)?;
        }
        let width = opt_int(self.par(params, 0, Value::FALSE, Some("width"))?)?;
        let decimals = self.par(params, 1, Value::TRUE, Some("decimals"))?;
        let padchar = integer_to_char(self.par(params, 2, Value::int(SPACE), None)?)?;
        let decimals = if decimals == Value::TRUE { None } else { Some(int(decimals)?) };
        let text = number_to_locale_string(num, decimals)?;
        let len = text.chars().count() as i64;
        match width {
            Some(width) if len < width => {
                let pad: String = std::iter::repeat_n(padchar, (width - len) as usize).collect();
                self.put_string(&(pad + &text))
            }
            _ => self.put_string(&text),
        }
    }

    // ---- flonums

    fn fn_get(&self, i: i64) -> R<char> {
        if (0..FN_MAX as i64).contains(&i) { Ok(self.fn_str[i as usize]) } else { buffer_error("string-ref", i) }
    }

    fn fn_set(&mut self, i: i64, c: char) -> R<()> {
        if (0..FN_MAX as i64).contains(&i) {
            self.fn_str[i as usize] = c;
            Ok(())
        } else {
            buffer_error("string-set!", i)
        }
    }

    fn en_set_char(&mut self, i: i64, c: char) -> R<()> {
        if (0..EN_MAX as i64).contains(&i) {
            self.en_str[i as usize] = c;
            Ok(())
        } else {
            buffer_error("string-set!", i)
        }
    }

    fn fn_chars(&self, from: i64, to: i64) -> R<Vec<char>> {
        if from < 0 || to < from || to > FN_MAX as i64 {
            return range_error(Value::int(from), Value::int(FN_MAX as i64), Value::int(to));
        }
        Ok(self.fn_str[from as usize..to as usize].to_vec())
    }

    /// `(and (number? number) (or (inf? number) (nan? number)))`
    fn inf_or_nan(number: Value) -> R<bool> {
        match number.view() {
            V::Real(f) => Ok(!f.is_finite()),
            V::Complex(_) => error::wrong_type("inf?", 1, number),
            _ => Ok(false),
        }
    }

    fn parse_float(&mut self, num: Value, fixed: bool, scale: i64) -> R<()> {
        let num_str: Vec<char> = match num.as_string() {
            Some(s) => s.chars().collect(),
            None => number::to_string_radix(number::exact_to_inexact(num)?, 10).unwrap_or_default().chars().collect(),
        };
        self.fn_pos = true;
        self.fn_len = 0;
        let mut fn_dot: Option<i64> = None;
        self.en_pos = true;
        self.en_len = 0;
        let mut left_zeros: i64 = 0;
        let mut mantissa = true;
        let mut all_zeros = true;
        for &c in &num_str {
            if charset::is_digit(c) {
                if mantissa {
                    if c == '0' {
                        if all_zeros {
                            left_zeros += 1;
                        }
                    } else {
                        all_zeros = false;
                    }
                    self.fn_set(self.fn_len, c)?;
                    self.fn_len += 1;
                } else {
                    self.en_set_char(self.en_len, c)?;
                    self.en_len += 1;
                }
            } else if c == '-' || c == '+' {
                if mantissa {
                    self.fn_pos = c == '+';
                } else {
                    self.en_pos = c == '+';
                }
            } else if c == '.' {
                fn_dot = Some(self.fn_len);
            } else if c == 'e' || c == 'E' {
                mantissa = false;
            } else if charset::is_whitespace(c) || c == 'd' || c == '#' {
            } else {
                return self.format_error("illegal character `~c' in number->string", &[Value::char(c)]);
            }
        }
        self.fn_dot = fn_dot.unwrap_or(self.fn_len);
        if all_zeros {
            left_zeros = 0;
            self.fn_dot = 0;
            self.fn_len = 1;
        }
        if fixed {
            if left_zeros > 0 && self.fn_dot > 0 {
                if self.fn_dot > left_zeros {
                    self.fn_shiftleft(left_zeros)?;
                    self.fn_dot -= left_zeros;
                    left_zeros = 0;
                } else {
                    self.fn_shiftleft(self.fn_dot)?;
                    left_zeros -= self.fn_dot;
                    self.fn_dot = 0;
                }
            }
            if scale != 0 || self.en_len > 0 {
                let shift = scale + self.en_int();
                if all_zeros {
                } else if self.fn_dot + shift > self.fn_len {
                    self.fn_zfill(false, shift - (self.fn_len - self.fn_dot))?;
                    self.fn_dot = self.fn_len;
                } else if self.fn_dot + shift < 0 {
                    self.fn_zfill(true, -shift - self.fn_dot)?;
                    self.fn_dot = 0;
                } else if left_zeros > 0 {
                    if left_zeros <= shift {
                        self.fn_shiftleft(left_zeros)?;
                        self.fn_dot = shift - left_zeros;
                    } else {
                        self.fn_shiftleft(shift)?;
                    }
                } else {
                    self.fn_dot += shift;
                }
            }
        } else {
            let negexp = if left_zeros > 0 {
                left_zeros - self.fn_dot + 1
            } else if self.fn_dot == 0 {
                1
            } else {
                0
            };
            if left_zeros > 0 {
                self.fn_shiftleft(left_zeros)?;
                self.fn_dot = 1;
            } else if self.fn_dot == 0 {
                self.fn_dot = 1;
            }
            let exponent = self.fn_dot - scale + self.en_int() - negexp;
            self.en_set(exponent)?;
            if all_zeros {
                self.en_set(0)?;
                self.fn_dot = 1;
            } else if scale < 0 {
                self.fn_zfill(true, -scale)?;
                self.fn_dot = 0;
            } else if scale > self.fn_dot {
                self.fn_zfill(false, scale - self.fn_dot)?;
                self.fn_dot = scale;
            } else {
                self.fn_dot = scale;
            }
        }
        Ok(())
    }

    fn en_int(&self) -> i64 {
        let mut n: i64 = 0;
        for &c in &self.en_str[..self.en_len as usize] {
            n = n.wrapping_mul(10).wrapping_add(c as i64 - '0' as i64);
        }
        if self.en_pos { n } else { -n }
    }

    fn en_set(&mut self, en: i64) -> R<()> {
        self.en_len = 0;
        self.en_pos = en >= 0;
        for c in en.to_string().chars() {
            if charset::is_digit(c) {
                self.en_set_char(self.en_len, c)?;
                self.en_len += 1;
            }
        }
        Ok(())
    }

    fn fn_zfill(&mut self, left: bool, n: i64) -> R<()> {
        if n + self.fn_len > FN_MAX as i64 {
            return self.format_error("number is too long to format (enlarge format:fn-max)", &[]);
        }
        self.fn_len += n;
        if left {
            let mut i = self.fn_len;
            while i >= 0 {
                let c = if i < n { '0' } else { self.fn_get(i - n)? };
                self.fn_set(i, c)?;
                i -= 1;
            }
        } else {
            for i in self.fn_len - n..self.fn_len {
                self.fn_set(i, '0')?;
            }
        }
        Ok(())
    }

    fn fn_shiftleft(&mut self, n: i64) -> R<()> {
        if n > self.fn_len {
            return self.format_error("internal error in format:fn-shiftleft (~d,~d)", &[Value::int(n), Value::int(self.fn_len)]);
        }
        for i in n..self.fn_len {
            let c = self.fn_get(i)?;
            self.fn_set(i - n, c)?;
        }
        self.fn_len -= n;
        Ok(())
    }

    fn fn_round(&mut self, digits: i64) -> R<()> {
        let digits = digits + self.fn_dot;
        let mut i = digits;
        let mut c: i64 = 5;
        while !(c == 0 || i < 0) {
            c += self.fn_get(i)? as i64 - '0' as i64;
            let code = if c < 10 { c + '0' as i64 } else { c - 10 + '0' as i64 };
            self.fn_set(i, integer_to_char(Value::int(code))?)?;
            c = if c < 10 { 0 } else { 1 };
            i -= 1;
        }
        self.fn_len = digits;
        if c == 1 {
            self.fn_zfill(true, 1)?;
            self.fn_set(0, '1')?;
            self.fn_dot += 1;
        }
        Ok(())
    }

    fn fn_out(&mut self, modifier: Modifier, add_leading_zero: bool) -> R<()> {
        if self.fn_pos {
            if modifier == Modifier::At {
                self.put_char('+')?;
            }
        } else {
            self.put_char('-')?;
        }
        if self.fn_dot == 0 {
            if add_leading_zero {
                self.put_char('0')?;
            }
        } else {
            let int_part = self.fn_chars(0, self.fn_dot)?;
            self.put_chars(&int_part)?;
        }
        self.put_char('.')?;
        let frac = self.fn_chars(self.fn_dot, self.fn_len)?;
        self.put_chars(&frac)
    }

    fn en_out(&mut self, edigits: Option<i64>, expch: Option<i64>) -> R<()> {
        let e = match expch {
            Some(code) => integer_to_char(Value::int(code))?,
            None => 'E',
        };
        self.put_char(e)?;
        self.put_char(if self.en_pos { '+' } else { '-' })?;
        if let Some(edigits) = edigits
            && self.en_len < edigits
        {
            self.put_fill_chars(edigits - self.en_len, '0')?;
        }
        let digits = self.en_str[..self.en_len as usize].to_vec();
        self.put_chars(&digits)
    }

    fn fn_strip(&mut self) -> R<()> {
        self.fn_set(self.fn_len, '0')?;
        let mut i = self.fn_len;
        while self.fn_get(i)? == '0' && i > self.fn_dot {
            i -= 1;
        }
        self.fn_len = i + 1;
        Ok(())
    }

    fn fn_zlead(&self) -> R<i64> {
        let mut i = 0;
        while i != self.fn_len && self.fn_get(i)? == '0' {
            i += 1;
        }
        Ok(if i == self.fn_len { 0 } else { i })
    }

    fn out_inf_nan(
        &mut self,
        number: Value,
        width: Option<i64>,
        digits: Option<i64>,
        edigits: Option<i64>,
        overch: Option<i64>,
        padch: Option<i64>,
    ) -> R<()> {
        let s = number::to_string_radix(number, 10).unwrap_or_default();
        let len = s.chars().count() as i64;
        let dot = s.find('.').unwrap_or(0) as i64;
        let digits = digits.unwrap_or(0) + edigits.map_or(0, |e| e + 2);
        if let (Some(width), Some(overch)) = (width, overch)
            && width < len
        {
            return self.put_fill_chars(width, integer_to_char(Value::int(overch))?);
        }
        let leftpad = width.map_or(0, |w| (w - len.max(dot + 1 + digits)).max(0));
        let rightpad = width.map_or(0, |w| (w - leftpad - len).max(0));
        let padch = integer_to_char(Value::int(padch.unwrap_or(SPACE)))?;
        self.put_fill_chars(leftpad, padch)?;
        self.put_string(&s)?;
        self.put_fill_chars(rightpad, padch)
    }

    fn check_float_arg(&mut self, number: Value, message: &str) -> R<()> {
        if number::is_number(number) || number.is_string() { Ok(()) } else { self.format_error(message, &[]) }
    }

    /// `~F`
    fn out_fixed(&mut self, modifier: Modifier, number: Value, pars: &[Value]) -> R<()> {
        self.check_float_arg(number, "argument is not a number or a number string")?;
        let width = opt_int(self.par(pars, 0, Value::FALSE, Some("width"))?)?;
        let digits = opt_int(self.par(pars, 1, Value::FALSE, Some("digits"))?)?;
        let scale = int(self.par(pars, 2, Value::int(0), None)?)?;
        let overch = opt_int(self.par(pars, 3, Value::FALSE, None)?)?;
        let padch = int(self.par(pars, 4, Value::int(SPACE), None)?)?;
        let at = modifier == Modifier::At;
        if number::is_number(number) && Self::inf_or_nan(number)? {
            return self.out_inf_nan(number, width, digits, None, overch, Some(padch));
        }
        if let Some(digits) = digits {
            self.parse_float(number, true, scale)?;
            if self.fn_len - self.fn_dot <= digits {
                self.fn_zfill(false, digits - (self.fn_len - self.fn_dot))?;
            } else {
                self.fn_round(digits)?;
            }
            match width {
                Some(width) => {
                    let mut numlen = self.fn_len + 1;
                    if !self.fn_pos || at {
                        numlen += 1;
                    }
                    if self.fn_dot == 0 && width > digits + 1 {
                        numlen += 1;
                    }
                    if numlen < width {
                        self.put_fill_chars(width - numlen, integer_to_char(Value::int(padch))?)?;
                    }
                    match overch {
                        Some(overch) if numlen > width => self.put_fill_chars(width, integer_to_char(Value::int(overch))?),
                        _ => self.fn_out(modifier, width > digits + 1),
                    }
                }
                None => self.fn_out(modifier, true),
            }
        } else {
            self.parse_float(number, true, scale)?;
            self.fn_strip()?;
            match width {
                Some(width) => {
                    let mut numlen = self.fn_len + 1;
                    if !self.fn_pos || at {
                        numlen += 1;
                    }
                    if self.fn_dot == 0 {
                        numlen += 1;
                    }
                    if numlen < width {
                        self.put_fill_chars(width - numlen, integer_to_char(Value::int(padch))?)?;
                    }
                    if numlen > width {
                        let dot_index = numlen - (self.fn_len - self.fn_dot);
                        if dot_index > width {
                            match overch {
                                Some(overch) => self.put_fill_chars(width, integer_to_char(Value::int(overch))?),
                                None => self.fn_out(modifier, true),
                            }
                        } else {
                            self.fn_round(width - dot_index)?;
                            self.fn_out(modifier, true)
                        }
                    } else {
                        self.fn_out(modifier, true)
                    }
                }
                None => self.fn_out(modifier, true),
            }
        }
    }

    /// `~E`
    fn out_expon(&mut self, modifier: Modifier, number: Value, pars: &[Value]) -> R<()> {
        self.check_float_arg(number, "argument is not a number")?;
        let width = opt_int(self.par(pars, 0, Value::FALSE, Some("width"))?)?;
        let digits = opt_int(self.par(pars, 1, Value::FALSE, Some("digits"))?)?;
        let edigits = opt_int(self.par(pars, 2, Value::FALSE, Some("exponent digits"))?)?;
        let scale = int(self.par(pars, 3, Value::int(1), None)?)?;
        let overch = opt_int(self.par(pars, 4, Value::FALSE, None)?)?;
        let padch = int(self.par(pars, 5, Value::int(SPACE), None)?)?;
        let expch = opt_int(self.par(pars, 6, Value::FALSE, None)?)?;
        let at = modifier == Modifier::At;
        if number::is_number(number) && Self::inf_or_nan(number)? {
            return self.out_inf_nan(number, width, digits, edigits, overch, Some(padch));
        }
        let exp_len = |en_len: i64| match edigits {
            Some(e) if e >= en_len => e,
            _ => en_len,
        };
        if let Some(digits) = digits {
            let digits = if scale > 0 { if scale < digits + 2 { digits - scale + 1 } else { 0 } } else { digits };
            self.parse_float(number, false, scale)?;
            if self.fn_len - self.fn_dot <= digits {
                self.fn_zfill(false, digits - (self.fn_len - self.fn_dot))?;
            } else {
                self.fn_round(digits)?;
            }
            match width {
                Some(width) => {
                    if let (Some(e), Some(overch)) = (edigits, overch)
                        && self.en_len > e
                    {
                        return self.put_fill_chars(width, integer_to_char(Value::int(overch))?);
                    }
                    let mut numlen = self.fn_len + 3;
                    if !self.fn_pos || at {
                        numlen += 1;
                    }
                    if self.fn_dot == 0 && width > digits + 1 {
                        numlen += 1;
                    }
                    numlen += exp_len(self.en_len);
                    if numlen < width {
                        self.put_fill_chars(width - numlen, integer_to_char(Value::int(padch))?)?;
                    }
                    match overch {
                        Some(overch) if numlen > width => self.put_fill_chars(width, integer_to_char(Value::int(overch))?),
                        _ => {
                            self.fn_out(modifier, width > numlen - 1)?;
                            self.en_out(edigits, expch)
                        }
                    }
                }
                None => {
                    self.fn_out(modifier, true)?;
                    self.en_out(edigits, expch)
                }
            }
        } else {
            self.parse_float(number, false, scale)?;
            self.fn_strip()?;
            match width {
                Some(width) => {
                    if let (Some(e), Some(overch)) = (edigits, overch)
                        && self.en_len > e
                    {
                        return self.put_fill_chars(width, integer_to_char(Value::int(overch))?);
                    }
                    let mut numlen = self.fn_len + 3;
                    if !self.fn_pos || at {
                        numlen += 1;
                    }
                    if self.fn_dot == 0 {
                        numlen += 1;
                    }
                    numlen += exp_len(self.en_len);
                    if numlen < width {
                        self.put_fill_chars(width - numlen, integer_to_char(Value::int(padch))?)?;
                    }
                    if numlen > width {
                        let f = self.fn_len - self.fn_dot;
                        if numlen - f > width {
                            if let Some(overch) = overch {
                                return self.put_fill_chars(width, integer_to_char(Value::int(overch))?);
                            }
                        } else {
                            self.fn_round(f - numlen + width)?;
                        }
                    }
                    self.fn_out(modifier, true)?;
                    self.en_out(edigits, expch)
                }
                None => {
                    self.fn_out(modifier, true)?;
                    self.en_out(edigits, expch)
                }
            }
        }
    }

    /// `~G`
    fn out_general(&mut self, modifier: Modifier, number: Value, pars: &[Value]) -> R<()> {
        self.check_float_arg(number, "argument is not a number or a number string")?;
        let raw = |i: usize| pars.get(i).copied().unwrap_or(Value::FALSE);
        let width = opt_int(raw(0))?;
        let digits = opt_int(raw(1))?;
        let edigits = opt_int(raw(2))?;
        let overch = raw(4);
        let padch = raw(5);
        if number::is_number(number) && Self::inf_or_nan(number)? {
            return self.out_inf_nan(number, width, digits, edigits, opt_int(overch)?, opt_int(padch)?);
        }
        self.parse_float(number, true, 0)?;
        self.fn_strip()?;
        let ee = edigits.map_or(4, |e| e + 2);
        let ww = width.map(|w| w - ee);
        let n = if self.fn_dot == 0 { -self.fn_zlead()? } else { self.fn_dot };
        let d = digits.unwrap_or_else(|| self.fn_len.max(n.min(7)));
        let dd = d - n;
        if 0 <= dd && dd <= d {
            let ww = ww.map_or(Value::FALSE, Value::int);
            self.out_fixed(modifier, number, &[ww, Value::int(dd), Value::FALSE, overch, padch])?;
            self.put_fill_chars(ee, ' ')
        } else {
            self.out_expon(modifier, number, pars)
        }
    }

    /// `~$`
    fn out_dollar(&mut self, modifier: Modifier, number: Value, pars: &[Value]) -> R<()> {
        self.check_float_arg(number, "argument is not a number or a number string")?;
        let digits = int(self.par(pars, 0, Value::int(2), Some("digits"))?)?;
        let mindig = int(self.par(pars, 1, Value::int(1), Some("mindig"))?)?;
        let width = int(self.par(pars, 2, Value::int(0), Some("width"))?)?;
        let padch = int(self.par(pars, 3, Value::int(SPACE), None)?)?;
        if number::is_number(number) && Self::inf_or_nan(number)? {
            return self.out_inf_nan(number, Some(width), Some(digits), None, None, Some(padch));
        }
        self.parse_float(number, true, 0)?;
        if self.fn_len - self.fn_dot <= digits {
            self.fn_zfill(false, digits - (self.fn_len - self.fn_dot))?;
        } else {
            self.fn_round(digits)?;
        }
        let mut numlen = self.fn_len + 1;
        if !self.fn_pos || modifier.at() {
            numlen += 1;
        }
        if mindig > self.fn_dot {
            numlen += mindig - self.fn_dot;
        }
        let sign = if self.fn_pos { '+' } else { '-' };
        if numlen < width {
            let pad = integer_to_char(Value::int(padch))?;
            match modifier {
                Modifier::Colon => {
                    if !self.fn_pos {
                        self.put_char('-')?;
                    }
                    self.put_fill_chars(width - numlen, pad)?;
                }
                Modifier::At => {
                    self.put_fill_chars(width - numlen, pad)?;
                    self.put_char(sign)?;
                }
                Modifier::ColonAt => {
                    self.put_char(sign)?;
                    self.put_fill_chars(width - numlen, pad)?;
                }
                Modifier::None => {
                    self.put_fill_chars(width - numlen, pad)?;
                    if !self.fn_pos {
                        self.put_char('-')?;
                    }
                }
            }
        } else if self.fn_pos {
            if modifier.at() {
                self.put_char('+')?;
            }
        } else {
            self.put_char('-')?;
        }
        if mindig > self.fn_dot {
            self.put_fill_chars(mindig - self.fn_dot, '0')?;
        }
        let int_part = self.fn_chars(0, self.fn_dot)?;
        self.put_chars(&int_part)?;
        self.put_char('.')?;
        let frac = self.fn_chars(self.fn_dot, self.fn_len)?;
        self.put_chars(&frac)
    }
}

// ---- number->locale-string ---------------------------------------------------

/// A real number as `(ice-9 i18n)` computes with it: flonums stay inexact.
#[derive(Clone)]
enum Real {
    Exact(BigRational),
    Inexact(f64),
}

fn round_half_even(r: &BigRational) -> BigInt {
    let floor = r.floor();
    let diff = r - &floor;
    let half = BigRational::new(BigInt::one(), BigInt::from(2));
    let base = floor.to_integer();
    match diff.cmp(&half) {
        Ordering::Less => base,
        Ordering::Greater => base + 1,
        Ordering::Equal => {
            if base.is_even() {
                base
            } else {
                base + 1
            }
        }
    }
}

/// `(round (inexact->exact x))` as a string of decimal digits.
fn rounded_digits(x: &Real) -> R<String> {
    let exact = match x {
        Real::Exact(r) => r.clone(),
        Real::Inexact(f) => match BigRational::from_float(*f) {
            Some(r) => r,
            None => return error::wrong_type("inexact->exact", 1, Value::real(*f)),
        },
    };
    Ok(round_half_even(&exact).to_string())
}

fn ten_pow(n: i64) -> BigInt {
    num_traits::pow(BigInt::from(10), n.max(0) as usize)
}

impl Real {
    fn floor(&self) -> Real {
        match self {
            Real::Exact(r) => Real::Exact(r.floor()),
            Real::Inexact(f) => Real::Inexact(f.floor()),
        }
    }
    fn sub(&self, other: &Real) -> Real {
        match (self, other) {
            (Real::Exact(a), Real::Exact(b)) => Real::Exact(a - b),
            (a, b) => Real::Inexact(a.to_f64() - b.to_f64()),
        }
    }
    /// `(* (expt 10 n) x)`
    fn scale(&self, n: i64) -> Real {
        let p = ten_pow(n);
        match self {
            Real::Exact(r) => Real::Exact(r * BigRational::from_integer(p)),
            Real::Inexact(f) => Real::Inexact(p.to_f64().unwrap_or(f64::INFINITY) * f),
        }
    }
    fn to_f64(&self) -> f64 {
        match self {
            Real::Exact(r) => r.to_f64().unwrap_or(f64::NAN),
            Real::Inexact(f) => *f,
        }
    }
    fn is_zero(&self) -> bool {
        match self {
            Real::Exact(r) => r.is_zero(),
            Real::Inexact(f) => *f == 0.0,
        }
    }
    fn num_eq(&self, other: &Real) -> bool {
        match (self, other) {
            (Real::Exact(a), Real::Exact(b)) => a == b,
            (a, b) => a.to_f64() == b.to_f64(),
        }
    }
}

/// `number-decimal-string`
fn number_decimal_string(number: &Real, digit_count: Option<i64>) -> R<String> {
    const MAX_DECIMALS: i64 = 5;
    match digit_count {
        Some(count) => {
            let x = number.sub(&number.floor()).scale(count);
            let digits = rounded_digits(&x)?;
            let len = digits.chars().count() as i64;
            Ok(if len < count {
                "0".repeat((count - len) as usize) + &digits
            } else {
                digits.chars().skip((len - count) as usize).collect()
            })
        }
        None => {
            let mut decimals = 0;
            loop {
                let scaled = number.scale(decimals);
                if scaled.num_eq(&scaled.floor()) || decimals >= MAX_DECIMALS {
                    let fraction = scaled.sub(&number.floor().scale(decimals));
                    let digits = rounded_digits(&fraction)?;
                    return Ok(if fraction.is_zero() { String::new() } else { digits });
                }
                decimals += 1;
            }
        }
    }
}

/// `(number->locale-string number fraction-digits)` in the C locale.
fn number_to_locale_string(number: Value, fraction_digits: Option<i64>) -> R<String> {
    let real = match Num::from_value(number) {
        Some(Num::Int(i)) => Real::Exact(BigRational::from_integer(BigInt::from(i))),
        Some(Num::Big(b)) => Real::Exact(BigRational::from_integer(b)),
        Some(Num::Rat(r)) => Real::Exact(r),
        Some(Num::Real(f)) => Real::Inexact(f),
        _ => return error::wrong_type(">", 1, number),
    };
    let sign = if less(number, Value::int(0), "<")? { "-" } else { "" };
    let abs = match &real {
        Real::Exact(r) => Real::Exact(r.abs()),
        Real::Inexact(f) => Real::Inexact(f.abs()),
    };
    let int_part = rounded_digits(&abs.floor())?;
    let dec = number_decimal_string(&abs, fraction_digits)?;
    let dec = if dec.is_empty() || fraction_digits == Some(0) {
        String::new()
    } else {
        match fraction_digits {
            Some(n) if (n as usize) < dec.chars().count() => format!(".{}", dec.chars().take(n as usize).collect::<String>()),
            _ => format!(".{dec}"),
        }
    };
    Ok(format!("{sign}{int_part}{dec}"))
}

// ---- entry points -------------------------------------------------------------

/// `(format destination format-string arg ...)` from `(ice-9 format)`.
pub fn format_to(destination: Value, format_string: Value, args: &[Value]) -> R {
    let Some(text) = format_string.as_string() else {
        return throw(
            sym!("misc-error"),
            Value::FALSE,
            "format: expected a string for format string ~S",
            Value::list(&[format_string]),
            Value::FALSE,
        );
    };
    let sink = if destination.is_false() {
        Sink::Buf(String::new())
    } else {
        let port = if destination == Value::TRUE { port::current_output_port() } else { destination };
        match port::as_port(port) {
            Some(p) if p.is_output() => Sink::Port(p),
            _ => {
                let message = format!("format: bad destination `{}'", display_string(destination));
                return error::misc("", "~A", &[Value::string(message)]);
            }
        }
    };
    let output_col = match &sink {
        Sink::Buf(_) => 0,
        Sink::Port(p) => {
            if p.is_input() {
                p.column.get()
            } else {
                p.out_column.get()
            }
        }
    };
    let mut f = Fmt {
        destination,
        top: text.chars().collect(),
        format_args: args.to_vec(),
        sink,
        output_col,
        flush_output: false,
        case_conversion: None,
        pos: 0,
        arg_pos: 0,
        read_proof: false,
        fn_str: vec!['\0'; FN_MAX],
        fn_len: 0,
        fn_dot: 0,
        fn_pos: true,
        en_str: vec!['\0'; EN_MAX],
        en_len: 0,
        en_pos: true,
    };
    let top = f.top.clone();
    let arg_pos = f.format_work(&top, args)?;
    let arg_len = args.len() as i64;
    if arg_pos > arg_len {
        f.arg_pos = arg_len + 1;
        if let Some(out) = port::as_port(port::current_output_port()) {
            out.write_str(&f.arg_pos.to_string())?;
        }
        return f.format_error("~a missing argument~:p", &[Value::int(arg_pos - arg_len)]);
    }
    if f.flush_output
        && let Sink::Port(p) = &f.sink
    {
        p.flush();
    }
    Ok(match f.sink {
        Sink::Buf(b) => Value::string(b),
        Sink::Port(_) => Value::TRUE,
    })
}

/// `(format #f fmt arg ...)`
pub fn format(fmt: &str, args: &[Value]) -> R<String> {
    let v = format_to(Value::FALSE, Value::str(fmt), args)?;
    Ok(v.as_string().unwrap_or_default())
}

pub(crate) fn init() {
    use crate::prim;

    prim!("simple-format", 2, 0, true, simple_format_prim);
    // Guile's core `format` is `simple-format` until (ice-9 format) is
    // loaded; LilyPond always loads it, so `format` is the full version.
    prim!("format", 2, 0, true, |a| format_to(a[0], a[1], &a[2..]));
}
