//! Semantic actions of the grammar: the code upstream's `parser.yy`
//! attaches to each rule.  Rule numbers are those of
//! `grammar/lilypond.grammar`; `grammar/actions.txt` holds the original
//! C++ of every action.  The actions live in three files by rule range.

use lilytub_scheme::{R, Value};

use super::driver::Frame;
use super::{LilyParser, actions_a, actions_b, actions_c};

/// Runs the action of `rule` and returns `$$`.
pub fn reduce(parser: &LilyParser, retval: &mut Option<Value>, rule: usize, f: &mut Frame) -> R<Value> {
    let handled = match rule {
        1..=205 => actions_a::reduce(parser, retval, rule, f),
        206..=394 => actions_b::reduce(parser, retval, rule, f),
        _ => actions_c::reduce(parser, retval, rule, f),
    };
    match handled {
        Some(result) => result,
        // bison's default action: $$ = $1.
        None => Ok(if f.is_empty() { Value::UNSPECIFIED } else { f.v(1) }),
    }
}
