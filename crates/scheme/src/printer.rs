//! `write` and `display`, matching Guile's output conventions.

use crate::number;
use crate::value::{V, Value};

pub fn write_string(v: Value) -> String {
    let mut out = String::new();
    print(v, &mut out, true);
    out
}

pub fn display_string(v: Value) -> String {
    let mut out = String::new();
    print(v, &mut out, false);
    out
}

const CHAR_NAMES: [&str; 33] = [
    "nul",
    "soh",
    "stx",
    "etx",
    "eot",
    "enq",
    "ack",
    "alarm",
    "backspace",
    "tab",
    "newline",
    "vtab",
    "page",
    "return",
    "so",
    "si",
    "dle",
    "dc1",
    "dc2",
    "dc3",
    "dc4",
    "nak",
    "syn",
    "etb",
    "can",
    "em",
    "sub",
    "esc",
    "fs",
    "gs",
    "rs",
    "us",
    "space",
];

fn write_char(c: char, out: &mut String) {
    out.push_str("#\\");
    let code = c as u32;
    if code <= 32 {
        out.push_str(CHAR_NAMES[code as usize]);
    } else if code == 127 {
        out.push_str("delete");
    } else if c.is_ascii() {
        out.push(c);
    } else if !crate::prims::charset::graphic().contains(c) {
        // Unassigned, private-use, format and space characters.
        out.push_str(&format!("{code:o}"));
    } else {
        // A combining character is shown on a dotted circle.
        if unicode_normalization::char::canonical_combining_class(c) != 0 {
            out.push('\u{25cc}');
        }
        out.push(c);
    }
}

/// `encode_escape_sequence` (ports.c): the in-string escape of `c`.
fn write_escaped_char(c: char, out: &mut String) {
    let code = c as u32;
    out.push('\\');
    if (0x07..=0x0d).contains(&code) && code != 0x0a {
        // Special escapes for some C0 controls.
        out.push(b"abtnvfr"[(code - 0x07) as usize] as char);
    } else if !crate::reader::r6rs_escapes_option() {
        if code <= 0xff {
            out.push_str(&format!("x{code:02x}"));
        } else if code <= 0xffff {
            out.push_str(&format!("u{code:04x}"));
        } else {
            out.push_str(&format!("U{code:06x}"));
        }
    } else {
        out.push_str(&format!("x{code:x};"));
    }
}

/// `write_string` (print.c): non-graphic characters are escaped.
fn write_str(s: &str, out: &mut String) {
    out.push('"');
    let graphic = crate::prims::charset::graphic();
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            ' ' => out.push(c),
            c if c.is_ascii_graphic() || (!c.is_ascii() && graphic.contains(c)) => out.push(c),
            c => write_escaped_char(c, out),
        }
    }
    out.push('"');
}

/// Unicode general categories Guile allows at the start of a plain symbol,
/// approximated: exact for ASCII, permissive beyond.
fn initial_ok(c: char) -> bool {
    if c.is_ascii() { c.is_ascii_alphabetic() || "!\"#%&'*,./:;?@\\-_+<=>|~$^`".contains(c) } else { !c.is_whitespace() && !c.is_control() }
}

fn subsequent_ok(c: char) -> bool {
    initial_ok(c) || c.is_ascii_digit() || (!c.is_ascii() && c.is_numeric())
}

/// `symbol_has_extended_read_syntax` (print.c).
fn symbol_needs_quoting(name: &str) -> bool {
    let Some(first) = name.chars().next() else { return true };
    match first {
        '\'' | '`' | ',' | '"' | ';' | '#' => return true,
        // Symbols that look like keywords.
        ':' => return crate::reader::keyword_style_option(),
        '.' if name.len() == 1 => return true,
        // A name that reads as a number, or as an error.
        '.' | '+' | '-' | '0'..='9' if number::read_number(name, 10).map_or(true, |n| n.is_some()) => return true,
        _ => {}
    }
    if !initial_ok(first) {
        return true;
    }
    // Keywords can be identified by trailing colons too.
    if name.ends_with(':') {
        return crate::reader::keyword_style_option();
    }
    name.chars().any(|c| !subsequent_ok(c) || matches!(c, '"' | ';' | '#'))
}

fn write_symbol(name: &str, out: &mut String) {
    if !symbol_needs_quoting(name) {
        out.push_str(name);
        return;
    }
    out.push_str("#{");
    for c in name.chars() {
        if subsequent_ok(c) || crate::reader::is_space_separator(c) {
            out.push(c);
        } else {
            out.push_str(&format!("\\x{:x};", c as u32));
        }
    }
    out.push_str("}#");
}

pub fn print(v: Value, out: &mut String, write: bool) {
    match v.view() {
        V::Int(n) => out.push_str(&n.to_string()),
        V::Real(_) | V::Big(_) | V::Ratio(_) | V::Complex(_) => {
            out.push_str(&number::to_string_radix(v, 10).unwrap_or_default());
        }
        V::Bool(true) => out.push_str("#t"),
        V::Bool(false) => out.push_str("#f"),
        V::Nil => out.push_str("()"),
        V::Unspecified => out.push_str("#<unspecified>"),
        V::Undefined => out.push_str("#<undefined>"),
        V::Eof => out.push_str("#<eof>"),
        V::Char(c) => {
            if write {
                write_char(c, out);
            } else {
                out.push(c);
            }
        }
        V::Str(s) => {
            if write {
                write_str(&s.s.borrow(), out);
            } else {
                out.push_str(&s.s.borrow());
            }
        }
        V::Sym(s) => {
            if write {
                write_symbol(s.name, out);
            } else {
                out.push_str(s.name);
            }
        }
        V::Keyword(k) => {
            out.push_str("#:");
            print(k.symbol, out, write);
        }
        V::Pair(_) => {
            out.push('(');
            let mut cur = v;
            let mut first = true;
            let mut count = 0usize;
            while let Some(p) = cur.as_pair() {
                if !first {
                    out.push(' ');
                }
                first = false;
                print(p.car(), out, write);
                cur = p.cdr();
                count += 1;
                if count > 10_000_000 {
                    out.push_str(" ...");
                    cur = Value::NIL;
                    break;
                }
            }
            if !cur.is_nil() {
                out.push_str(" . ");
                print(cur, out, write);
            }
            out.push(')');
        }
        V::Vector(vec) => {
            out.push_str("#(");
            for (i, item) in vec.iter().enumerate() {
                if i > 0 {
                    out.push(' ');
                }
                print(item, out, write);
            }
            out.push(')');
        }
        V::Closure(c) => {
            out.push_str("#<procedure ");
            // An explicit `name` procedure property wins over the name
            // the definition gave.
            let name = crate::prims::control::procedure_name(v);
            if name.is_true() {
                print(name, out, false);
            } else {
                out.push_str(&format!("{:x}", v.bits()));
            }
            out.push(' ');
            out.push_str(&c.code.describe_formals());
            out.push('>');
        }
        V::Prim(p) => {
            out.push_str("#<procedure ");
            out.push_str(p.name);
            out.push_str(" (");
            let mut parts: Vec<&str> = vec!["_"; p.req as usize];
            if p.opt > 0 {
                parts.push("#:optional");
                parts.extend(std::iter::repeat_n("_", p.opt as usize));
            }
            out.push_str(&parts.join(" "));
            if p.rest {
                out.push_str(if parts.is_empty() { ". _" } else { " . _" });
            }
            out.push_str(")>");
        }
        V::Variable(var) => {
            out.push_str(&format!("#<variable {:x} value: ", v.bits()));
            print(var.value.get(), out, true);
            out.push('>');
        }
        V::Values(vals) => {
            out.push_str("#<values (");
            for (i, item) in vals.vals.iter().enumerate() {
                if i > 0 {
                    out.push(' ');
                }
                print(*item, out, true);
            }
            out.push_str(")>");
        }
        V::Foreign(obj) => obj.print(out, write),
    }
}
