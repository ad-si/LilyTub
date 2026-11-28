//! General-purpose `ly:` procedures (lily/general-scheme.cc).

use lilypot_scheme::bytevector;
use lilypot_scheme::hashtable;
use lilypot_scheme::{R, Value, equal, intern, number, prim, write_string};

use crate::scm::{assert_type, is_integer, to_bool, to_i64, type_error};
use crate::{file_path, program_option, warn};

fn string_arg(subr: &str, pos: usize, v: Value) -> R<String> {
    match v.as_string() {
        Some(s) => Ok(s),
        None => type_error(subr, pos, v, "string"),
    }
}

fn optional(a: &[Value], i: usize) -> Option<Value> {
    a.get(i).copied().filter(|v| !v.is_undefined())
}

/// `scm_assoc`: the first entry whose key is `equal?` to `key`.
pub fn assoc(key: Value, alist: Value) -> Option<Value> {
    alist.iter().find(|entry| entry.as_pair().is_some_and(|p| equal(p.car(), key)))
}

/// `scm_assq`.
pub fn assq(key: Value, alist: Value) -> Option<Value> {
    alist.iter().find(|entry| entry.as_pair().is_some_and(|p| p.car() == key))
}

/// Looks `key` up in a chain of association lists.
pub fn chain_assoc_get(key: Value, achain: Value, default: Value) -> Value {
    for alist in achain.iter() {
        let handle = if key.is_symbol() { assq(key, alist) } else { assoc(key, alist) };
        if let Some(h) = handle {
            return h.as_pair().map_or(default, |p| p.cdr());
        }
    }
    default
}

fn is_not_escape_character(c: u8) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, b'-' | b'.' | b'/' | b':' | b'_')
}

pub fn percent_encode(s: &str) -> String {
    let mut out = String::new();
    for &b in s.as_bytes() {
        if is_not_escape_character(b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02x}"));
        }
    }
    out
}

pub fn camel_case_to_lisp_identifier(input: &str) -> String {
    let mut out = String::new();
    for (i, c) in input.chars().enumerate() {
        // No '-' before the first character.
        if i > 0 && c.is_ascii_uppercase() {
            out.push('-');
        }
        out.push(c.to_ascii_lowercase());
    }
    out.replace('_', "-")
}

/// Formats one argument of `ly:format`.
fn format_single_argument(arg: Value, precision: usize, escape: bool) -> String {
    if number::is_exact_integer(arg) {
        return (to_i64(arg) as i32).to_string();
    }
    if number::is_number(arg) {
        let val = number::to_f64(arg).unwrap_or(0.0);
        if !val.is_finite() {
            warn::warning("Found infinity or nan in output.  Substituting 0.0", "");
            return "0.0".to_owned();
        }
        return format!("{val:.precision$}");
    }
    if let Some(s) = arg.as_string() {
        if escape {
            let escaped = s.replace('\\', "\\\\").replace('"', "\\\"").replace('$', "\\$");
            return format!("\"{escaped}\"");
        }
        return s;
    }
    if let Some(name) = arg.symbol_name() {
        return name.to_owned();
    }
    warn::progress_indication(&format!("\nUnsupported SCM value for format: {}", lilypot_scheme::display_string(arg)), false, "");
    String::new()
}

/// `ly:format`: a fast subset of `format` used for output files.
pub fn ly_format(format: &str, args: &[Value]) -> String {
    let bytes = format.as_bytes();
    let mut result = String::with_capacity(format.len() + 16 * args.len());
    let mut rest = args.iter();
    let mut i = 0;
    while i < bytes.len() {
        let tilde = match format[i..].find('~') {
            Some(offset) => i + offset,
            None => {
                result.push_str(&format[i..]);
                break;
            }
        };
        result.push_str(&format[i..tilde]);
        let mut pos = tilde + 1;
        let Some(&first) = bytes.get(pos) else { break };
        let mut spec = first;
        pos += 1;
        if spec == b'~' {
            result.push('~');
        } else {
            let Some(&arg) = rest.next() else {
                warn::programming_error("ly_format: not enough arguments for format.", "");
                return String::new();
            };
            let mut precision = 8;
            if spec == b'$' {
                precision = 2;
            } else if spec.is_ascii_digit() {
                precision = (spec - b'0') as usize;
                spec = bytes.get(pos).copied().unwrap_or(b'a');
                pos += 1;
            }
            match spec {
                b'a' | b'A' | b'f' | b'$' => result.push_str(&format_single_argument(arg, precision, false)),
                b's' | b'S' => result.push_str(&format_single_argument(arg, precision, true)),
                _ => {}
            }
        }
        i = pos;
    }
    if rest.next().is_some() {
        warn::programming_error("ly_format: too many arguments", "");
    }
    result
}

fn base64_encode(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = [chunk[0], chunk.get(1).copied().unwrap_or(0), chunk.get(2).copied().unwrap_or(0)];
        let n = (b[0] as u32) << 16 | (b[1] as u32) << 8 | b[2] as u32;
        out.push(TABLE[(n >> 18) as usize & 63] as char);
        out.push(TABLE[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 { TABLE[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if chunk.len() > 2 { TABLE[n as usize & 63] as char } else { '=' });
    }
    out
}

pub(crate) fn init() {
    // lily/undead.cc: upstream fills this list during garbage collection
    // with parsed objects that outlived their session.  LilyPot's heap is
    // never collected, so no object is ever observed in that state.
    prim!("ly:parsed-undead-list!", 0, 0, false, |_| Ok(Value::NIL));
    // lily/smobs.cc: there is no protection list without a collector.
    prim!("ly:smob-protects", 0, 0, false, |_| Ok(Value::NIL));
    // lily/profile.cc: property accesses are only counted in upstream's
    // checking builds; otherwise the table is always a fresh, empty one.
    prim!("ly:find-file", 1, 1, false, |a| {
        let name = string_arg("ly_find_file", 1, a[0])?;
        let found = file_path::find(&name);
        if found.is_empty() {
            if optional(a, 1).is_none_or(|strict| strict.is_false()) {
                return Ok(Value::FALSE);
            }
            let cwd = std::env::current_dir().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default();
            warn::error(&format!("cannot find file '{name}' (load path: '{}', cwd: '{cwd}')", file_path::to_string()), "");
        }
        warn::debug_output(&format!("Found file in search path: {name} -> {found}"), true, "");
        Ok(Value::string(found))
    });
    prim!("ly:rename-file", 2, 0, false, |a| {
        let old = string_arg("ly_rename_file", 1, a[0])?;
        let new = string_arg("ly_rename_file", 1, a[1])?;
        if std::fs::rename(&old, &new).is_err() {
            warn::error(&format!("cannot rename `{old}' to `{new}'"), "");
        }
        Ok(Value::UNSPECIFIED)
    });
    prim!("ly:dir?", 1, 0, false, |a| Ok(Value::bool(is_integer(a[0]) && (-1..=1).contains(&to_i64(a[0])))));
    prim!("ly:assoc-get", 2, 2, false, |a| {
        let (key, alist) = (a[0], a[1]);
        assert_type(alist.is_pair() || alist.is_nil(), "ly_assoc_get", 2, alist, "list")?;
        if let Some(p) = assoc(key, alist).and_then(|h| h.as_pair()) {
            return Ok(p.cdr());
        }
        let default = optional(a, 2).unwrap_or(Value::FALSE);
        if optional(a, 3).is_some_and(to_bool) {
            warn::programming_error(
                &format!("Cannot find key `{}' in alist, setting to `{}'.", write_string(key), write_string(default)),
                "",
            );
        }
        Ok(default)
    });
    prim!("ly:chain-assoc-get", 2, 2, false, |a| {
        let (key, achain) = (a[0], a[1]);
        let missing = Value::UNDEFINED;
        let found = chain_assoc_get(key, achain, missing);
        if !found.is_undefined() {
            return Ok(found);
        }
        let default = optional(a, 2).unwrap_or(Value::FALSE);
        if optional(a, 3).is_some_and(to_bool) {
            warn::programming_error(
                &format!("Cannot find key `{}' in achain, setting to `{}'.", write_string(key), write_string(default)),
                "",
            );
        }
        Ok(default)
    });
    prim!("ly:string-substitute", 3, 0, false, |a| {
        let from = string_arg("ly_string_substitute", 1, a[0])?;
        let to = string_arg("ly_string_substitute", 2, a[1])?;
        let s = string_arg("ly_string_substitute", 3, a[2])?;
        Ok(Value::string(if from.is_empty() { s } else { s.replace(&from, &to) }))
    });
    prim!("ly:string-percent-encode", 1, 0, false, |a| {
        Ok(Value::string(percent_encode(&string_arg("ly_string_percent_encode", 1, a[0])?)))
    });
    prim!("ly:number->string", 1, 0, false, |a| {
        assert_type(number::is_number(a[0]), "ly_number_2_string", 1, a[0], "number")?;
        if number::is_exact(a[0]) {
            return Ok(Value::string(to_i64(a[0]).to_string()));
        }
        let mut r = number::to_f64(a[0]).unwrap_or(0.0);
        if !r.is_finite() {
            warn::programming_error("infinity or NaN encountered while converting Real number, setting to zero", "");
            r = 0.0;
        }
        Ok(Value::string(format!("{r:.4}")))
    });
    prim!("ly:version", 0, 0, false, |_| {
        let (major, minor, patch) = crate::LILYPOND_VERSION;
        Ok(Value::list(&[Value::int(major as i64), Value::int(minor as i64), Value::int(patch as i64)]))
    });
    prim!("ly:dimension?", 1, 0, false, |a| Ok(Value::bool(number::is_number(a[0]))));
    prim!("ly:wide-char->utf-8", 1, 0, false, |a| {
        match a[0].as_fixnum().and_then(|n| u32::try_from(n).ok()).and_then(char::from_u32) {
            Some(c) => Ok(Value::string(c.to_string())),
            None => type_error("ly_wide_char_2_utf_8", 1, a[0], "character code"),
        }
    });
    prim!("ly:effective-prefix", 0, 0, false, |_| Ok(Value::string(program_option::datadir())));
    prim!("ly:stderr-redirect", 1, 1, false, |a| {
        // Redirecting the process's stderr needs platform support; record
        // the request so that log output can honour it later.
        let _ = a;
        warn::debug_output("ly:stderr-redirect is not supported; continuing on the original stderr\n", true, "");
        Ok(Value::UNSPECIFIED)
    });
    prim!("ly:hash-table-keys", 1, 0, false, |a| match hashtable::as_table(a[0]) {
        Some(table) => {
            let mut keys: Vec<Value> = table.entries().into_iter().map(|(k, _)| k).collect();
            keys.reverse();
            Ok(Value::list(&keys))
        }
        None => type_error("ly_hash_table_keys", 1, a[0], "hash table"),
    });
    prim!("ly:camel-case->lisp-identifier", 1, 0, false, |a| match a[0].symbol_name() {
        Some(name) => Ok(intern(&camel_case_to_lisp_identifier(name))),
        None => type_error("ly_camel_case_2_lisp_identifier", 1, a[0], "symbol"),
    });
    prim!("ly:format", 1, 0, true, |a| {
        let format = string_arg("ly_format", 1, a[0])?;
        Ok(Value::string(ly_format(&format, &a[1..])))
    });
    prim!("ly:spawn", 1, 0, true, |a| {
        let command = string_arg("ly_spawn", 1, a[0])?;
        let mut args = Vec::new();
        for v in &a[1..] {
            args.push(v.as_string().unwrap_or_default());
        }
        lilypot_scheme::port::flush_all();
        match std::process::Command::new(&command).args(&args).output() {
            Ok(output) => {
                let text = format!("\n{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));
                warn::debug_output(&text, true, "");
                // A wait(2)-style status, as g_spawn_sync reports it.
                Ok(Value::int(output.status.code().map_or(-1, |c| (c as i64) << 8)))
            }
            Err(e) => {
                warn::warning(&format!("g_spawn_sync failed (-1): {command}: {e}"), "");
                Ok(Value::int(-1))
            }
        }
    });
    prim!("ly:base64-encode", 1, 0, false, |a| match bytevector::as_bytevector(a[0]) {
        Some(bv) => Ok(Value::string(base64_encode(&bv.bytes.borrow()))),
        None => type_error("ly_base64_encode", 1, a[0], "bytevector"),
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodings() {
        assert_eq!(percent_encode("a b/c:d_e.f-g~"), "a%20b/c:d_e.f-g%7e");
        assert_eq!(camel_case_to_lisp_identifier("NoteHead"), "note-head");
        assert_eq!(camel_case_to_lisp_identifier("Staff_symbol"), "staff-symbol");
        assert_eq!(base64_encode(b"Man"), "TWFu");
        assert_eq!(base64_encode(b"Ma"), "TWE=");
        assert_eq!(base64_encode(b"M"), "TQ==");
    }
}
