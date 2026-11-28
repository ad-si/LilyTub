//! Regular expressions (`ly:make-regex` and friends,
//! lily/glib-regex-scheme.cc).
//!
//! Upstream uses GLib's PCRE-based engine; LilyTub uses the `regex` crate,
//! whose syntax is the same for everything short of look-around and
//! back-references.

use lilytub_scheme::{Object, R, Value, apply, error, keyword_str, module, prim};

use crate::scm::{assert_smob, type_error};
use crate::{lily, smob_predicate};

pub struct Regex {
    regex: regex::Regex,
}

impl Object for Regex {
    fn type_name(&self) -> &'static str {
        "Regex"
    }
}

fn string_arg(subr: &str, pos: usize, v: Value) -> R<String> {
    match v.as_string() {
        Some(s) => Ok(s),
        None => type_error(subr, pos, v, "string"),
    }
}

/// Converts byte offsets to character offsets incrementally; positions
/// must be requested in non-decreasing order for efficiency but any order
/// is correct.
struct Positions<'a> {
    text: &'a str,
    bytes: usize,
    chars: usize,
}

impl Positions<'_> {
    fn char_index(&mut self, byte_pos: usize) -> usize {
        let b = self.text.as_bytes();
        while self.bytes < byte_pos {
            if b[self.bytes] & 0xc0 != 0x80 {
                self.chars += 1;
            }
            self.bytes += 1;
        }
        while self.bytes > byte_pos {
            if b[self.bytes - 1] & 0xc0 != 0x80 {
                self.chars -= 1;
            }
            self.bytes -= 1;
        }
        self.chars
    }
}

/// Builds a `<regex-match>` object for one match.
fn match_to_value(original: Value, captures: &regex::Captures, positions: &mut Positions) -> R {
    let mut groups = Vec::with_capacity(captures.len());
    for i in 0..captures.len() {
        groups.push(match captures.get(i) {
            Some(m) => {
                let start = positions.char_index(m.start());
                let end = positions.char_index(m.end());
                Value::cons(Value::int(start as i64), Value::int(end as i64))
            }
            None => Value::FALSE,
        });
    }
    apply(
        module::core_ref("make"),
        &[lily!("<regex-match>"), keyword_str("original-string"), original, keyword_str("substring-positions"), Value::vector(groups)],
    )
}

/// `g_regex_escape_string`.
pub fn regex_quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 8);
    for c in s.chars() {
        match c {
            '\0' => out.push_str("\\0"),
            '\\' | '|' | '(' | ')' | '[' | ']' | '{' | '}' | '^' | '$' | '*' | '+' | '?' | '.' => {
                out.push('\\');
                out.push(c);
            }
            c => out.push(c),
        }
    }
    out
}

pub(crate) fn init() {
    smob_predicate!("ly:regex?", Regex);
    prim!("ly:make-regex", 1, 0, false, |a| {
        let pattern = string_arg("ly_make_regex", 1, a[0])?;
        match regex::Regex::new(&pattern) {
            Ok(regex) => Ok(Value::foreign(Regex { regex })),
            Err(e) => error::misc("ly:make-regex", "the GLib regex engine signaled an error: ~a", &[Value::string(e.to_string())]),
        }
    });
    prim!("ly:regex-quote", 1, 0, false, |a| Ok(Value::string(regex_quote(&string_arg("ly_regex_quote", 1, a[0])?))));
    prim!("ly:regex-exec", 2, 0, false, |a| {
        let r = assert_smob::<Regex>("ly_regex_exec", 1, a[0], "Regex")?;
        let s = string_arg("ly_regex_exec", 2, a[1])?;
        match r.regex.captures(&s) {
            Some(captures) => match_to_value(a[1], &captures, &mut Positions { text: &s, bytes: 0, chars: 0 }),
            None => Ok(Value::FALSE),
        }
    });
    prim!("ly:regex-exec->list", 2, 0, false, |a| {
        let r = assert_smob::<Regex>("ly_regex_exec_2_list", 1, a[0], "Regex")?;
        let s = string_arg("ly_regex_exec_2_list", 2, a[1])?;
        let mut positions = Positions { text: &s, bytes: 0, chars: 0 };
        let mut matches = Vec::new();
        for captures in r.regex.captures_iter(&s) {
            matches.push(match_to_value(a[1], &captures, &mut positions)?);
        }
        Ok(Value::list(&matches))
    });
    prim!("ly:regex-replace", 2, 0, true, |a| {
        let r = assert_smob::<Regex>("ly_regex_replace", 1, a[0], "Regex")?;
        let s = string_arg("ly_regex_replace", 2, a[1])?;
        let replacements = &a[2..];
        for (i, repl) in replacements.iter().enumerate() {
            let is_index = repl.as_fixnum().is_some_and(|n| n >= 0);
            if !(repl.is_string() || is_index || repl.is_procedure()) {
                return error::wrong_type_expecting("ly:regex-replace", i + 3, "string, non-negative integer or procedure", *repl);
            }
        }
        let mut positions = Positions { text: &s, bytes: 0, chars: 0 };
        let mut result = String::with_capacity(s.len());
        let mut last = 0;
        for captures in r.regex.captures_iter(&s) {
            let whole = captures.get(0).expect("whole match");
            result.push_str(&s[last..whole.start()]);
            last = whole.end();
            for repl in replacements {
                if let Some(text) = repl.as_string() {
                    result.push_str(&text);
                } else if let Some(index) = repl.as_fixnum() {
                    if let Some(group) = captures.get(index as usize) {
                        result.push_str(group.as_str());
                    }
                } else {
                    let match_value = match_to_value(a[1], &captures, &mut positions)?;
                    let replaced = apply(*repl, &[match_value])?;
                    match replaced.as_string() {
                        Some(text) => result.push_str(&text),
                        None => return type_error("ly_regex_replace", 0, replaced, "string"),
                    }
                }
            }
        }
        result.push_str(&s[last..]);
        Ok(Value::string(result))
    });
}

#[cfg(test)]
mod tests {
    use super::regex_quote;

    #[test]
    fn quoting() {
        assert_eq!(regex_quote("$2"), "\\$2");
        assert_eq!(regex_quote("a.b*c"), "a\\.b\\*c");
        assert_eq!(regex_quote("plain-text_1"), "plain-text_1");
    }
}
