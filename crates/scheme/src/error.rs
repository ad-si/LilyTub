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
  if subr.is_empty() {
    Value::FALSE
  } else {
    Value::str(subr)
  }
}

/// Guile's `scm-error`: throws `key` with `(subr message args data)`.
pub fn scm_error<T>(
  key: Value,
  subr: &str,
  message: &str,
  args: Value,
  data: Value,
) -> R<T> {
  throw(
    key,
    Value::list(&[subr_value(subr), Value::str(message), args, data]),
  )
}

pub fn misc<T>(subr: &str, message: &str, args: &[Value]) -> R<T> {
  scm_error(
    sym!("misc-error"),
    subr,
    message,
    Value::list(args),
    Value::FALSE,
  )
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

pub fn wrong_type_expecting<T>(
  subr: &str,
  pos: usize,
  expected: &str,
  val: Value,
) -> R<T> {
  scm_error(
    sym!("wrong-type-arg"),
    subr,
    "Wrong type argument in position ~A (expecting ~A): ~S",
    Value::list(&[Value::int(pos as i64), Value::str(expected), val]),
    Value::list(&[val]),
  )
}

pub fn out_of_range<T>(subr: &str, pos: usize, val: Value) -> R<T> {
  scm_error(
    sym!("out-of-range"),
    subr,
    "Argument ~A out of range: ~S",
    Value::list(&[Value::int(pos as i64), val]),
    Value::list(&[val]),
  )
}

/// libguile's `scm_out_of_range` from a C integer conversion, which names no
/// procedure.
pub fn value_out_of_range<T>(lo: Value, hi: Value, val: Value) -> R<T> {
  scm_error(
    sym!("out-of-range"),
    "",
    "Value out of range ~S to< ~S: ~S",
    Value::list(&[lo, hi, val]),
    Value::list(&[val]),
  )
}

/// libguile's `scm_wrong_type_arg_msg` from a C integer conversion, which
/// names no procedure.
pub fn wrong_type_no_subr<T>(expected: &str, val: Value) -> R<T> {
  scm_error(
    sym!("wrong-type-arg"),
    "",
    "Wrong type (expecting ~A): ~S",
    Value::list(&[Value::str(expected), val]),
    Value::list(&[val]),
  )
}

/// libguile's `scm_out_of_range`, which gives no argument position.
pub fn out_of_range_value<T>(subr: &str, val: Value) -> R<T> {
  scm_error(
    sym!("out-of-range"),
    subr,
    "Value out of range: ~S",
    Value::list(&[val]),
    Value::list(&[val]),
  )
}

pub fn unbound_variable<T>(symbol: Value) -> R<T> {
  scm_error(
    sym!("unbound-variable"),
    "",
    "Unbound variable: ~S",
    Value::list(&[symbol]),
    Value::FALSE,
  )
}

pub fn wrong_num_args<T>(proc: Value) -> R<T> {
  scm_error(
    sym!("wrong-number-of-args"),
    "",
    "Wrong number of arguments to ~A",
    Value::list(&[proc]),
    Value::FALSE,
  )
}

pub fn wrong_type_to_apply<T>(val: Value) -> R<T> {
  scm_error(
    sym!("wrong-type-arg"),
    "",
    "Wrong type to apply: ~S",
    Value::list(&[val]),
    Value::list(&[val]),
  )
}

pub fn numerical_overflow<T>(subr: &str) -> R<T> {
  scm_error(
    sym!("numerical-overflow"),
    subr,
    "Numerical overflow",
    Value::FALSE,
    Value::FALSE,
  )
}

pub fn syntax<T>(message: &str, form: Value) -> R<T> {
  syntax_violation(Value::FALSE, message, form, Value::FALSE)
}

/// Guile's `syntax-violation`: throws `syntax-error` with `(who message
/// source-properties form subform)`, the source properties being those
/// of the subform, or else of the form, if it has any.
pub fn syntax_violation<T>(
  who: Value,
  message: &str,
  form: Value,
  subform: Value,
) -> R<T> {
  let located = [subform, form]
    .into_iter()
    .find_map(crate::reader::source_location);
  let source = match located {
    Some(loc) => Value::list(&[
      Value::cons(sym!("filename"), loc.file),
      Value::cons(sym!("line"), Value::int(loc.line)),
      Value::cons(sym!("column"), Value::int(loc.column)),
    ]),
    None => Value::FALSE,
  };
  let strip = crate::syntax::strip;
  throw(
    sym!("syntax-error"),
    Value::list(&[
      who,
      Value::str(message),
      source,
      strip(form),
      strip(subform),
    ]),
  )
}

/// How Guile prints a `syntax-error` throw (`syntax-error-printer`).
fn describe_syntax_error(items: &[Value]) -> Option<String> {
  use crate::printer::{display_string, write_string};
  let [who, message, source, form, subform, ..] = items else {
    return None;
  };
  let message = message.as_string()?;
  let field = |name: &str| {
    source
      .list_to_vec()
      .unwrap_or_default()
      .into_iter()
      .find_map(|entry| {
        let pair = entry.as_pair()?;
        (pair.car().symbol_name() == Some(name)).then(|| pair.cdr())
      })
  };
  let location = match (field("filename"), field("line"), field("column")) {
    (Some(file), Some(line), Some(column)) if !source.is_false() => {
      let file = if file.is_false() {
        "unknown file".to_owned()
      } else {
        display_string(file)
      };
      format!(
        "{file}:{}:{}",
        line.as_fixnum().unwrap_or(0) + 1,
        display_string(column)
      )
    }
    _ => "unknown location".to_owned(),
  };
  let who = if who.is_false() {
    String::new()
  } else {
    format!("{}: ", display_string(*who))
  };
  let context = if !subform.is_false() {
    format!(
      " in subform {} of {}",
      write_string(*subform),
      write_string(*form)
    )
  } else if !form.is_false() {
    format!(" in form {}", write_string(*form))
  } else {
    String::new()
  };
  Some(format!(
    "Syntax error:\n{location}: {who}{message}{context}"
  ))
}

pub fn system<T>(subr: &str, err: &std::io::Error) -> R<T> {
  scm_error(
    sym!("system-error"),
    subr,
    "~A",
    Value::list(&[Value::str(&err.to_string())]),
    Value::list(&[Value::int(i64::from(crate::errno(err)))]),
  )
}

/// The keys for which boot-9.scm sets `scm-error-printer` as exception
/// printer; others (e.g. `numerical-overflow`) print as "Throw to key".
const SCM_ERROR_PRINTER_KEYS: &[&str] = &[
  "goops-error",
  "host-not-found",
  "misc-error",
  "no-data",
  "no-recovery",
  "null-pointer-error",
  "out-of-memory",
  "out-of-range",
  "program-error",
  "read-error",
  "regular-expression-syntax",
  "signal",
  "stack-overflow",
  "system-error",
  "try-again",
  "unbound-variable",
  "wrong-number-of-args",
  "wrong-type-arg",
];

/// Renders a caught throw the way Guile reports an uncaught error.
pub fn describe((key, args): (Value, Value)) -> String {
  use crate::printer::{display_string, write_string};
  let items = args.list_to_vec().unwrap_or_default();
  if key.symbol_name() == Some("syntax-error")
    && let Some(text) = describe_syntax_error(&items)
  {
    return text;
  }
  // boot-9.scm's `keyword-error-printer`.
  if key.symbol_name() == Some("keyword-argument-error")
    && items.len() >= 4
    && let Ok(faulty) = items[3].car()
  {
    return format!("{}: {}", display_string(items[1]), write_string(faulty));
  }
  // The `scm-error` convention: (subr message args data), for the keys
  // that boot-9.scm gives `scm-error-printer`.
  if items.len() >= 3
    && items[1].is_string()
    && key
      .symbol_name()
      .is_some_and(|k| SCM_ERROR_PRINTER_KEYS.contains(&k))
  {
    let subr = items[0];
    let message = items[1].as_string().unwrap_or_default();
    let fmt_args = items[2].list_to_vec().unwrap_or_default();
    let body =
      crate::format::simple_format(&message, &fmt_args).unwrap_or(message);
    return if subr.is_false() {
      body
    } else {
      format!("In procedure {}: {}", display_string(subr), body)
    };
  }
  format!(
    "Throw to key `{}' with args `{}'.",
    display_string(key),
    write_string(args)
  )
}
