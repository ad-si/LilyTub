//! Built-in procedures.

use crate::error::{self, R};
use crate::value::{Object, Value};
use crate::{eval, number};

pub mod array;
pub mod charset;
pub mod control;
pub mod list;
pub mod numeric;
pub mod popen;
pub mod pretty;
pub mod regex;
pub mod sort;
pub mod strftime;
pub mod string;
pub mod system;

/// A Rust closure callable from Scheme.
/// The Rust closure behind a native procedure.
pub type NativeClosure = Box<dyn Fn(&[Value]) -> R>;

pub struct NativeFn {
    pub name: &'static str,
    pub func: NativeClosure,
}

impl Object for NativeFn {
    fn type_name(&self) -> &'static str {
        "procedure"
    }
    fn print(&self, out: &mut String, _write: bool) {
        out.push_str("#<procedure ");
        out.push_str(self.name);
        out.push('>');
    }
    fn apply(&self, _this: Value, args: &[Value]) -> Option<R> {
        Some((self.func)(args))
    }
    fn is_procedure(&self) -> bool {
        true
    }
}

/// Wraps a Rust closure as a Scheme procedure.
pub fn native(name: &'static str, func: impl Fn(&[Value]) -> R + 'static) -> Value {
    Value::foreign(NativeFn { name, func: Box::new(func) })
}

pub fn int_arg(subr: &str, pos: usize, v: Value) -> R<i64> {
    match number::to_i64(v) {
        Some(n) => Ok(n),
        None => error::wrong_type_expecting(subr, pos, "exact integer", v),
    }
}

/// A non-negative index no greater than `max`.
pub fn index_arg(subr: &str, pos: usize, v: Value, max: usize) -> R<usize> {
    match v.as_fixnum() {
        Some(n) if n >= 0 && n as usize <= max => Ok(n as usize),
        Some(_) => error::out_of_range(subr, pos, v),
        None => error::wrong_type_expecting(subr, pos, "exact integer", v),
    }
}

pub fn real_arg(subr: &str, pos: usize, v: Value) -> R<f64> {
    match number::to_f64(v) {
        Some(f) => Ok(f),
        None => error::wrong_type_expecting(subr, pos, "real number", v),
    }
}

pub fn string_arg(subr: &str, pos: usize, v: Value) -> R<String> {
    match v.as_string() {
        Some(s) => Ok(s),
        None => error::wrong_type_expecting(subr, pos, "string", v),
    }
}

pub fn symbol_arg(subr: &str, pos: usize, v: Value) -> R<&'static str> {
    match v.symbol_name() {
        Some(s) => Ok(s),
        None => error::wrong_type_expecting(subr, pos, "symbol", v),
    }
}

pub fn char_arg(subr: &str, pos: usize, v: Value) -> R<char> {
    match v.as_char() {
        Some(c) => Ok(c),
        None => error::wrong_type_expecting(subr, pos, "character", v),
    }
}

pub fn list_arg(subr: &str, pos: usize, v: Value) -> R<Vec<Value>> {
    match v.list_to_vec() {
        Some(items) => Ok(items),
        None => error::wrong_type_expecting(subr, pos, "list", v),
    }
}

pub fn proc_arg(subr: &str, pos: usize, v: Value) -> R<Value> {
    if v.is_procedure() { Ok(v) } else { error::wrong_type_expecting(subr, pos, "procedure", v) }
}

/// Optional argument: absent, or explicitly unspecified.
pub fn opt_arg(args: &[Value], idx: usize) -> Option<Value> {
    args.get(idx).copied().filter(|v| !v.is_undefined())
}

pub(crate) fn init() {
    control::init();
    list::init();
    sort::init();
    numeric::init();
    string::init();
    system::init();
    popen::init();
    array::init();
    charset::init();
    regex::init();
    pretty::init();
}

/// Definitions that are most naturally written in Scheme itself.
pub(crate) fn init_scheme_prelude() {
    let saved = crate::module::set_current_module(crate::module::core_module());
    if eval::eval_str(include_str!("prelude.scm")).is_err() {
        panic!("error in Scheme prelude: {}", crate::report_error());
    }
    crate::module::set_current_module(saved);
}
