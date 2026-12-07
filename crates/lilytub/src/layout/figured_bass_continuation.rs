//! Extender lines of figured bass (lily/figured-bass-continuation.cc).

use lilytub_scheme::{R, Value, error, prim, sym};

use crate::grob::{common_refpoint_of_array, extract_grob_set};
use crate::layout::axis_group_interface;
use crate::layout::prelude::*;

/// `Figured_bass_continuation::center_on_figures`, the Scheme callback
/// `ly:figured-bass-continuation::center-on-figures`.
pub fn center_on_figures(grob: Value) -> R {
  // Upstream does not check the argument.
  let Some(me) = Spanner::unsmob(grob) else {
    return error::misc(
      "Figured_bass_continuation::center_on_figures",
      "GNU LilyPond dereferences a null pointer for an argument that is not a spanner",
      &[],
    );
  };
  let figures = extract_grob_set(Some(me.grob()), sym!("figures"))?;
  if figures.is_empty() {
    return Ok(Value::real(0.0));
  }
  let common = common_refpoint_of_array(&figures, Some(me.grob()), Axis::Y);

  // Deviation: `Axis_group_interface::relative_group_extent` takes a
  // reference point that is not optional here.
  let Some(common_grob) = common else {
    return error::misc(
      "Figured_bass_continuation::center_on_figures",
      "the figures have no common reference point",
      &[],
    );
  };
  let ext = axis_group_interface::relative_group_extent(
    &figures,
    Some(common_grob),
    Axis::Y,
  )?;
  if ext.is_empty() {
    return Ok(Value::real(0.0));
  }
  Ok(Value::real(
    ext.center() - me.relative_coordinate(common, Axis::Y)?,
  ))
}

pub(crate) fn init() {
  prim!(
    "ly:figured-bass-continuation::center-on-figures",
    1,
    0,
    false,
    |a| center_on_figures(a[0])
  );
}
