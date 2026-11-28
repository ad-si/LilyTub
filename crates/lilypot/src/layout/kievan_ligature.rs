//! Kievan ligatures (lily/kievan-ligature.cc, lily/include/kievan-ligature.hh).

use lilypot_scheme::{R, Value, prim};

/// `Kievan_ligature::print`, the Scheme callback `ly:kievan-ligature::print`:
/// the ligature itself draws nothing.
pub fn print(_smob: Value) -> R {
    Ok(Value::NIL)
}

pub(crate) fn init() {
    prim!("ly:kievan-ligature::print", 1, 0, false, |a| print(a[0]));
}
