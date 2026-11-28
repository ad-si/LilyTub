//! Non-local exits.
//!
//! A Scheme `throw` is represented as `Err(Thrown)`; the key and arguments
//! are parked in a thread-local slot so that `Result<Value, Thrown>` stays
//! one machine word wide.

use std::cell::Cell;

use crate::sym;
use crate::value::Value;

/// Marker for a pending throw; the payload is retrieved with [`take`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Thrown;

pub type R<T = Value> = Result<T, Thrown>;

thread_local! {
    static PENDING: Cell<(Value, Value)> = const { Cell::new((Value::FALSE, Value::NIL)) };
}

/// Throws `key` with the argument list `args`.
pub fn throw<T>(key: Value, args: Value) -> R<T> {
    PENDING.with(|p| p.set((key, args)));
    Err(Thrown)
}

/// Key and argument list of the throw currently propagating.
pub fn pending() -> (Value, Value) {
    PENDING.with(Cell::get)
}

/// Re-raises a throw previously obtained from [`pending`].
pub fn rethrow<T>((key, args): (Value, Value)) -> R<T> {
    throw(key, args)
}

fn subr_value(subr: &str) -> Value {
    if subr.is_empty() { Value::FALSE } else { Value::str(subr) }
}

/// Guile's `scm-error`: throws `key` with `(subr message args data)`.
pub fn scm_error<T>(key: Value, subr: &str, message: &str, args: Value, data: Value) -> R<T> {
    throw(key, Value::list(&[subr_value(subr), Value::str(message), args, data]))
}

pub fn misc<T>(subr: &str, message: &str, args: &[Value]) -> R<T> {
    scm_error(sym!("misc-error"), subr, message, Value::list(args), Value::FALSE)
}

pub fn wrong_type<T>(subr: &str, pos: usize, val: Value) -> R<T> {
    scm_error(
        sym!("wrong-type-arg"),
        subr,
        "Wrong type argument in position ~A: ~S",
        Value::list(&[Value::int(pos as i64), val]),
        Value::list(&[val]),
    )
}

pub fn wrong_type_expecting<T>(subr: &str, pos: usize, expected: &str, val: Value) -> R<T> {
    scm_error(
        sym!("wrong-type-arg"),
        subr,
        "Wrong type argument in position ~A (expecting ~A): ~S",
        Value::list(&[Value::int(pos as i64), Value::str(expected), val]),
        Value::list(&[val]),
    )
}

pub fn out_of_range<T>(subr: &str, pos: usize, val: Value) -> R<T> {
    scm_error(sym!("out-of-range"), subr, "Argument ~A out of range: ~S", Value::list(&[Value::int(pos as i64), val]), Value::list(&[val]))
}

/// libguile's `scm_out_of_range` from a C integer conversion, which names no
/// procedure.
pub fn value_out_of_range<T>(lo: Value, hi: Value, val: Value) -> R<T> {
    scm_error(sym!("out-of-range"), "", "Value out of range ~S to< ~S: ~S", Value::list(&[lo, hi, val]), Value::list(&[val]))
}

/// libguile's `scm_wrong_type_arg_msg` from a C integer conversion, which
/// names no procedure.
pub fn wrong_type_no_subr<T>(expected: &str, val: Value) -> R<T> {
    scm_error(sym!("wrong-type-arg"), "", "Wrong type (expecting ~A): ~S", Value::list(&[Value::str(expected), val]), Value::list(&[val]))
}

/// libguile's `scm_out_of_range`, which gives no argument position.
pub fn out_of_range_value<T>(subr: &str, val: Value) -> R<T> {
    scm_error(sym!("out-of-range"), subr, "Value out of range: ~S", Value::list(&[val]), Value::list(&[val]))
}

pub fn unbound_variable<T>(symbol: Value) -> R<T> {
    scm_error(sym!("unbound-variable"), "", "Unbound variable: ~S", Value::list(&[symbol]), Value::FALSE)
}

pub fn wrong_num_args<T>(proc: Value) -> R<T> {
    scm_error(sym!("wrong-number-of-args"), "", "Wrong number of arguments to ~A", Value::list(&[proc]), Value::FALSE)
}

pub fn wrong_type_to_apply<T>(val: Value) -> R<T> {
    scm_error(sym!("wrong-type-arg"), "", "Wrong type to apply: ~S", Value::list(&[val]), Value::list(&[val]))
}

pub fn numerical_overflow<T>(subr: &str) -> R<T> {
    scm_error(sym!("numerical-overflow"), subr, "Numerical overflow", Value::FALSE, Value::FALSE)
}

pub fn syntax<T>(message: &str, form: Value) -> R<T> {
    scm_error(sym!("syntax-error"), "", &format!("{message}: ~S"), Value::list(&[form]), Value::FALSE)
}

pub fn system<T>(subr: &str, err: &std::io::Error) -> R<T> {
    scm_error(
        sym!("system-error"),
        subr,
        "~A",
        Value::list(&[Value::str(&err.to_string())]),
        Value::list(&[Value::int(err.raw_os_error().unwrap_or(0) as i64)]),
    )
}

/// Renders a caught throw the way Guile reports an uncaught error.
pub fn describe((key, args): (Value, Value)) -> String {
    use crate::printer::{display_string, write_string};
    let items = args.list_to_vec().unwrap_or_default();
    // The `scm-error` convention: (subr message args data).
    if items.len() >= 3 && (items[1].is_string()) {
        let subr = items[0];
        let message = items[1].as_string().unwrap_or_default();
        let fmt_args = items[2].list_to_vec().unwrap_or_default();
        let body = crate::format::simple_format(&message, &fmt_args).unwrap_or(message);
        return if subr.is_false() { body } else { format!("In procedure {}: {}", display_string(subr), body) };
    }
    format!("Throw to key `{}' with args `{}'", display_string(key), write_string(args))
}
