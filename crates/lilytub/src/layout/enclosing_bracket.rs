//! Brackets alongside bass figures (lily/enclosing-bracket.cc): the class
//! `Enclosing_bracket`.

use lilytub_scheme::{R, Value, error, prim, sym};

use crate::grob::{common_refpoint_of_array, extract_grob_set};
use crate::layout::prelude::*;
use crate::layout::{axis_group_interface, bracket};

/// Deviation: the reference point of
/// `Axis_group_interface::relative_group_extent` is not optional here.
fn no_common_refpoint<T>(function: &str, me: &Grob) -> R<T> {
  error::misc(
    function,
    "the elements of bracket ~a have no common reference point",
    &[Value::string(me.name())],
  )
}

/// `Enclosing_bracket::width`, the Scheme callback `ly:enclosing-bracket::width`.
pub fn width(grob: Value) -> R {
  let me = assert_smob::<Grob>("width", 1, grob, "Grob")?;
  let elements = extract_grob_set(Some(me), sym!("elements"))?;
  if elements.is_empty() {
    me.suicide();
    return Ok(Value::NIL);
  }

  let common_x = common_refpoint_of_array(&elements, Some(me), Axis::X);
  let Some(common_x_grob) = common_x else {
    return no_common_refpoint("Enclosing_bracket::width", me);
  };
  let mut xext = axis_group_interface::relative_group_extent(
    &elements,
    Some(common_x_grob),
    Axis::X,
  )?;

  let mut left_br = bracket::make_axis_constrained_bracket(
    me,
    10.0,
    Axis::Y,
    LEFT,
    Interval::EMPTY,
  )?;
  // Quirk: the right bracket is made with `LEFT` too.
  let mut right_br = bracket::make_axis_constrained_bracket(
    me,
    10.0,
    Axis::Y,
    LEFT,
    Interval::EMPTY,
  )?;

  xext.widen(me.get_property_real(sym!("padding"), 0.25)?);
  left_br.translate_axis(xext.at(LEFT), Axis::X)?;
  right_br.translate_axis(xext.at(RIGHT), Axis::X)?;

  left_br.add_stencil(&right_br);
  left_br
    .translate_axis(-me.relative_coordinate(common_x, Axis::X)?, Axis::X)?;

  Ok(left_br.extent(Axis::X).to_value())
}

/// `Enclosing_bracket::print`, the Scheme callback `ly:enclosing-bracket::print`.
pub fn print(grob: Value) -> R {
  let me = assert_smob::<Grob>("print", 1, grob, "Grob")?;
  let elements = extract_grob_set(Some(me), sym!("elements"))?;
  if elements.is_empty() {
    me.suicide();
    return Ok(Value::NIL);
  }

  let common_x = common_refpoint_of_array(&elements, Some(me), Axis::X);
  let Some(common_x_grob) = common_x else {
    return no_common_refpoint("Enclosing_bracket::print", me);
  };
  let mut xext = axis_group_interface::relative_group_extent(
    &elements,
    Some(common_x_grob),
    Axis::X,
  )?;
  if xext.is_empty() {
    me.programming_error("elements have no X extent.");
    xext = Interval::new(0.0, 0.0);
  }

  let mut left_br =
    bracket::make_enclosing_bracket(me, me, elements.to_vec(), Axis::Y, LEFT)?;
  let mut right_br = bracket::make_enclosing_bracket(
    me,
    me,
    elements.into_vec(),
    Axis::Y,
    RIGHT,
  )?;

  xext.widen(me.get_property_real(sym!("padding"), 0.25)?);
  left_br.translate_axis(xext.at(LEFT), Axis::X)?;
  right_br.translate_axis(xext.at(RIGHT), Axis::X)?;

  left_br.add_stencil(&right_br);
  left_br
    .translate_axis(-me.relative_coordinate(common_x, Axis::X)?, Axis::X)?;

  Ok(left_br.to_value())
}

pub(crate) fn init() {
  prim!("ly:enclosing-bracket::width", 1, 0, false, |a| width(a[0]));
  prim!("ly:enclosing-bracket::print", 1, 0, false, |a| print(a[0]));
}
