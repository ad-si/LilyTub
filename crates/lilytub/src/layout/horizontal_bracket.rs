//! Horizontal brackets encompassing notes (lily/horizontal-bracket.cc,
//! lily/include/horizontal-bracket.hh).

use lilytub_scheme::{R, Value, error, prim, sym};

use crate::grob::extract_grob_set;
use crate::layout::bracket;
use crate::layout::directional_element_interface::get_grob_direction;
use crate::layout::prelude::*;

/// The error for a situation in which upstream dereferences a null pointer.
fn null_dereference<T>(function: &str, what: &str) -> R<T> {
  error::misc(
    function,
    "~a: GNU LilyPond dereferences a null pointer for ~a",
    &[Value::str(function), Value::str(what)],
  )
}

/// `Horizontal_bracket::print`, the Scheme callback `ly:horizontal-bracket::print`.
pub fn print(smob: Value) -> R {
  const FUNCTION: &str = "Horizontal_bracket::print";
  // Upstream does not check the argument.
  let Some(me) = Spanner::unsmob(smob) else {
    return null_dereference(FUNCTION, "an argument that is not a spanner");
  };
  let me_grob = me.grob();
  let gs = extract_grob_set(Some(me_grob), sym!("columns"))?;

  let mut enclosed = gs.clone();
  if gs.is_empty() {
    me.suicide();
    return Ok(Value::NIL);
  }

  for d in [LEFT, RIGHT] {
    let Some(b) = me.get_bound(d)? else {
      return null_dereference(FUNCTION, "a bound");
    };
    if b.break_status_dir() != CENTER {
      enclosed.push(b.grob());
    }
  }

  let b = bracket::make_enclosing_bracket(
    me_grob,
    me_grob,
    enclosed.into_vec(),
    Axis::X,
    get_grob_direction(me_grob)?,
  )?;
  Ok(b.to_value())
}

pub(crate) fn init() {
  prim!("ly:horizontal-bracket::print", 1, 0, false, |a| print(a[0]));
}
