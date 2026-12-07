//! Chord labels (lily/chord-name.cc, lily/include/chord-name.hh).

use lilytub_scheme::{R, Value, error, prim, sym};

use crate::layout::prelude::*;

/// `Chord_name::after_line_breaking`, the Scheme callback `ly:chord-name::after-line-breaking`:
/// removes a chord name that is to be visible at the begin of a line only
/// but ended up elsewhere.
pub fn after_line_breaking(smob: Value) -> R {
  // Upstream asserts that this is an item.
  let me =
    Item::unsmob(smob).expect("Chord_name::after_line_breaking: not an item");

  let s = me.get_property(sym!("begin-of-line-visible"))?;
  if to_bool(s) {
    // Upstream dereferences the column and the system unchecked.
    let Some(column) = me.get_column() else {
      return error::misc(
        "Chord_name::after_line_breaking",
        "chord name ~a has no column",
        &[Value::string(me.name())],
      );
    };
    let Some(system) = me.get_system()? else {
      return error::misc(
        "Chord_name::after_line_breaking",
        "chord name ~a has no system",
        &[Value::string(me.name())],
      );
    };
    // Quirk: unsigned arithmetic; a column left of the system's
    // first one wraps around to a large number.
    if column
      .get_rank()
      .wrapping_sub(system.spanned_column_rank_interval()?.at(LEFT))
      > 1
    {
      me.suicide();
    }
  }
  Ok(Value::UNSPECIFIED)
}

pub(crate) fn init() {
  prim!("ly:chord-name::after-line-breaking", 1, 0, false, |a| {
    after_line_breaking(a[0])
  });
}
