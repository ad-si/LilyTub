//! The S-expression reader: a port of Guile 3.0's `ice-9/read.scm`.
//!
//! The structure follows read.scm closely: the same dispatch on the first
//! character, the same helper procedures (named after their Scheme
//! counterparts), the same order of checks and the same error texts.  The
//! exact number of characters consumed matters, as LilyPond's lexer
//! continues from wherever the reader stopped.

use std::cell::RefCell;

use rustc_hash::FxHashMap;

use crate::error::{self, R};
use crate::port::Port;
use crate::prims::charset;
use crate::value::{V, Value, equal, intern, keyword};
use crate::{number, printer, sym};

#[derive(Clone, Copy)]
pub struct SourceLoc {
    pub file: Value,
    pub line: i64,
    pub column: i64,
}

thread_local! {
    static HASH_EXTENSIONS: RefCell<Vec<(char, Value)>> = const { RefCell::new(Vec::new()) };
    static LOCATIONS: RefCell<FxHashMap<Value, SourceLoc>> = RefCell::new(FxHashMap::default());
    static OPTIONS: RefCell<[Value; OPTION_COUNT]> = const { RefCell::new(DEFAULT_OPTIONS) };
}

/// Registers `proc` to read `#<chr>...` syntax; called as `(proc chr port)`.
/// A false `proc` removes the extension.
pub fn read_hash_extend(chr: char, proc: Value) {
    HASH_EXTENSIONS.with(|h| {
        let mut h = h.borrow_mut();
        h.retain(|(c, _)| *c != chr);
        if proc.is_true() {
            h.push((chr, proc));
        }
    });
}

/// `read-hash-procedure`.
fn read_hash_procedure(chr: char) -> Option<Value> {
    HASH_EXTENSIONS.with(|h| h.borrow().iter().find(|(c, _)| *c == chr).map(|(_, p)| *p))
}

/// `supports-source-properties?`: heap objects other than symbols and
/// keywords.
pub fn supports_source_properties(v: Value) -> bool {
    matches!(
        v.view(),
        V::Pair(_)
            | V::Str(_)
            | V::Real(_)
            | V::Big(_)
            | V::Ratio(_)
            | V::Complex(_)
            | V::Vector(_)
            | V::Closure(_)
            | V::Prim(_)
            | V::Variable(_)
            | V::Values(_)
            | V::Foreign(_)
    )
}

/// Where the datum `v` was read from.
pub fn source_location(v: Value) -> Option<SourceLoc> {
    if !supports_source_properties(v) {
        return None;
    }
    LOCATIONS.with(|l| l.borrow().get(&v).copied())
}

pub fn set_source_location(v: Value, loc: SourceLoc) {
    if supports_source_properties(v) {
        LOCATIONS.with(|l| l.borrow_mut().insert(v, loc));
    }
}

// ---- read options ------------------------------------------------------------

// Bit fields of the reader options, as in read.scm.  Each option takes two
// bits; in per-port options the value #b11 means "inherit the global
// setting".
const BITFIELD_RECORD_POSITIONS: u32 = 0;
const BITFIELD_CASE_INSENSITIVE: u32 = 2;
const BITFIELD_KEYWORD_STYLE: u32 = 4;
const BITFIELD_R6RS_ESCAPES: u32 = 6;
const BITFIELD_SQUARE_BRACKETS: u32 = 8;
const BITFIELD_HUNGRY_EOL_ESCAPES: u32 = 10;
const BITFIELD_CURLY_INFIX: u32 = 12;
const BITFIELD_R7RS_SYMBOLS: u32 = 14;
const BITFIELD_BYTESTRINGS: u32 = 16;
const READ_OPTION_BITS: u32 = 18;
const READ_OPTION_MASK: u32 = 0b11;
const READ_OPTION_INHERIT: u32 = 0b11;
/// Per-port read options that inherit every global setting.
pub const READ_OPTIONS_INHERIT_ALL: u32 = (1 << READ_OPTION_BITS) - 1;

const KEYWORD_STYLE_HASH_PREFIX: u32 = 0;
const KEYWORD_STYLE_PREFIX: u32 = 1;
const KEYWORD_STYLE_POSTFIX: u32 = 2;

const OPTION_COUNT: usize = 9;
/// Indices into the option table: `positions`, the one non-boolean option
/// `keywords`, and `r6rs-hex-escapes`.
const POSITIONS: usize = 0;
const KEYWORDS: usize = 2;
const R6RS_HEX_ESCAPES: usize = 3;

/// `scm_read_opts` (read.c): name, bit field and documentation.
const OPTION_TABLE: [(&str, u32, &str); OPTION_COUNT] = [
    ("positions", BITFIELD_RECORD_POSITIONS, "Record positions of source code expressions."),
    ("case-insensitive", BITFIELD_CASE_INSENSITIVE, "Convert symbols to lower case."),
    ("keywords", BITFIELD_KEYWORD_STYLE, "Style of keyword recognition: #f, 'prefix or 'postfix."),
    ("r6rs-hex-escapes", BITFIELD_R6RS_ESCAPES, "Use R6RS variable-length character and string hex escapes."),
    ("square-brackets", BITFIELD_SQUARE_BRACKETS, "Treat `[' and `]' as parentheses, for R6RS compatibility."),
    ("hungry-eol-escapes", BITFIELD_HUNGRY_EOL_ESCAPES, "In strings, consume leading whitespace after an escaped end-of-line."),
    ("curly-infix", BITFIELD_CURLY_INFIX, "Support SRFI-105 curly infix expressions."),
    ("r7rs-symbols", BITFIELD_R7RS_SYMBOLS, "Support R7RS |...| symbol notation."),
    ("bytestrings", BITFIELD_BYTESTRINGS, "Read bytestrings (SRFI 207), e.g. #u8\"\\xe2;\\x88;\\x9e; Improbability\"."),
];

const DEFAULT_OPTIONS: [Value; OPTION_COUNT] =
    [Value::TRUE, Value::FALSE, Value::FALSE, Value::FALSE, Value::TRUE, Value::FALSE, Value::FALSE, Value::FALSE, Value::FALSE];

/// `get_option_setting` (options.c): the enabled options, in reverse
/// table order.
fn get_option_setting() -> Value {
    OPTIONS.with(|o| {
        let o = o.borrow();
        let mut ls = Value::NIL;
        for (i, (name, _, _)) in OPTION_TABLE.iter().enumerate() {
            if i == KEYWORDS {
                ls = Value::cons(intern(name), Value::cons(o[i], ls));
            } else if o[i].is_true() {
                ls = Value::cons(intern(name), ls);
            }
        }
        ls
    })
}

/// `get_documented_option_setting` (options.c).
fn get_documented_option_setting() -> Value {
    OPTIONS.with(|o| {
        let o = o.borrow();
        let items: Vec<Value> = OPTION_TABLE
            .iter()
            .enumerate()
            .map(|(i, (name, _, doc))| {
                let value = if i == KEYWORDS {
                    o[i]
                } else if o[i].is_true() {
                    sym!("yes")
                } else {
                    sym!("no")
                };
                Value::list(&[intern(name), value, Value::str(doc)])
            })
            .collect();
        Value::list(&items)
    })
}

/// `change_option_setting` (options.c): booleans not mentioned are
/// disabled, `keywords` keeps its value unless given.
fn change_option_setting(args: Value) -> R<()> {
    const SUBR: &str = "read-options-interface";
    let mut new = OPTIONS.with(|o| *o.borrow());
    for (i, v) in new.iter_mut().enumerate() {
        if i != KEYWORDS {
            *v = Value::FALSE;
        }
    }
    let mut args = args;
    while let Some(pair) = args.as_pair() {
        let name = pair.car();
        match OPTION_TABLE.iter().position(|(n, _, _)| name.symbol_name() == Some(n)) {
            Some(KEYWORDS) => {
                args = pair.cdr();
                new[KEYWORDS] = args.car()?;
            }
            Some(i) => new[i] = Value::TRUE,
            None => return error::misc(SUBR, "Unknown option name: ~S", &[name]),
        }
        args = args.cdr()?;
    }
    OPTIONS.with(|o| *o.borrow_mut() = new);
    Ok(())
}

/// `read-options-interface`: with no argument the current settings, with
/// `#t` the documented settings; otherwise sets the options from the list
/// and returns the previous settings.
fn read_options_interface(arg: Option<Value>) -> R {
    match arg {
        None => Ok(get_option_setting()),
        Some(Value::TRUE) => Ok(get_documented_option_setting()),
        Some(setting) => {
            if !setting.is_list() {
                return error::wrong_type("read-options-interface", 1, setting);
            }
            let old = get_option_setting();
            change_option_setting(setting)?;
            Ok(old)
        }
    }
}

/// Whether the global `keywords` read option is set; the printer then
/// quotes symbols that look like keywords.
pub fn keyword_style_option() -> bool {
    OPTIONS.with(|o| o.borrow()[KEYWORDS].is_true())
}

/// Whether the global `r6rs-hex-escapes` read option is set, which also
/// selects the escapes the printer uses.
pub fn r6rs_escapes_option() -> bool {
    OPTIONS.with(|o| o.borrow()[R6RS_HEX_ESCAPES].is_true())
}

/// Defines the reader's primitives.
pub(crate) fn init() {
    crate::prim!("read-options-interface", 0, 1, false, |a| read_options_interface(crate::prims::opt_arg(a, 0)));
}

/// `compute-reader-options`: the global options overridden by the port's.
fn compute_reader_options(port: &Port) -> u32 {
    let port_options = port.read_options.get();
    let option = |field: u32, exp: u32| {
        let port_option = port_options & (READ_OPTION_MASK << field);
        if port_option == READ_OPTION_INHERIT << field { exp } else { port_option }
    };
    OPTIONS.with(|o| {
        let o = o.borrow();
        let mut opts = 0;
        for (i, &(_, field, _)) in OPTION_TABLE.iter().enumerate() {
            let value = if i == KEYWORDS {
                if o[i] == sym!("prefix") {
                    KEYWORD_STYLE_PREFIX
                } else if o[i] == sym!("postfix") {
                    KEYWORD_STYLE_POSTFIX
                } else {
                    KEYWORD_STYLE_HASH_PREFIX
                }
            } else {
                u32::from(o[i].is_true())
            };
            opts |= option(field, value << field);
        }
        opts
    })
}

fn set_option(options: u32, field: u32, new: u32) -> u32 {
    (new << field) | (options & !(0b11 << field))
}

// ---- the reader ----------------------------------------------------------------

/// Reads one datum; returns the EOF object at end of input.
pub fn read(port: &Port) -> R {
    let mut reader = Reader::new(port);
    match reader.next_non_whitespace()? {
        None => Ok(Value::EOF),
        Some(ch) => reader.read_expr(ch),
    }
}

/// Reads all data from a string.
pub fn read_all(text: &str) -> R<Vec<Value>> {
    let port = crate::port::open_input_string(text);
    let port = crate::port::as_port(port).unwrap();
    let mut out = Vec::new();
    loop {
        let v = read(port)?;
        if v == Value::EOF {
            return Ok(out);
        }
        out.push(v);
    }
}

/// The state of one call to `read` (`%read` in read.scm).
struct Reader<'a> {
    port: &'a Port,
    opts: u32,
    /// Nesting depth of curly-infix lists.
    neoteric: u32,
    /// Whether `positions` is among the global read options.
    record_positions: bool,
    filename: Value,
}

fn is_hex_digit(ch: Option<char>) -> Option<u32> {
    ch.filter(char::is_ascii_hexdigit).and_then(|c| c.to_digit(16))
}

/// Unicode general category Zs (space separators).
pub fn is_space_separator(c: char) -> bool {
    matches!(c, ' ' | '\u{a0}' | '\u{1680}' | '\u{2000}'..='\u{200a}' | '\u{202f}' | '\u{205f}' | '\u{3000}')
}

/// The character names of read-character: R5RS, R6RS, R7RS, the C0 control
/// names and some alternatives, matched case-insensitively.
const CHAR_NAMES: [(&str, char); 46] = [
    ("space", ' '),
    ("newline", '\n'),
    ("nul", '\0'),
    ("alarm", '\x07'),
    ("backspace", '\x08'),
    ("tab", '\t'),
    ("linefeed", '\n'),
    ("vtab", '\x0b'),
    ("page", '\x0c'),
    ("return", '\r'),
    ("esc", '\x1b'),
    ("delete", '\x7f'),
    ("escape", '\x1b'),
    ("soh", '\x01'),
    ("stx", '\x02'),
    ("etx", '\x03'),
    ("eot", '\x04'),
    ("enq", '\x05'),
    ("ack", '\x06'),
    ("bel", '\x07'),
    ("bs", '\x08'),
    ("ht", '\x09'),
    ("lf", '\x0a'),
    ("vt", '\x0b'),
    ("ff", '\x0c'),
    ("cr", '\x0d'),
    ("so", '\x0e'),
    ("si", '\x0f'),
    ("dle", '\x10'),
    ("dc1", '\x11'),
    ("dc2", '\x12'),
    ("dc3", '\x13'),
    ("dc4", '\x14'),
    ("nak", '\x15'),
    ("syn", '\x16'),
    ("etb", '\x17'),
    ("can", '\x18'),
    ("em", '\x19'),
    ("sub", '\x1a'),
    ("fs", '\x1c'),
    ("gs", '\x1d'),
    ("rs", '\x1e'),
    ("us", '\x1f'),
    ("sp", ' '),
    ("del", '\x7f'),
    ("null", '\0'),
];
const ALT_CHAR_NAMES: [(&str, char); 2] = [("nl", '\n'), ("np", '\x0c')];

/// Guile's fixnum range, beyond which `integer->char` reports a type
/// error rather than a range error.
const GUILE_FIXNUM_MAX: i64 = (1 << 61) - 1;
const GUILE_FIXNUM_MIN: i64 = -(1 << 61);

/// `integer->char` as compiled into read.scm.
fn integer_to_char(n: Value) -> R<char> {
    match n.as_fixnum().filter(|n| (GUILE_FIXNUM_MIN..=GUILE_FIXNUM_MAX).contains(n)) {
        Some(code) => match u32::try_from(code).ok().and_then(char::from_u32) {
            Some(c) => Ok(c),
            None => {
                error::scm_error(sym!("out-of-range"), "integer->char", "Argument 1 out of range: ~S", Value::list(&[n]), Value::list(&[n]))
            }
        },
        None => error::scm_error(
            sym!("wrong-type-arg"),
            "integer->char",
            "Wrong type argument in position 1 (expecting small integer): ~S",
            Value::list(&[n]),
            Value::list(&[n]),
        ),
    }
}

/// `string->number`, the reader's only way of parsing numbers.
fn string_to_number(s: &str, radix: u32) -> R<Option<Value>> {
    number::read_number(s, radix)
}

/// The value of a string of hex digits.
fn hex_value(digits: &str) -> R {
    match u64::from_str_radix(digits, 16) {
        Ok(n) if n <= i64::MAX as u64 => Ok(Value::int(n as i64)),
        _ => Ok(string_to_number(digits, 16)?.expect("hex digits")),
    }
}

/// `(map strip-annotation ls)`: checks that `ls` is a proper list.
fn map_strip_annotation(ls: Value) -> R {
    if ls.is_list() { Ok(ls) } else { error::scm_error(sym!("wrong-type-arg"), "map", "Not a list: ~S", Value::list(&[ls]), Value::FALSE) }
}

/// `list->typed-array`.  Rank-1 `vu8` and `u8` arrays are bytevectors,
/// whose elements are checked the way `bytevector-u8-set!` does.
fn list_to_typed_array(tag: Value, shape: Value, elts: Value) -> R {
    if (tag == sym!("vu8") || tag == sym!("u8")) && shape == Value::int(1) {
        let mut bytes = Vec::new();
        for v in elts.iter() {
            const SUBR: &str = "bytevector-u8-set!";
            match v.as_fixnum() {
                Some(b) if (0..=255).contains(&b) => bytes.push(b as u8),
                Some(_) => {
                    return error::scm_error(sym!("out-of-range"), SUBR, "Value out of range: ~S", Value::list(&[v]), Value::list(&[v]));
                }
                None => return error::wrong_type(SUBR, 3, v),
            }
        }
        return Ok(if tag == sym!("u8") { crate::bytevector::make_u8vector(bytes) } else { crate::bytevector::make(bytes) });
    }
    crate::prims::array::list_to_typed_array(tag, shape, elts)
}

fn symbol_to_keyword(sym: Value) -> R {
    if sym.is_symbol() {
        Ok(keyword(sym))
    } else {
        error::scm_error(
            sym!("wrong-type-arg"),
            "symbol->keyword",
            "Wrong type argument in position 1 (expecting symbol): ~S",
            Value::list(&[sym]),
            Value::list(&[sym]),
        )
    }
}

fn bytestring_error<T>(message: &str, irritants: &[Value]) -> R<T> {
    error::scm_error(sym!("bytestring-error"), "", message, Value::list(irritants), Value::FALSE)
}

impl<'a> Reader<'a> {
    fn new(port: &'a Port) -> Reader<'a> {
        Reader {
            port,
            opts: compute_reader_options(port),
            neoteric: 0,
            record_positions: OPTIONS.with(|o| o.borrow()[POSITIONS].is_true()),
            filename: port.name.get(),
        }
    }

    fn enabled(&self, field: u32) -> bool {
        self.opts & (1 << field) != 0
    }

    fn set_reader_option(&mut self, field: u32, value: u32) {
        self.opts = set_option(self.opts, field, value);
        self.port.read_options.set(set_option(self.port.read_options.get(), field, value));
    }

    fn case_insensitive(&self) -> bool {
        self.enabled(BITFIELD_CASE_INSENSITIVE)
    }
    fn keyword_style(&self) -> u32 {
        READ_OPTION_MASK & (self.opts >> BITFIELD_KEYWORD_STYLE)
    }
    fn r6rs_escapes(&self) -> bool {
        self.enabled(BITFIELD_R6RS_ESCAPES)
    }
    fn square_brackets(&self) -> bool {
        self.enabled(BITFIELD_SQUARE_BRACKETS)
    }
    fn hungry_eol_escapes(&self) -> bool {
        self.enabled(BITFIELD_HUNGRY_EOL_ESCAPES)
    }
    fn curly_infix(&self) -> bool {
        self.enabled(BITFIELD_CURLY_INFIX)
    }
    fn r7rs_symbols(&self) -> bool {
        self.enabled(BITFIELD_R7RS_SYMBOLS)
    }
    fn bytestrings(&self) -> bool {
        self.enabled(BITFIELD_BYTESTRINGS)
    }

    #[inline]
    fn next(&self) -> Option<char> {
        self.port.read_char()
    }

    #[inline]
    fn peek(&self) -> Option<char> {
        self.port.peek_char()
    }

    /// `input-error`: a `read-error` whose message is prefixed with the
    /// port's file name and the current (1-based) line and column.
    fn error<T>(&self, msg: &str, args: &[Value]) -> R<T> {
        let name = if self.filename.is_false() { "#<unknown port>".to_owned() } else { printer::display_string(self.filename) };
        let text = format!("{}:{}:{}: {}", name, self.port.line.get() + 1, self.port.column.get() + 1, msg);
        error::scm_error(sym!("read-error"), "", &text, Value::list(args), Value::FALSE)
    }

    fn fold_case(&self, s: String) -> String {
        if self.case_insensitive() { s.chars().flat_map(char::to_lowercase).collect() } else { s }
    }

    fn delimiter(&self, ch: char) -> bool {
        match ch {
            '(' | ')' | ';' | '"' | ' ' | '\r' | '\x0c' | '\n' | '\t' => true,
            '[' | ']' => self.square_brackets() || self.curly_infix(),
            '{' | '}' => self.curly_infix(),
            _ => false,
        }
    }

    /// `take-until`: `first` and the following characters up to a
    /// delimiter, which is left unread.
    fn read_token(&self, first: char) -> String {
        let mut out = String::from(first);
        loop {
            self.port.read_ascii_run(Some(&mut out), |b| self.delimiter(b as char));
            let Some(ch) = self.peek() else { break };
            if self.delimiter(ch) {
                break;
            }
            self.next();
            out.push(ch);
        }
        out
    }

    fn read_mixed_case_symbol(&self, ch: char) -> Value {
        let s = self.read_token(ch);
        if self.keyword_style() == KEYWORD_STYLE_POSTFIX
            && let Some(stem) = s.strip_suffix(':')
            && !stem.is_empty()
        {
            return keyword(intern(&self.fold_case(stem.to_owned())));
        }
        intern(&self.fold_case(s))
    }

    fn read_parenthesized(&mut self, rdelim: char) -> R {
        let mut items = Vec::new();
        let mut tail = Value::NIL;
        let mut ch = self.next_non_whitespace()?;
        loop {
            let Some(c) = ch else {
                return self.error("unexpected end of input while searching for: ~A", &[Value::char(rdelim)]);
            };
            if c == rdelim {
                break;
            }
            if c == ')' || (c == ']' && (self.square_brackets() || self.curly_infix())) || (c == '}' && self.curly_infix()) {
                return self.error("mismatched close paren: ~A", &[Value::char(c)]);
            }
            let expr = self.read_expr(c)?;
            // read-expr can return `.' other than as part of a dotted
            // pair, as in #{.}#.
            if c == '.' && expr == sym!(".") {
                tail = self.read_subexpression("tail of improper list")?;
                let close = self.next_non_whitespace()?;
                if close != Some(rdelim) {
                    let close = close.map_or(Value::EOF, Value::char);
                    return self.error("missing close paren: ~A", &[close]);
                }
                break;
            }
            items.push(expr);
            ch = self.next_non_whitespace()?;
        }
        let ret = Value::list_with_tail(&items, tail);
        Ok(if rdelim == '}' { finish_curly_infix(ret) } else { ret })
    }

    fn read_r6rs_hex_escape(&self) -> R<char> {
        let ch = self.next();
        if is_hex_digit(ch).is_none() {
            return match ch {
                None => self.error("unexpected end of input in character escape sequence", &[]),
                Some(c) => self.error("invalid character in escape sequence: ~S", &[Value::char(c)]),
            };
        }
        let mut digits = String::from(ch.unwrap());
        loop {
            match self.next() {
                Some(c) if c.is_ascii_hexdigit() => digits.push(c),
                Some(';') => return integer_to_char(hex_value(&digits)?),
                None => return self.error("unexpected end of input in character escape sequence", &[]),
                Some(c) => return self.error("invalid character in escape sequence: ~S", &[Value::char(c)]),
            }
        }
    }

    fn read_fixed_hex_escape(&self, len: usize) -> R<char> {
        let mut res = 0i64;
        for _ in 0..len {
            let ch = self.next();
            match is_hex_digit(ch) {
                Some(digit) => res = res * 16 + i64::from(digit),
                None => {
                    return match ch {
                        None => self.error("unexpected end of input in character escape sequence", &[]),
                        Some(c) => self.error("invalid character in escape sequence: ~S", &[Value::char(c)]),
                    };
                }
            }
        }
        integer_to_char(Value::int(res))
    }

    fn read_string(&self, rdelim: char) -> R<String> {
        let mut out = String::new();
        let special = |b: u8| b == b'\\' || b as char == rdelim;
        loop {
            self.port.read_ascii_run(Some(&mut out), special);
            let Some(ch) = self.next() else { return self.error("unexpected end of input while reading string", &[]) };
            if ch == rdelim {
                return Ok(out);
            }
            if ch != '\\' {
                out.push(ch);
                continue;
            }
            let Some(ch) = self.next() else { return self.error("unexpected end of input while reading string", &[]) };
            if ch == '\n' {
                if self.hungry_eol_escapes() {
                    // Skip intraline whitespace before continuing.
                    while let Some(c) = self.peek() {
                        if c != '\t' && !is_space_separator(c) {
                            break;
                        }
                        self.next();
                    }
                }
                continue;
            }
            if ch == rdelim {
                out.push(rdelim);
                continue;
            }
            out.push(match ch {
                // "\(" is accepted for use at the beginning of lines in
                // multiline strings, to avoid confusing Emacs Lisp modes.
                '|' | '\\' | '(' => ch,
                '0' => '\0',
                'f' => '\x0c',
                'n' => '\n',
                'r' => '\r',
                't' => '\t',
                'a' => '\x07',
                'v' => '\x0b',
                'b' => '\x08',
                'x' => {
                    if self.r6rs_escapes() || rdelim == '|' {
                        self.read_r6rs_hex_escape()?
                    } else {
                        self.read_fixed_hex_escape(2)?
                    }
                }
                'u' => self.read_fixed_hex_escape(4)?,
                'U' => self.read_fixed_hex_escape(6)?,
                _ => return self.error("invalid character in escape sequence: ~S", &[Value::char(ch)]),
            });
        }
    }

    fn read_character(&self) -> R {
        let Some(ch) = self.next() else { return self.error("unexpected end of input after #\\", &[]) };
        if self.delimiter(ch) {
            return Ok(Value::char(ch));
        }
        let tok = self.read_token(ch);
        let mut chars = tok.chars();
        chars.next();
        let len = 1 + chars.clone().count();
        if len == 1 {
            return Ok(Value::char(ch));
        }
        // Dotted circles may be used to keep combining characters from
        // combining with the backslash in #\charname.
        if len == 2 && chars.next() == Some('\u{25cc}') {
            return Ok(Value::char(ch));
        }
        // A codepoint in octal.
        if ('0'..='7').contains(&ch)
            && let Some(n) = string_to_number(&tok, 8)?
        {
            return Ok(Value::char(integer_to_char(n)?));
        }
        // A codepoint in hexadecimal.
        if ch == 'x'
            && let Some(n) = string_to_number(&tok[1..], 16)?
        {
            return Ok(Value::char(integer_to_char(n)?));
        }
        let named = |names: &[(&str, char)]| names.iter().find(|(name, _)| tok.eq_ignore_ascii_case(name)).map(|(_, c)| *c);
        match named(&CHAR_NAMES).or_else(|| named(&ALT_CHAR_NAMES)) {
            Some(c) => Ok(Value::char(c)),
            None => self.error("unknown character name ~a", &[Value::str(&tok)]),
        }
    }

    fn read_vector(&mut self) -> R {
        let elts = map_strip_annotation(self.read_parenthesized(')')?)?;
        Ok(Value::vector(elts.list_to_vec().unwrap_or_default()))
    }

    fn read_srfi_4_vector_or_bytestring(&mut self) -> R {
        if !self.bytestrings() || self.peek() != Some('8') {
            return self.read_array(Some('u'));
        }
        self.next();
        if self.peek() == Some('"') {
            self.read_bytestring_content()
        } else {
            self.port.unread_char('8');
            self.read_array(Some('u'))
        }
    }

    /// Consumes `tail` (case-insensitively) if it follows completely, and
    /// nothing otherwise.
    fn maybe_read_boolean_tail(&self, tail: &str) {
        let mut consumed = Vec::new();
        for expected in tail.chars() {
            match self.peek() {
                Some(ch) if ch.to_lowercase().eq(std::iter::once(expected)) => {
                    self.next();
                    consumed.push(ch);
                }
                _ => {
                    for &ch in consumed.iter().rev() {
                        self.port.unread_char(ch);
                    }
                    return;
                }
            }
        }
    }

    fn read_false_or_srfi_4_vector(&mut self) -> R {
        if matches!(self.peek(), Some('3' | '6')) {
            return self.read_array(Some('f'));
        }
        self.maybe_read_boolean_tail("alse");
        Ok(Value::FALSE)
    }

    /// SRFI 207 bytestrings, `#u8"..."`.
    fn read_bytestring_content(&self) -> R {
        let port = self.port;
        match port.read_char() {
            None => return bytestring_error("end of input instead of bytestring opening #\\\"", &[]),
            Some('"') => {}
            Some(ch) => return bytestring_error("expected bytestring opening #\\\"", &[Value::char(ch)]),
        }
        let mut out: Vec<u8> = Vec::new();
        let intraline = |ch: char| ch.is_whitespace() && ch != '\n';
        let skip_intraline = || {
            while port.peek_char().is_some_and(intraline) {
                port.read_char();
            }
        };
        loop {
            let Some(ch) = port.read_char() else { return bytestring_error("unexpected end of input while reading bytestring", &[]) };
            match ch {
                '"' => return Ok(crate::bytevector::make(out)),
                '\\' => {
                    let Some(ch) = port.read_char() else {
                        return bytestring_error("unexpected end of input within escape sequence", &[]);
                    };
                    match ch {
                        'a' => out.push(7),
                        'b' => out.push(8),
                        't' => out.push(9),
                        'n' => out.push(10),
                        'r' => out.push(13),
                        '"' => out.push(34),
                        '\\' => out.push(92),
                        '|' => out.push(124),
                        'x' => {
                            // Leave one zero before a ; to handle \x0;
                            while port.peek_char() == Some('0') {
                                port.read_char();
                                if port.peek_char() == Some(';') {
                                    port.unread_char('0');
                                    break;
                                }
                            }
                            let read_hex = |which: &str| -> R<Option<u8>> {
                                let Some(h) = port.read_char() else {
                                    return bytestring_error(&format!("end of input at {which:?} bytestring hex escape char"), &[]);
                                };
                                if h == ';' {
                                    return Ok(None);
                                }
                                match h.to_digit(16) {
                                    Some(d) => Ok(Some(d as u8)),
                                    None => {
                                        bytestring_error(&format!("non-hex {which} character in bytestring hex escape"), &[Value::char(h)])
                                    }
                                }
                            };
                            let h1 = read_hex("first")?;
                            let h2 = read_hex("second")?;
                            match (h1, h2) {
                                (Some(h1), None) => out.push(h1),
                                (Some(h1), Some(h2)) => {
                                    let term = port.read_char();
                                    if term != Some(';') {
                                        return bytestring_error(
                                            "not bytestring hex escape semicolon",
                                            &[term.map_or(Value::EOF, Value::char)],
                                        );
                                    }
                                    out.push(h1 * 16 + h2);
                                }
                                (None, _) => {
                                    return bytestring_error("non-hex first character in bytestring hex escape", &[Value::char(';')]);
                                }
                            }
                        }
                        // A newline surrounded by optional intraline blanks.
                        '\n' => skip_intraline(),
                        ch if ch.is_whitespace() => {
                            skip_intraline();
                            if port.read_char() != Some('\n') {
                                return bytestring_error("expected newline after backslash and optional spaces", &[Value::char(ch)]);
                            }
                            skip_intraline();
                        }
                        ch => return bytestring_error("unexpected character after bytesstring backslash", &[Value::char(ch)]),
                    }
                }
                ch => {
                    let i = ch as u32;
                    if !(20..=127).contains(&i) {
                        return bytestring_error("bytestring char not in valid ASCII range", &[Value::char(ch)]);
                    }
                    out.push(i as u8);
                }
            }
        }
    }

    fn read_bytevector(&mut self) -> R {
        for expected in ['u', '8', '('] {
            if self.next() != Some(expected) {
                return self.error("invalid bytevector prefix", &[Value::char(expected)]);
            }
        }
        let elts = map_strip_annotation(self.read_parenthesized(')')?)?;
        list_to_typed_array(sym!("vu8"), Value::int(1), elts)
    }

    fn read_bitvector(&self) -> R {
        let mut bits = Vec::new();
        loop {
            match self.peek() {
                Some('0') => bits.push(Value::FALSE),
                Some('1') => bits.push(Value::TRUE),
                _ => break,
            }
            self.next();
        }
        crate::prims::array::list_to_typed_array(sym!("b"), Value::int(1), Value::list(&bits))
    }

    /// Historically, Guile hasn't required a delimiter after #f / #t.
    fn read_boolean(&self, ch: char) -> Value {
        if ch == 't' || ch == 'T' {
            self.maybe_read_boolean_tail("rue");
            Value::TRUE
        } else {
            self.maybe_read_boolean_tail("alse");
            Value::FALSE
        }
    }

    fn read_keyword(&mut self) -> R {
        let expr = self.read_subexpression("keyword")?;
        if !expr.is_symbol() {
            return self.error("keyword prefix #: not followed by a symbol: ~a", &[expr]);
        }
        Ok(keyword(expr))
    }

    /// `read-decimal-integer`: an optionally negative decimal integer
    /// starting with `ch`, or `alt` without digits; returns the character
    /// after it (consumed) and the value.
    fn read_decimal_integer(&self, ch: Option<char>, alt: i64) -> (Option<char>, i64) {
        let (sign, mut ch) = if ch == Some('-') { (-1, self.next()) } else { (1, ch) };
        let mut res: Option<i64> = None;
        while let Some(digit) = ch.filter(char::is_ascii_digit).map(|c| i64::from(c as u8 - b'0')) {
            res = Some(res.map_or(digit, |r| r.saturating_mul(10).saturating_add(digit)));
            ch = self.next();
        }
        (ch, res.map_or(alt, |r| r * sign))
    }

    fn read_array(&mut self, ch: Option<char>) -> R {
        // read-rank
        let (ch, rank) = self.read_decimal_integer(ch, 1);
        if rank < 0 {
            return self.error("array rank must be non-negative", &[]);
        }
        if ch.is_none() {
            return self.error("unexpected end of input while reading array", &[]);
        }
        // read-tag
        let mut ch = ch;
        let mut chars = String::new();
        let tag = loop {
            match ch {
                None => return self.error("unexpected end of input while reading array", &[]),
                Some('(' | '@' | ':') => break if chars.is_empty() { Value::TRUE } else { intern(&chars) },
                Some(c) => {
                    chars.push(c);
                    ch = self.next();
                }
            }
        };
        // read-shape
        let mut dims = Vec::new();
        while matches!(ch, Some('@' | ':')) {
            // read-dimension
            let (c, lbnd) = if ch == Some('@') { self.read_decimal_integer(self.next(), 0) } else { (ch, 0) };
            let (c, len) = if c == Some(':') {
                let (c, len) = self.read_decimal_integer(self.next(), 0);
                (c, Some(len))
            } else {
                (c, None)
            };
            if len.is_some_and(|len| len < 0) {
                return self.error("array length must be non-negative", &[]);
            }
            if c.is_none() {
                return self.error("unexpected end of input while reading array", &[]);
            }
            dims.push(match len {
                Some(len) => Value::list(&[Value::int(lbnd), Value::int(lbnd + (len - 1))]),
                None => Value::int(lbnd),
            });
            ch = c;
        }
        let shape = if dims.is_empty() { Value::int(rank) } else { Value::list(&dims) };
        // read-elements
        if ch != Some('(') {
            return self.error("missing '(' in vector or array literal", &[]);
        }
        let mut elts = map_strip_annotation(self.read_parenthesized(')')?)?;
        if rank == 0 {
            // The special print syntax of rank zero arrays.
            if elts.is_nil() {
                return self.error("too few elements in array literal, need 1", &[]);
            }
            if !elts.cdr()?.is_nil() {
                return self.error("too many elements in array literal, need 1", &[]);
            }
            elts = elts.car()?;
        }
        if !dims.is_empty() && dims.len() as i64 != rank {
            return self.error("the number of shape specifications must match the array rank", &[]);
        }
        list_to_typed_array(tag, shape, elts)
    }

    fn read_number_and_radix(&self, ch: char) -> R {
        let tok = format!("#{}", self.read_token(ch));
        match string_to_number(&tok, 10)? {
            Some(n) => Ok(n),
            None => self.error("unknown # object: ~S", &[Value::str(&tok)]),
        }
    }

    fn read_extended_symbol(&self) -> R {
        let next_not_eof = || match self.next() {
            Some(ch) => Ok(ch),
            None => self.error("end of input while reading symbol", &[]),
        };
        let mut out = String::new();
        let mut saw_brace = false;
        let mut ch = next_not_eof()?;
        loop {
            if saw_brace {
                if ch == '#' {
                    break;
                }
                // Don't eat CH, see <https://debbugs.gnu.org/49623>.
                out.push('}');
                saw_brace = false;
                continue;
            }
            match ch {
                '}' => saw_brace = true,
                // print.c writes R6RS hex escapes for "non-standard"
                // characters; other backslashes are ignored.
                '\\' => {
                    let c = next_not_eof()?;
                    out.push(if c == 'x' { self.read_r6rs_hex_escape()? } else { c });
                }
                _ => out.push(ch),
            }
            ch = next_not_eof()?;
        }
        Ok(intern(&out))
    }

    /// Have already read "#n"; now read "il".
    fn read_nil(&self) -> R {
        let id = self.read_mixed_case_symbol('n');
        if id != sym!("nil") {
            return self.error("unexpected input while reading #nil: ~a", &[id]);
        }
        Ok(Value::FALSE)
    }

    fn read_sharp(&mut self) -> R {
        let Some(ch) = self.next() else { return self.error("unexpected end of input after #", &[]) };
        if let Some(proc) = read_hash_procedure(ch) {
            return crate::eval::apply(proc, &[Value::char(ch), self.port.this.get()]);
        }
        match ch {
            '\\' => self.read_character(),
            '(' => self.read_vector(),
            'u' => self.read_srfi_4_vector_or_bytestring(),
            's' | 'c' => self.read_array(Some(ch)),
            'f' => self.read_false_or_srfi_4_vector(),
            'v' => self.read_bytevector(),
            '*' => self.read_bitvector(),
            't' | 'T' | 'F' => Ok(self.read_boolean(ch)),
            ':' => self.read_keyword(),
            '0'..='9' | '@' => self.read_array(Some(ch)),
            'i' | 'e' | 'b' | 'B' | 'o' | 'O' | 'd' | 'D' | 'x' | 'X' | 'I' | 'E' => self.read_number_and_radix(ch),
            '{' => self.read_extended_symbol(),
            '\'' => self.wrap(sym!("syntax"), "syntax expression"),
            '`' => self.wrap(sym!("quasisyntax"), "quasisyntax expression"),
            ',' => {
                if self.peek() == Some('@') {
                    self.next();
                    self.wrap(sym!("unsyntax-splicing"), "unsyntax-splicing expression")
                } else {
                    self.wrap(sym!("unsyntax"), "unsyntax expression")
                }
            }
            'n' => self.read_nil(),
            _ => self.error("Unknown # object: ~S", &[Value::str(&format!("#{ch}"))]),
        }
    }

    /// `(list name (read-subexpression what))`.
    fn wrap(&mut self, name: Value, what: &str) -> R {
        let datum = self.read_subexpression(what)?;
        Ok(Value::list(&[name, datum]))
    }

    fn read_number(&self, ch: char) -> R {
        let s = self.read_token(ch);
        Ok(match string_to_number(&s, 10)? {
            Some(n) => n,
            None => intern(&self.fold_case(s)),
        })
    }

    fn read_expr_star(&mut self, ch: char) -> R {
        match ch {
            '{' => {
                if self.curly_infix() {
                    self.neoteric += 1;
                    let expr = self.read_parenthesized('}')?;
                    self.neoteric -= 1;
                    Ok(expr)
                } else {
                    Ok(self.read_mixed_case_symbol(ch))
                }
            }
            '[' => {
                if self.square_brackets() {
                    self.read_parenthesized(']')
                } else if self.curly_infix() {
                    // Kawa's convention: [...] => ($bracket-list$ ...)
                    Ok(Value::cons(sym!("$bracket-list$"), self.read_parenthesized(']')?))
                } else {
                    Ok(self.read_mixed_case_symbol(ch))
                }
            }
            '(' => self.read_parenthesized(')'),
            '"' => Ok(Value::string(self.read_string(ch)?)),
            '|' => {
                if self.r7rs_symbols() {
                    Ok(intern(&self.read_string(ch)?))
                } else {
                    Ok(self.read_mixed_case_symbol(ch))
                }
            }
            '\'' => self.wrap(sym!("quote"), "quoted expression"),
            '`' => self.wrap(sym!("quasiquote"), "quasiquoted expression"),
            ',' => {
                if self.peek() == Some('@') {
                    self.next();
                    self.wrap(sym!("unquote-splicing"), "subexpression of ,@")
                } else {
                    self.wrap(sym!("unquote"), "unquoted expression")
                }
            }
            '#' => self.read_sharp(),
            ')' => self.error("unexpected \")\"", &[]),
            '}' => {
                if self.curly_infix() {
                    self.error("unexpected \"}\"", &[])
                } else {
                    Ok(self.read_mixed_case_symbol(ch))
                }
            }
            ']' => {
                if self.square_brackets() {
                    self.error("unexpected \"]\"", &[])
                } else {
                    Ok(self.read_mixed_case_symbol(ch))
                }
            }
            ':' => {
                if self.keyword_style() == KEYWORD_STYLE_PREFIX {
                    let sym = self.read_subexpression(":keyword")?;
                    symbol_to_keyword(sym)
                } else {
                    Ok(self.read_mixed_case_symbol(ch))
                }
            }
            '0'..='9' | '+' | '-' | '.' => self.read_number(ch),
            _ => Ok(self.read_mixed_case_symbol(ch)),
        }
    }

    /// A neoteric expression: `f(x)`, `f[x]` or `f{x}` within curly infix.
    fn read_neoteric(&mut self, ch: char) -> R {
        let mut expr = self.read_expr_star(ch)?;
        loop {
            match self.peek() {
                Some('(') => {
                    self.next();
                    expr = Value::cons(expr, self.read_parenthesized(')')?);
                }
                Some('[') => {
                    self.next();
                    expr = Value::cons(sym!("$bracket-apply$"), Value::cons(expr, self.read_parenthesized(']')?));
                }
                Some('{') => {
                    self.next();
                    let args = self.read_parenthesized('}')?;
                    expr = if args.is_nil() { Value::list(&[expr]) } else { Value::list(&[expr, args]) };
                }
                _ => return Ok(expr),
            }
        }
    }

    fn read_expr(&mut self, ch: char) -> R {
        let (line, column) = (self.port.line.get(), self.port.column.get());
        let datum = if self.neoteric == 0 { self.read_expr_star(ch)? } else { self.read_neoteric(ch)? };
        // The column is captured after one character of lookahead.
        if self.record_positions && line >= 0 && column >= 1 {
            set_source_location(datum, SourceLoc { file: self.filename, line, column: column - 1 });
        }
        Ok(datum)
    }

    fn read_directive(&self) -> Option<String> {
        let directive_char = |ch: char| ch == '-' || charset::is_letter(ch) || charset::is_digit(ch);
        let ch = self.peek().filter(|&c| directive_char(c))?;
        self.next();
        let mut out = String::from(ch);
        while let Some(c) = self.peek().filter(|&c| directive_char(c)) {
            self.next();
            out.push(c);
        }
        Some(out)
    }

    fn skip_scsh_comment(&self) -> R<Option<char>> {
        let mut ch = self.next();
        loop {
            match ch {
                None => return self.error("unterminated `#! ... !#' comment", &[]),
                Some('!') => {
                    let c = self.next();
                    if c == Some('#') {
                        return Ok(self.next());
                    }
                    ch = c;
                }
                Some(_) => ch = self.next(),
            }
        }
    }

    /// After `#!`: a reader directive or a SCSH block comment terminated by
    /// `!#`.  Returns the next character.
    fn process_shebang(&mut self) -> R<Option<char>> {
        match self.read_directive().as_deref() {
            Some("r6rs") => {
                self.set_reader_option(BITFIELD_CASE_INSENSITIVE, 0);
                self.set_reader_option(BITFIELD_R6RS_ESCAPES, 1);
                self.set_reader_option(BITFIELD_SQUARE_BRACKETS, 1);
                self.set_reader_option(BITFIELD_KEYWORD_STYLE, KEYWORD_STYLE_HASH_PREFIX);
                self.set_reader_option(BITFIELD_HUNGRY_EOL_ESCAPES, 1);
                Ok(self.next())
            }
            Some("fold-case") => {
                self.set_reader_option(BITFIELD_CASE_INSENSITIVE, 1);
                Ok(self.next())
            }
            Some("no-fold-case") => {
                self.set_reader_option(BITFIELD_CASE_INSENSITIVE, 0);
                Ok(self.next())
            }
            Some("curly-infix") => {
                self.set_reader_option(BITFIELD_CURLY_INFIX, 1);
                Ok(self.next())
            }
            Some("curly-infix-and-bracket-lists") => {
                self.set_reader_option(BITFIELD_CURLY_INFIX, 1);
                self.set_reader_option(BITFIELD_SQUARE_BRACKETS, 0);
                Ok(self.next())
            }
            _ => self.skip_scsh_comment(),
        }
    }

    fn skip_eol_comment(&self) -> Option<char> {
        loop {
            self.port.read_ascii_run(None, |_| false);
            match self.next() {
                None => return None,
                Some('\n') => return self.next(),
                Some(_) => {}
            }
        }
    }

    /// SRFI-30/R6RS block comments, which nest; `#|` has been read.
    fn skip_r6rs_block_comment(&self) -> R<()> {
        let mut depth = 1;
        loop {
            let Some(ch) = self.next() else { return self.error("unterminated `#| ... |#' comment", &[]) };
            if ch == '|' && self.peek() == Some('#') {
                self.next();
                depth -= 1;
                if depth == 0 {
                    return Ok(());
                }
            } else if ch == '#' && self.peek() == Some('|') {
                self.next();
                depth += 1;
            }
        }
    }

    fn read_subexpression(&mut self, what: &str) -> R {
        match self.next_non_whitespace()? {
            None => self.error(&format!("unexpected end of input while reading {what}"), &[]),
            Some(ch) => self.read_expr(ch),
        }
    }

    /// Skips whitespace, comments and directives; returns the first
    /// character of the next datum (consumed), or `None` at end of input.
    fn next_non_whitespace(&mut self) -> R<Option<char>> {
        let mut ch = self.next();
        loop {
            match ch {
                Some(';') => ch = self.skip_eol_comment(),
                Some('#') => match self.peek() {
                    Some('!') => {
                        self.next();
                        ch = self.process_shebang()?;
                    }
                    Some(';') => {
                        self.next();
                        self.read_subexpression("#; comment")?;
                        ch = self.next();
                    }
                    Some('|') if read_hash_procedure('|').is_none() => {
                        self.next();
                        self.skip_r6rs_block_comment()?;
                        ch = self.next();
                    }
                    _ => return Ok(ch),
                },
                Some(' ' | '\r' | '\x0c' | '\n' | '\t') => {
                    self.port.read_ascii_run(None, |b| b != b' ');
                    ch = self.next();
                }
                _ => return Ok(ch),
            }
        }
    }
}

/// `extract-infix-list`: `(x op y op z ...)` with the same `op` throughout
/// becomes `(op x y z ...)`.
fn extract_infix_list(ls: Value) -> Option<Value> {
    let x = ls.as_pair()?.car();
    let ls = ls.as_pair()?.cdr();
    let op = ls.as_pair()?.car();
    let ls = ls.as_pair()?.cdr();
    if let Some(p) = ls.as_pair()
        && p.cdr().is_nil()
    {
        return Some(Value::cons(op, Value::cons(x, ls)));
    }
    let tail = extract_infix_list(ls)?;
    let tail = tail.as_pair()?;
    if equal(op, tail.car()) { Some(Value::cons(op, Value::cons(x, tail.cdr()))) } else { None }
}

/// `finish-curly-infix`: the syntactic transformations on `{...}` lists.
fn finish_curly_infix(ret: Value) -> Value {
    let Some(p) = ret.as_pair() else { return ret }; // {} => (); {.x} => x
    if p.cdr().is_nil() {
        return p.car(); // {x} => x
    }
    if p.cdr().as_pair().is_some_and(|q| q.cdr().is_nil()) {
        return ret; // {x y} => (x y)
    }
    match extract_infix_list(ret) {
        Some(v) => v,                            // {x + y + ... + z} => (+ x y ... z)
        None => Value::cons(sym!("$nfx$"), ret), // {x y . z} => ($nfx$ x y . z)
    }
}
