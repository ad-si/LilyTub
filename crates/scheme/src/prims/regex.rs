//! POSIX regular expressions (`(ice-9 regex)`), built on the `regex` crate.
//!
//! Patterns are written in POSIX extended or basic syntax, including the GNU
//! extensions accepted by the regex library Guile uses (`\w`, `\s`, `\b`,
//! `\<`, `\>`, ...), and are translated to the syntax of the `regex` crate.
//!
//! The engines differ in one respect that translation cannot hide: POSIX
//! asks for the longest of the leftmost matches, whereas the `regex` crate
//! prefers earlier alternatives and greedy repetitions.  Most patterns have
//! only one way to match and are unaffected.  For an alternation of plain
//! strings at the end of a pattern, such as `in|int|integer`, the longest
//! alternative is tried first so that both agree; other ambiguous patterns,
//! such as `[0-9]+|[0-9]+\.[0-9]+`, may match a shorter text than in Guile.
//! Back-references (`\1`) are not available and are rejected when a pattern
//! is compiled.

use std::cell::{OnceCell, RefCell};
use std::rc::Rc;

use regex::{CaptureLocations, Regex};
use rustc_hash::FxHashMap;
use smallvec::SmallVec;

use crate::error::{self, R};
use crate::eval::apply;
use crate::port::{Port, as_port};
use crate::prims::opt_arg;
use crate::prims::string::{char_len, nth_offset};
use crate::printer::display_string;
use crate::value::{Object, SString, Text, Value, Vector};
use crate::{number, prim, sym};

// Flag values of the regex library Guile is built with.
const EXTENDED: i64 = 1;
const ICASE: i64 = 2;
const NEWLINE: i64 = 4;
const BASIC: i64 = 0;
const NOTBOL: i64 = 1;
const NOTEOL: i64 = 2;

/// POSIX's `RE_DUP_MAX`.
const MAX_REPEAT: u32 = 0x7fff;
/// Number of patterns `string-match` and friends keep compiled.
const CACHE_SIZE: usize = 256;

// ---- translation ------------------------------------------------------------

type Syntax<T = ()> = Result<T, &'static str>;

const UNMATCHED_BRACKET: &str = "Unmatched [, [^, [:, [., or [=";
const UNMATCHED_PAREN: &str = "Unmatched ( or \\(";
const NO_OPERAND: &str = "Invalid preceding regular expression";
const BAD_INTERVAL: &str = "Invalid content of \\{\\}";

/// Alternatives consisting of plain strings, as `(start, end, length)` in the
/// output, that are to be tried longest first.
type Reordering = Vec<(usize, usize, usize)>;

/// A parenthesised group, or the whole pattern, while it is being translated.
struct Group {
    /// Offset of the opening parenthesis in the output.
    open: usize,
    /// Start of the current alternative in the output.
    alternative: usize,
    /// Number of characters of the current alternative if it is a plain string.
    literal: Option<usize>,
    /// Output range and literal length of each finished alternative.
    alternatives: Vec<(usize, usize, Option<usize>)>,
    /// Reorderings of groups that so far end the current alternative.
    pending: Vec<Reordering>,
    /// Reorderings of groups that end one of the finished alternatives.
    tails: Vec<Reordering>,
}

impl Group {
    fn new(open: usize, alternative: usize) -> Group {
        Group { open, alternative, literal: Some(0), alternatives: Vec::new(), pending: Vec::new(), tails: Vec::new() }
    }

    /// Notes that the current alternative continues with something that is
    /// not a plain character.
    fn extend(&mut self) {
        self.literal = None;
        self.pending.clear();
    }
}

struct Translator {
    source: Vec<char>,
    pos: usize,
    out: String,
    extended: bool,
    newline: bool,
    /// Translating for `regexp/noteol`: `$` must not match at the end of the text.
    noteol: bool,
    /// Offset in the output of the expression a repetition operator would apply to.
    operand: Option<usize>,
    /// Whether that expression already carries a repetition operator.
    repeated: bool,
    groups: Vec<Group>,
    uses_bol: bool,
    uses_eol: bool,
    /// Whether the pattern looks at the text before a match (`\b`, `\<`, ...).
    looks_behind: bool,
}

/// Characters with a special meaning in the `regex` crate's syntax.
fn is_meta(c: char) -> bool {
    matches!(c, '\\' | '.' | '+' | '*' | '?' | '(' | ')' | '|' | '[' | ']' | '{' | '}' | '^' | '$' | '#' | '&' | '-' | '~')
}

fn push_class_char(out: &mut String, c: char) {
    if matches!(c, '\\' | '[' | ']' | '^' | '-' | '&' | '~') {
        out.push('\\');
    }
    out.push(c);
}

/// Translation of a POSIX character class name for use inside brackets.
/// The classes cover Unicode, as they do in Guile under a UTF-8 locale.
fn posix_class(name: &str) -> Option<&'static str> {
    Some(match name {
        "alpha" => r"\p{Alphabetic}",
        "digit" => "0-9",
        "alnum" => r"\p{Alphabetic}\p{Nd}",
        "upper" => r"\p{Uppercase}",
        "lower" => r"\p{Lowercase}",
        "space" => r"\s",
        "blank" => r"\t\p{Zs}",
        "punct" => r"\p{P}\p{S}",
        "cntrl" => r"\p{Cc}",
        "xdigit" => "0-9A-Fa-f",
        "graph" => r"[^\p{Z}\p{C}]",
        "print" => r"[^\p{Zl}\p{Zp}\p{C}]",
        _ => return None,
    })
}

impl Translator {
    fn peek(&self) -> Option<char> {
        self.source.get(self.pos).copied()
    }

    fn next(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.pos += 1;
        Some(c)
    }

    fn eat(&mut self, c: char) -> bool {
        let found = self.peek() == Some(c);
        if found {
            self.pos += 1;
        }
        found
    }

    fn group(&mut self) -> &mut Group {
        self.groups.last_mut().expect("pattern group")
    }

    /// Emits an expression that a repetition operator may follow.
    fn operand(&mut self, text: &str) {
        self.operand = Some(self.out.len());
        self.repeated = false;
        self.out.push_str(text);
        self.group().extend();
    }

    /// Emits an anchor or other assertion, which cannot be repeated.  As it
    /// matches no text, a group before it still ends the alternative.
    fn assertion(&mut self, text: &str) {
        self.operand = None;
        self.out.push_str(text);
        self.group().literal = None;
    }

    fn literal(&mut self, c: char) {
        self.operand = Some(self.out.len());
        self.repeated = false;
        if is_meta(c) {
            self.out.push('\\');
        }
        self.out.push(c);
        let group = self.group();
        group.pending.clear();
        if let Some(n) = &mut group.literal {
            *n += 1;
        }
    }

    fn repeat(&mut self, operator: &str) -> Syntax {
        let Some(operand) = self.operand else { return Err(NO_OPERAND) };
        if self.repeated {
            // `a*?` repeats `a*`; the `regex` crate would read a lazy `*?`.
            if !self.extended {
                return Err(NO_OPERAND);
            }
            const WRAPPER: &str = "(?:";
            self.out.insert_str(operand, WRAPPER);
            self.out.push(')');
            for (start, end, _) in self.group().pending.iter_mut().flatten().filter(|a| a.0 >= operand) {
                *start += WRAPPER.len();
                *end += WRAPPER.len();
            }
        }
        self.out.push_str(operator);
        self.repeated = true;
        self.group().literal = None;
        Ok(())
    }

    /// `{m}`, `{m,}`, `{m,n}` or `{,n}`; the opening brace has been read.
    fn interval(&mut self) -> Syntax {
        let min = self.number()?;
        let comma = self.eat(',');
        let max = if comma { self.number()? } else { min };
        let closed = if self.extended { self.eat('}') } else { self.eat('\\') && self.eat('}') };
        if !closed {
            return Err(if self.peek().is_none() { "Unmatched \\{" } else { BAD_INTERVAL });
        }
        let operator = match (min, comma, max) {
            (Some(min), false, _) => format!("{{{min}}}"),
            (min, true, None) => format!("{{{},}}", min.unwrap_or(0)),
            (min, true, Some(max)) if min.unwrap_or(0) <= max => format!("{{{},{max}}}", min.unwrap_or(0)),
            _ => return Err(BAD_INTERVAL),
        };
        self.repeat(&operator)
    }

    fn number(&mut self) -> Syntax<Option<u32>> {
        let mut value = None;
        while let Some(digit) = self.peek().and_then(|c| c.to_digit(10)) {
            self.pos += 1;
            let n = value.unwrap_or(0) * 10 + digit;
            if n > MAX_REPEAT {
                return Err("Regular expression too big");
            }
            value = Some(n);
        }
        Ok(value)
    }

    fn open(&mut self) {
        self.group().extend();
        let open = self.out.len();
        self.out.push('(');
        self.operand = None;
        self.groups.push(Group::new(open, open + 1));
    }

    fn alternate(&mut self) {
        self.finish_alternative();
        self.out.push('|');
        self.operand = None;
        let start = self.out.len();
        let group = self.group();
        group.alternative = start;
        group.literal = Some(0);
    }

    fn finish_alternative(&mut self) {
        let end = self.out.len();
        let group = self.group();
        group.alternatives.push((group.alternative, end, group.literal));
        let pending = std::mem::take(&mut group.pending);
        group.tails.extend(pending);
    }

    /// Ends the innermost group and returns the reorderings wanted at its end.
    ///
    /// POSIX wants the longest match, the `regex` crate takes the first
    /// alternative that matches.  When the alternatives are plain strings,
    /// trying longer ones first reconciles the two, provided nothing follows
    /// the group: what follows could make a shorter alternative the right
    /// choice.  So the reordering is only noted here and carried outwards
    /// for as long as the group ends the alternative it is part of.
    fn finish_group(&mut self) -> (Group, Vec<Reordering>) {
        self.finish_alternative();
        let mut group = self.groups.pop().expect("pattern group");
        let mut tails = std::mem::take(&mut group.tails);
        let literals: Option<Reordering> = group.alternatives.iter().map(|&(start, end, length)| Some((start, end, length?))).collect();
        if let Some(literals) = literals.filter(|l| !l.is_sorted_by(|a, b| a.2 >= b.2)) {
            tails.push(literals);
        }
        (group, tails)
    }

    fn reorder(&mut self, alternatives: &Reordering) {
        let mut sorted = alternatives.clone();
        sorted.sort_by_key(|&(_, _, length)| std::cmp::Reverse(length));
        let texts: Vec<&str> = sorted.iter().map(|&(start, end, _)| &self.out[start..end]).collect();
        let reordered = texts.join("|");
        let (first, last) = (alternatives[0].0, alternatives[alternatives.len() - 1].1);
        self.out.replace_range(first..last, &reordered);
    }

    fn close(&mut self) -> Syntax {
        if self.groups.len() == 1 {
            return Err(UNMATCHED_PAREN);
        }
        let (group, tails) = self.finish_group();
        self.out.push(')');
        self.operand = Some(group.open);
        self.repeated = false;
        self.group().pending = tails;
        Ok(())
    }

    /// The name inside `[:name:]`, `[.name.]` or `[=name=]`; the opening
    /// bracket and delimiter have been read.
    fn bracket_name(&mut self, delimiter: char) -> Syntax<String> {
        let start = self.pos;
        while self.pos + 1 < self.source.len() {
            if self.source[self.pos] == delimiter && self.source[self.pos + 1] == ']' {
                let name = self.source[start..self.pos].iter().collect();
                self.pos += 2;
                return Ok(name);
            }
            self.pos += 1;
        }
        Err(UNMATCHED_BRACKET)
    }

    /// A collating element, which must be a single character here.
    fn collating_element(&mut self, delimiter: char) -> Syntax<char> {
        let name = self.bracket_name(delimiter)?;
        let mut chars = name.chars();
        match (chars.next(), chars.next()) {
            (Some(c), None) => Ok(c),
            _ => Err("Invalid collation character"),
        }
    }

    /// A bracket expression; the opening bracket has been read.
    fn bracket(&mut self) -> Syntax {
        let mut class = String::from("[");
        let negated = self.eat('^');
        if negated {
            class.push('^');
        }
        let mut first = true;
        loop {
            let c = self.next().ok_or(UNMATCHED_BRACKET)?;
            if c == ']' && !first {
                break;
            }
            let low = match (c, self.peek()) {
                ('[', Some(':')) => {
                    self.pos += 1;
                    let name = self.bracket_name(':')?;
                    class.push_str(posix_class(&name).ok_or("Invalid character class name")?);
                    first = false;
                    continue;
                }
                ('[', Some(delimiter @ ('.' | '='))) => {
                    self.pos += 1;
                    self.collating_element(delimiter)?
                }
                // A hyphen can only stand for itself at either end.
                ('-', Some(next)) if !first && next != ']' => return Err("Invalid range end"),
                _ => c,
            };
            first = false;
            push_class_char(&mut class, low);
            if self.peek() == Some('-') && self.source.get(self.pos + 1).is_some_and(|c| *c != ']') {
                self.pos += 1;
                let high = match (self.next().ok_or(UNMATCHED_BRACKET)?, self.peek()) {
                    ('[', Some('.')) => {
                        self.pos += 1;
                        self.collating_element('.')?
                    }
                    (c, _) => c,
                };
                if high < low {
                    return Err("Invalid range end");
                }
                class.push('-');
                push_class_char(&mut class, high);
            }
        }
        if negated && self.newline {
            class.push_str(if self.noteol { "\\n\\x00" } else { "\\n" });
        }
        class.push(']');
        self.operand(&class);
        Ok(())
    }

    fn escape(&mut self) -> Syntax {
        let c = self.next().ok_or("Trailing backslash")?;
        match c {
            'w' | 'W' | 's' | 'S' => self.operand(&format!("\\{c}")),
            'b' | 'B' => {
                self.looks_behind = true;
                self.assertion(&format!("\\{c}"));
            }
            '<' | '>' => {
                self.looks_behind = true;
                self.assertion(if c == '<' { r"\b{start}" } else { r"\b{end}" });
            }
            '`' => {
                self.looks_behind = true;
                self.assertion(r"\A");
            }
            '\'' => self.assertion(r"\z"),
            '1'..='9' => return Err("Back references are not supported"),
            '(' if !self.extended => self.open(),
            ')' if !self.extended => self.close()?,
            '|' if !self.extended => self.alternate(),
            '{' if !self.extended => self.interval()?,
            '+' | '?' if !self.extended => self.repeat(if c == '+' { "+" } else { "?" })?,
            _ => self.literal(c),
        }
        Ok(())
    }

    /// In basic syntax `^` is an anchor only at the start of an alternative.
    fn at_alternative_start(&self) -> bool {
        self.groups.last().is_some_and(|g| g.alternative == self.out.len())
    }

    /// In basic syntax `$` is an anchor only at the end of an alternative.
    fn at_alternative_end(&self) -> bool {
        matches!((self.peek(), self.source.get(self.pos + 1)), (None, _) | (Some('\\'), Some(')' | '|')))
    }

    fn translate(&mut self) -> Syntax {
        while let Some(c) = self.next() {
            match c {
                '\\' => self.escape()?,
                '[' => self.bracket()?,
                '.' => self.operand(match (self.newline, self.noteol) {
                    (true, true) => "[^\\n\\x00]",
                    _ => ".",
                }),
                '*' if self.extended || self.operand.is_some() => self.repeat("*")?,
                '^' if self.extended || self.at_alternative_start() => {
                    self.uses_bol = true;
                    self.assertion("^");
                }
                '$' if self.extended || self.at_alternative_end() => {
                    self.uses_eol = true;
                    // With `regexp/noteol` the end of the text is not the end
                    // of a line: nothing matches there unless newlines count,
                    // in which case the caller appends a NUL to the text.
                    self.assertion(if self.noteol && !self.newline { r"[^\s\S]" } else { "$" });
                }
                '+' | '?' if self.extended => self.repeat(if c == '+' { "+" } else { "?" })?,
                '{' if self.extended => self.interval()?,
                '|' if self.extended => self.alternate(),
                '(' if self.extended => self.open(),
                // An unmatched closing parenthesis stands for itself.
                ')' if self.extended && self.groups.len() > 1 => self.close()?,
                _ => self.literal(c),
            }
        }
        if self.groups.len() > 1 {
            return Err(UNMATCHED_PAREN);
        }
        let (_, tails) = self.finish_group();
        for alternatives in &tails {
            self.reorder(alternatives);
        }
        Ok(())
    }
}

struct Translation {
    regex: Regex,
    uses_bol: bool,
    uses_eol: bool,
    looks_behind: bool,
}

fn translate(source: &str, cflags: i64, noteol: bool) -> Syntax<Translation> {
    let newline = cflags & NEWLINE != 0;
    let mut translator = Translator {
        source: source.chars().collect(),
        pos: 0,
        out: String::with_capacity(source.len() + 8),
        extended: cflags & EXTENDED != 0,
        newline,
        noteol,
        operand: None,
        repeated: false,
        groups: Vec::new(),
        uses_bol: false,
        uses_eol: false,
        looks_behind: false,
    };
    // Without `regexp/newline` a newline is an ordinary character that `.`
    // matches; with it, `^` and `$` also match at line breaks.
    translator.out.push_str(match (newline, cflags & ICASE != 0) {
        (false, false) => "(?s)",
        (false, true) => "(?si)",
        (true, false) => "(?m)",
        (true, true) => "(?mi)",
    });
    let start = translator.out.len();
    translator.groups.push(Group::new(start, start));
    translator.translate()?;
    match Regex::new(&translator.out) {
        Ok(regex) => {
            Ok(Translation { regex, uses_bol: translator.uses_bol, uses_eol: translator.uses_eol, looks_behind: translator.looks_behind })
        }
        Err(regex::Error::CompiledTooBig(_)) => Err("Regular expression too big"),
        Err(_) => Err("Invalid regular expression"),
    }
}

// ---- compiled patterns --------------------------------------------------------

struct Compiled {
    source: String,
    cflags: i64,
    regex: Regex,
    /// Scratch space for group positions, reused between searches.
    locations: RefCell<CaptureLocations>,
    /// The pattern translated for `regexp/noteol`, on first use.
    noteol: OnceCell<Option<Regex>>,
    /// The last `regexp-exec` on a shared, hence unmodifiable, text.
    last: RefCell<Option<LastSearch>>,
    uses_bol: bool,
    uses_eol: bool,
    looks_behind: bool,
}

/// A search remembered by `regexp-exec`.  `output-svg.scm` looks up each
/// glyph by searching the whole font file with a pattern for its name, and
/// does so again for every occurrence of the glyph; the font is a substring
/// that shares the buffer of the file, so each search is the same.
struct LastSearch {
    buf: Rc<str>,
    range: (usize, usize),
    start: usize,
    eflags: i64,
    found: Option<Found>,
}

/// A compiled regular expression as a Scheme object.
struct Regexp(Rc<Compiled>);

impl Object for Regexp {
    fn type_name(&self) -> &'static str {
        "regexp"
    }
    fn print(&self, out: &mut String, _write: bool) {
        out.push_str(&format!("#<regexp {:x}>", Rc::as_ptr(&self.0) as usize));
    }
}

thread_local! {
    /// Compiled patterns by source text and compilation flags.
    static CACHE: RefCell<FxHashMap<String, SmallVec<[Rc<Compiled>; 1]>>> = RefCell::new(FxHashMap::default());
}

fn syntax_error<T>(message: &str, pattern: &str) -> R<T> {
    error::throw(
        sym!("regular-expression-syntax"),
        Value::list(&[Value::str("make-regexp"), Value::str(message), Value::FALSE, Value::list(&[Value::str(pattern)])]),
    )
}

fn compile(source: &str, cflags: i64) -> R<Rc<Compiled>> {
    let cached = CACHE.with(|c| c.borrow().get(source).and_then(|entries| entries.iter().find(|e| e.cflags == cflags).cloned()));
    if let Some(compiled) = cached {
        return Ok(compiled);
    }
    let translation = match translate(source, cflags, false) {
        Ok(t) => t,
        Err(message) => return syntax_error(message, source),
    };
    let compiled = Rc::new(Compiled {
        source: source.to_owned(),
        cflags,
        locations: RefCell::new(translation.regex.capture_locations()),
        regex: translation.regex,
        noteol: OnceCell::new(),
        last: RefCell::new(None),
        uses_bol: translation.uses_bol,
        uses_eol: translation.uses_eol,
        looks_behind: translation.looks_behind,
    });
    CACHE.with(|c| {
        let mut cache = c.borrow_mut();
        if cache.len() >= CACHE_SIZE {
            cache.clear();
        }
        cache.entry(source.to_owned()).or_default().push(compiled.clone());
    });
    Ok(compiled)
}

/// A regexp object, or a pattern string to compile with default flags.
fn regexp_or_pattern(subr: &str, pos: usize, v: Value) -> R<Rc<Compiled>> {
    if let Some(rx) = v.downcast::<Regexp>() {
        return Ok(rx.0.clone());
    }
    match v.get::<SString>() {
        Some(pattern) => compile(&pattern.s.borrow(), EXTENDED),
        None => error::wrong_type_expecting(subr, pos, "string", v),
    }
}

fn string_arg(subr: &str, pos: usize, v: Value) -> R<&'static SString> {
    match v.get::<SString>() {
        Some(s) => Ok(s),
        None => error::wrong_type_expecting(subr, pos, "string", v),
    }
}

fn flags_arg(v: Value) -> R<i64> {
    match number::to_i64(v) {
        Some(n) => Ok(n),
        None => error::scm_error(
            sym!("wrong-type-arg"),
            "",
            "Wrong type (expecting ~A): ~S",
            Value::list(&[Value::str("exact integer"), v]),
            Value::list(&[v]),
        ),
    }
}

/// A character index no greater than `len`.
fn start_arg(v: Value, len: usize) -> R<usize> {
    match v.as_fixnum() {
        Some(n) if n >= 0 && n as usize <= len => Ok(n as usize),
        _ if number::is_exact_integer(v) => error::scm_error(
            sym!("out-of-range"),
            "",
            "Value out of range ~S to< ~S: ~S",
            Value::list(&[Value::int(0), Value::int(len as i64), v]),
            Value::list(&[v]),
        ),
        _ => flags_arg(v).map(|_| 0),
    }
}

// ---- matching ---------------------------------------------------------------

/// A position in the subject string.
#[derive(Clone, Copy, PartialEq)]
struct Pos {
    chars: usize,
    bytes: usize,
}

/// A successful match: start and end of the whole match and of each group.
#[derive(Clone)]
struct Found {
    groups: SmallVec<[Option<(Pos, Pos)>; 4]>,
}

impl Found {
    fn span(&self) -> (Pos, Pos) {
        self.groups[0].expect("whole match")
    }

    /// Guile's match structure: `#(string (start . end) ...)`.
    fn to_vector(&self, subject: Value) -> Value {
        let mut items = Vec::with_capacity(self.groups.len() + 1);
        items.push(subject);
        for group in &self.groups {
            let (start, end) = group.map_or((-1, -1), |(s, e)| (s.chars as i64, e.chars as i64));
            items.push(Value::cons(Value::int(start), Value::int(end)));
        }
        Value::vector(items)
    }
}

impl Compiled {
    fn noteol_regex(&self) -> &Regex {
        let variant = self.noteol.get_or_init(|| translate(&self.source, self.cflags, true).ok().map(|t| t.regex));
        variant.as_ref().unwrap_or(&self.regex)
    }

    /// Searches `text` from `at`.  As with POSIX `regexec` on a substring,
    /// the pattern cannot see what precedes `at`.
    fn exec(&self, text: &str, ascii: bool, at: Pos, eflags: i64) -> Option<Found> {
        let newline = self.cflags & NEWLINE != 0;
        let notbol = eflags & NOTBOL != 0 && self.uses_bol;
        let noteol = eflags & NOTEOL != 0 && self.uses_eol;
        // With `regexp/newline`, `$` still matches before a line break; a
        // NUL appended to the text keeps it from matching at the very end.
        let guard_end = noteol && newline;
        let padded: String;
        // The text to search, where to start in it, and what to add to an
        // offset in it to obtain an offset in `text`.
        let (haystack, from, shift): (&str, usize, isize) = if !notbol && !guard_end {
            (&text[at.bytes..], 0, at.bytes as isize)
        } else if !guard_end && !self.looks_behind && at.bytes > 0 && !(newline && text.as_bytes()[at.bytes - 1] == b'\n') {
            // Searching from the middle of the whole text keeps `^` from
            // matching at the start position without copying anything.
            (text, at.bytes, 0)
        } else {
            let rest = &text[at.bytes..];
            padded = [if notbol { "\0" } else { "" }, rest, if guard_end { "\0" } else { "" }].concat();
            let from = usize::from(notbol);
            (&padded, from, at.bytes as isize - from as isize)
        };
        let regex = if noteol { self.noteol_regex() } else { &self.regex };
        let position = |anchor: Pos, offset: usize| {
            let bytes = ((offset as isize + shift) as usize).min(text.len());
            let chars = anchor.chars + if ascii { bytes - anchor.bytes } else { text[anchor.bytes..bytes].chars().count() };
            Pos { chars, bytes }
        };
        let mut groups = SmallVec::new();
        if regex.captures_len() == 1 {
            let found = regex.find_at(haystack, from)?;
            let start = position(at, found.start());
            groups.push(Some((start, position(start, found.end()))));
        } else {
            let mut fresh;
            let mut cached;
            let locations: &mut CaptureLocations = if noteol {
                fresh = regex.capture_locations();
                &mut fresh
            } else {
                cached = self.locations.borrow_mut();
                &mut cached
            };
            let found = regex.captures_read_at(locations, haystack, from)?;
            let start = position(at, found.start());
            for i in 0..locations.len() {
                groups.push(locations.get(i).map(|(s, e)| {
                    let s = position(start, s);
                    (s, position(s, e))
                }));
            }
        }
        Some(Found { groups })
    }

    /// Calls `f` with each non-overlapping match, like `fold-matches`.
    fn for_each_match(&self, text: &str, flags: i64, mut f: impl FnMut(Found) -> R<()>) -> R<()> {
        let ascii = text.is_ascii();
        let mut at = Pos { chars: 0, bytes: 0 };
        // Whether `at` is where the previous match ended.
        let mut abuts = false;
        loop {
            let bol = if at.chars == 0 { 0 } else { NOTBOL };
            let Some(found) = self.exec(text, ascii, at, flags | bol) else { return Ok(()) };
            let (start, end) = found.span();
            if start == end && abuts {
                // An empty match right after the previous one; move on.
                let Some(c) = text[at.bytes..].chars().next() else { return Ok(()) };
                at = Pos { chars: at.chars + 1, bytes: at.bytes + c.len_utf8() };
                abuts = false;
                continue;
            }
            f(found)?;
            at = end;
            abuts = true;
        }
    }
}

// ---- match structures ---------------------------------------------------------

/// The elements of a match vector, with `vector-ref`'s error for other values.
fn match_arg(v: Value) -> R<&'static Vector> {
    match v.get::<Vector>() {
        Some(vector) => Ok(vector),
        None => error::scm_error(
            sym!("wrong-type-arg"),
            "vector-ref",
            "Wrong type argument in position 1 (expecting vector): ~S",
            Value::list(&[v]),
            Value::list(&[v]),
        ),
    }
}

fn match_ref(m: &Vector, index: i64) -> R {
    if index >= 0 && (index as usize) < m.len() {
        Ok(m.get(index as usize))
    } else {
        let index = Value::int(index);
        error::scm_error(sym!("out-of-range"), "vector-ref", "Argument 2 out of range: ~S", Value::list(&[index]), Value::list(&[index]))
    }
}

/// Character positions of group `n` (default 0) of a match, `None` if it did not take part.
fn match_group(m: Value, n: Option<Value>) -> R<Option<(usize, usize)>> {
    let n = match n {
        Some(n) => match n.as_fixnum() {
            Some(n) => n,
            None => return error::wrong_type("vector-ref", 2, n),
        },
        None => 0,
    };
    let entry = match_ref(match_arg(m)?, n + 1)?;
    let (start, end) = (entry.car()?.as_fixnum(), entry.cdr()?.as_fixnum());
    Ok(match (start, end) {
        (Some(start), Some(end)) if start >= 0 && end >= start => Some((start as usize, end as usize)),
        _ => None,
    })
}

/// The characters `start..end` of the string a match refers to.
fn match_text(m: Value, start: usize, end: Option<usize>) -> R<String> {
    let subject = match_ref(match_arg(m)?, 0)?;
    let text = string_arg("substring", 1, subject)?.s.borrow();
    let ascii = text.is_ascii();
    let from = nth_offset(&text, start, ascii);
    let to = end.map_or(text.len(), |end| from + nth_offset(&text[from..], end.saturating_sub(start), ascii));
    Ok(text[from..to].to_owned())
}

fn match_substring(m: Value, n: Option<Value>) -> R<Option<String>> {
    match match_group(m, n)? {
        Some((start, end)) => Ok(Some(match_text(m, start, Some(end))?)),
        None => Ok(None),
    }
}

/// Where `regexp-substitute` and `regexp-substitute/global` put their output.
enum Sink {
    Buffer(String),
    Port(&'static Port),
}

impl Sink {
    fn new(subr: &str, port: Value) -> R<Sink> {
        if port.is_false() {
            return Ok(Sink::Buffer(String::new()));
        }
        match as_port(port) {
            Some(port) => Ok(Sink::Port(port)),
            None => error::wrong_type(subr, 1, port),
        }
    }

    fn put(&mut self, text: &str) -> R<()> {
        match self {
            Sink::Buffer(buffer) => {
                buffer.push_str(text);
                Ok(())
            }
            Sink::Port(port) => port.write_str(text),
        }
    }

    fn display(&mut self, text: Option<String>) -> R<()> {
        self.put(text.as_deref().unwrap_or("#f"))
    }

    fn finish(self) -> Value {
        match self {
            Sink::Buffer(buffer) => Value::string(buffer),
            Sink::Port(_) => Value::UNSPECIFIED,
        }
    }
}

/// `(error 'wrong-type-arg item)`, as raised by `(ice-9 regex)` for a bad item.
fn bad_item<T>(item: Value) -> R<T> {
    error::scm_error(sym!("misc-error"), "", "~A ~S", Value::list(&[sym!("wrong-type-arg"), item]), Value::FALSE)
}

/// State of one `regexp-substitute/global` call.
struct Substitution<'a> {
    subject: Value,
    text: &'a str,
    matches: Vec<Found>,
    items: &'a [Value],
    sink: Sink,
}

impl Substitution<'_> {
    /// Processes the items for the matches from `index` on; `start` is where
    /// the previous match ended.  `post` recurses for the following matches,
    /// so items after it are emitted once those are done.
    fn run(&mut self, mut index: usize, mut start: usize) -> R<()> {
        'matches: loop {
            if index == self.matches.len() {
                return self.sink.put(&self.text[start..]);
            }
            let (from, to) = self.matches[index].span();
            let mut vector = None;
            for (i, &item) in self.items.iter().enumerate() {
                if let Some(s) = item.get::<SString>() {
                    let s = s.s.borrow().to_owned();
                    self.sink.put(&s)?;
                } else if item.as_fixnum().is_some() {
                    let m = *vector.get_or_insert_with(|| self.matches[index].to_vector(self.subject));
                    self.sink.display(match_substring(m, Some(item))?)?;
                } else if item.is_procedure() {
                    let m = *vector.get_or_insert_with(|| self.matches[index].to_vector(self.subject));
                    let result = apply(item, &[m])?;
                    self.sink.put(&display_string(result))?;
                } else if item == sym!("pre") {
                    self.sink.put(&self.text[start..from.bytes])?;
                } else if item == sym!("post") {
                    if i + 1 == self.items.len() {
                        index += 1;
                        start = to.bytes;
                        continue 'matches;
                    }
                    self.run(index + 1, to.bytes)?;
                } else {
                    return bad_item(item);
                }
            }
            return Ok(());
        }
    }
}

pub(crate) fn init() {
    crate::module::defvar("regexp/basic", Value::int(BASIC));
    crate::module::defvar("regexp/extended", Value::int(EXTENDED));
    crate::module::defvar("regexp/icase", Value::int(ICASE));
    crate::module::defvar("regexp/newline", Value::int(NEWLINE));
    crate::module::defvar("regexp/notbol", Value::int(NOTBOL));
    crate::module::defvar("regexp/noteol", Value::int(NOTEOL));

    prim!("make-regexp", 1, 0, true, |a| {
        let pattern = string_arg("make-regexp", 1, a[0])?;
        // Extended syntax unless `regexp/basic` is among the flags.
        let mut cflags = EXTENDED;
        for flag in &a[1..] {
            match flags_arg(*flag)? {
                BASIC => cflags &= !EXTENDED,
                flag => cflags |= flag,
            }
        }
        let compiled = compile(&pattern.s.borrow(), cflags)?;
        Ok(Value::foreign(Regexp(compiled)))
    });
    prim!("regexp?", 1, 0, false, |a| Ok(Value::bool(a[0].downcast::<Regexp>().is_some())));
    prim!("regexp-exec", 2, 2, false, |a| {
        let Some(rx) = a[0].downcast::<Regexp>() else { return error::wrong_type_expecting("regexp-exec", 1, "regexp", a[0]) };
        let text = string_arg("regexp-exec", 2, a[1])?.s.borrow();
        let eflags = match opt_arg(a, 3) {
            Some(v) => flags_arg(v)?,
            None => 0,
        };
        let to_value = |found: Option<Found>| found.map_or(Value::FALSE, |found| found.to_vector(a[1]));
        // Only valid start indices are remembered, so an invalid one never
        // matches and is reported below.
        let cache_start = opt_arg(a, 2).map_or(Some(0), |v| v.as_fixnum().and_then(|n| usize::try_from(n).ok()));
        if let (Text::Shared { buf, start: b, end: e, .. }, Some(start)) = (&*text, cache_start)
            && let Some(last) = &*rx.0.last.borrow()
            && Rc::ptr_eq(&last.buf, buf)
            && last.range == (*b, *e)
            && last.start == start
            && last.eflags == eflags
        {
            return Ok(to_value(last.found.clone()));
        }
        let ascii = text.is_ascii();
        let start = match opt_arg(a, 2) {
            Some(v) => start_arg(v, if ascii { text.len() } else { char_len(&text) })?,
            None => 0,
        };
        let at = Pos { chars: start, bytes: nth_offset(&text, start, ascii) };
        let found = rx.0.exec(&text, ascii, at, eflags);
        if let Text::Shared { buf, start: b, end: e, .. } = &*text {
            let range = (*b, *e);
            *rx.0.last.borrow_mut() = Some(LastSearch { buf: buf.clone(), range, start, eflags, found: found.clone() });
        }
        Ok(to_value(found))
    });
    prim!("string-match", 2, 1, false, |a| {
        let rx = compile(&string_arg("make-regexp", 1, a[0])?.s.borrow(), EXTENDED)?;
        let text = string_arg("regexp-exec", 2, a[1])?.s.borrow();
        let ascii = text.is_ascii();
        let start = match opt_arg(a, 2) {
            Some(v) => start_arg(v, if ascii { text.len() } else { char_len(&text) })?,
            None => 0,
        };
        let at = Pos { chars: start, bytes: nth_offset(&text, start, ascii) };
        Ok(rx.exec(&text, ascii, at, 0).map_or(Value::FALSE, |found| found.to_vector(a[1])))
    });
    prim!("list-matches", 2, 1, false, |a| {
        let rx = regexp_or_pattern("make-regexp", 1, a[0])?;
        let text = string_arg("regexp-exec", 2, a[1])?.s.borrow();
        let flags = match opt_arg(a, 2) {
            Some(v) => flags_arg(v)?,
            None => 0,
        };
        let mut matches = Vec::new();
        rx.for_each_match(&text, flags, |found| {
            matches.push(found.to_vector(a[1]));
            Ok(())
        })?;
        Ok(Value::list(&matches))
    });
    prim!("fold-matches", 4, 1, false, |a| {
        let rx = regexp_or_pattern("make-regexp", 1, a[0])?;
        // The procedure may modify the string, so search a copy.
        let text = string_arg("regexp-exec", 2, a[1])?.s.borrow().to_owned();
        let flags = match opt_arg(a, 4) {
            Some(v) => flags_arg(v)?,
            None => 0,
        };
        let mut value = a[2];
        rx.for_each_match(&text, flags, |found| {
            value = apply(a[3], &[found.to_vector(a[1]), value])?;
            Ok(())
        })?;
        Ok(value)
    });

    prim!("regexp-match?", 1, 0, false, |a| {
        let Some(m) = a[0].get::<Vector>() else { return Ok(Value::FALSE) };
        if !match_ref(m, 0)?.is_string() {
            return Ok(Value::FALSE);
        }
        let integer_pair = |v: Value| v.as_pair().is_some_and(|p| number::is_integer(p.car()) && number::is_integer(p.cdr()));
        Ok(Value::bool(m.iter().skip(1).all(integer_pair)))
    });
    prim!("match:count", 1, 0, false, |a| Ok(Value::int(match_arg(a[0])?.len() as i64 - 1)));
    prim!("match:string", 1, 0, false, |a| match_ref(match_arg(a[0])?, 0));
    prim!(
        "match:start",
        1,
        1,
        false,
        |a| Ok(match_group(a[0], opt_arg(a, 1))?.map_or(Value::FALSE, |(start, _)| Value::int(start as i64)))
    );
    prim!("match:end", 1, 1, false, |a| Ok(match_group(a[0], opt_arg(a, 1))?.map_or(Value::FALSE, |(_, end)| Value::int(end as i64))));
    prim!("match:substring", 1, 1, false, |a| Ok(match_substring(a[0], opt_arg(a, 1))?.map_or(Value::FALSE, Value::string)));
    prim!("match:prefix", 1, 0, false, |a| match match_group(a[0], None)? {
        Some((start, _)) => Ok(Value::string(match_text(a[0], 0, Some(start))?)),
        None => error::wrong_type("substring", 3, Value::FALSE),
    });
    prim!("match:suffix", 1, 0, false, |a| match match_group(a[0], None)? {
        Some((_, end)) => Ok(Value::string(match_text(a[0], end, None)?)),
        None => error::wrong_type("substring", 2, Value::FALSE),
    });

    prim!("regexp-quote", 1, 0, false, |a| {
        let text = string_arg("regexp-quote", 1, a[0])?.s.borrow();
        let mut quoted = String::with_capacity(text.len() + 8);
        for c in text.chars() {
            match c {
                '*' | '.' | '\\' | '^' | '$' | '[' => {
                    quoted.push('\\');
                    quoted.push(c);
                }
                // These are only special in extended syntax, where a
                // backslash would make them special in basic syntax.
                '(' | ')' | '+' | '?' | '{' | '}' | '|' => {
                    quoted.push('[');
                    quoted.push(c);
                    quoted.push(']');
                }
                _ => quoted.push(c),
            }
        }
        Ok(Value::string(quoted))
    });
    prim!("regexp-substitute", 2, 0, true, |a| {
        let mut sink = Sink::new("regexp-substitute", a[0])?;
        for &item in &a[2..] {
            if let Some(s) = item.get::<SString>() {
                let s = s.s.borrow().to_owned();
                sink.put(&s)?;
            } else if item.as_fixnum().is_some() {
                sink.display(match_substring(a[1], Some(item))?)?;
            } else if item == sym!("pre") {
                match match_group(a[1], None)? {
                    Some((start, _)) => sink.put(&match_text(a[1], 0, Some(start))?)?,
                    None => return error::wrong_type("substring", 3, Value::FALSE),
                }
            } else if item == sym!("post") {
                match match_group(a[1], None)? {
                    Some((_, end)) => sink.put(&match_text(a[1], end, None)?)?,
                    None => return error::wrong_type("substring", 2, Value::FALSE),
                }
            } else {
                return bad_item(item);
            }
        }
        Ok(sink.finish())
    });
    prim!("regexp-substitute/global", 3, 0, true, |a| {
        let sink = Sink::new("regexp-substitute/global", a[0])?;
        let rx = regexp_or_pattern("make-regexp", 1, a[1])?;
        // Item procedures may modify the string, so work on a copy.
        let text = string_arg("regexp-exec", 2, a[2])?.s.borrow().to_owned();
        let mut matches = Vec::new();
        rx.for_each_match(&text, 0, |found| {
            matches.push(found);
            Ok(())
        })?;
        let mut substitution = Substitution { subject: a[2], text: &text, matches, items: &a[3..], sink };
        substitution.run(0, 0)?;
        Ok(substitution.sink.finish())
    });
}
