//! Reading and evaluating Scheme embedded in LilyPond input
//! (lily/parse-scm.cc).

use std::cell::Cell;

use lilypot_scheme::{R, Value, apply, error, eval, intern, port, reader};

use super::LilyParser;
use crate::input::Input;
use crate::scm::with_lily_fluid;
use crate::{program_option, warn};

/// Reports a Scheme error raised while reading or evaluating embedded
/// code, the way upstream's pre-unwind handler does.
fn report_error(start: &Input) {
    let _deferrer = warn::WarningAsErrorExitDeferrer::new();
    start.non_fatal_error("Guile signaled an error for the expression beginning here");
    lilypot_scheme::port::flush_all();
    let pending = error::pending();
    eprintln!("{}", error::describe(pending));
    eval::unwind_calls(0);
    if !program_option::PARSE_PROTECT.with(Cell::get) {
        std::process::exit(1);
    }
}

/// Reads one Scheme expression from the source text at `start` (which
/// points just past the `#` or `$`).  Returns the form, or `None` at end
/// of input or after a read error, and the part of the input consumed.
pub fn parse_embedded_scheme(start: Input, parser: &LilyParser) -> R<(Option<Value>, Input)> {
    let Some(file) = start.source_file() else { return Ok((None, start)) };
    let byte_offset = start.start();
    let (line_number, _, column, _) = start.get_counts();
    let data = file.data();
    let scheme_port = port::open_input_bytes(data[byte_offset.min(data.len())..].to_vec(), Value::str(&file.name));
    let p = port::as_port(scheme_port).expect("port");
    p.line.set(line_number as i64 - 1);
    p.column.set(column as i64 - 1);
    let multiple = data.get(byte_offset) == Some(&b'@');
    if multiple {
        p.read_char();
    }
    let depth = eval::call_depth();
    let read = reader::read(p);
    let consumed = p.position();
    // The port only serves this one read; its buffer, a copy of the rest
    // of the file, would otherwise stay allocated for the whole run.
    p.input.borrow_mut().take();
    let form = match read {
        Ok(form) => form,
        Err(_) => {
            report_error(&start);
            eval::unwind_calls(depth);
            // Upstream leaves the parsed extent empty when reading fails,
            // so the lexer continues right after the `#` or `$`.
            return Ok((None, Input::new(file, byte_offset, byte_offset)));
        }
    };
    let parsed = Input::new(file, byte_offset, byte_offset + consumed);
    if form == Value::EOF {
        return Ok((None, parsed));
    }
    // A cloned parser may carry pre-compiled closures for the expressions
    // of the string it parses, keyed by byte offset.
    if parser.lexer().is_some_and(|lexer| lexer.top_input())
        && let Some(closure) = parser
            .closures
            .get()
            .iter()
            .find_map(|entry| entry.as_pair().filter(|e| e.car().as_fixnum() == Some(byte_offset as i64)).map(|e| e.cdr()))
        && closure.is_true()
    {
        return Ok((Some(closure), parsed));
    }
    if multiple {
        return Ok((Some(Value::list(&[intern("apply"), intern("values"), form])), parsed));
    }
    Ok((Some(form), parsed))
}

/// Evaluates a form read by [`parse_embedded_scheme`] with `(*location*)`
/// set to `start`.  Returns `None` if evaluation raised an error (which
/// has then been reported).
pub fn evaluate_embedded_scheme(form: Value, start: Input, _parser: &LilyParser) -> R<Option<Value>> {
    let depth = eval::call_depth();
    let result =
        with_lily_fluid("%location", start.to_value(), || if form.is_procedure() { apply(form, &[]) } else { eval::eval_toplevel(form) });
    match result {
        Ok(value) => Ok(Some(value)),
        Err(thrown) => {
            // Process exits must not be swallowed.
            if error::pending().0 == lilypot_scheme::sym!("quit") {
                return Err(thrown);
            }
            report_error(&start);
            eval::unwind_calls(depth);
            Ok(None)
        }
    }
}
