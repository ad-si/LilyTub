//! The bracket of the piano pedal (lily/piano-pedal-bracket.cc): the class
//! `Piano_pedal_bracket`.

use lilytub_scheme::{R, Value, error, prim, sym};

use crate::grob::robust_relative_extent;
use crate::layout::prelude::*;
use crate::layout::{axis_group_interface, bracket};

/// The error for a situation in which upstream dereferences a null pointer.
fn null_dereference<T>(function: &str, what: &str) -> R<T> {
  error::misc(
    function,
    "~a: GNU LilyPond dereferences a null pointer for ~a",
    &[Value::str(function), Value::str(what)],
  )
}

/// `Piano_pedal_bracket::print`, the Scheme callback `ly:piano-pedal-bracket::print`.
pub fn print(smob: Value) -> R {
  const FUNCTION: &str = "Piano_pedal_bracket::print";
  // Upstream does not check the argument.
  let Some(me) = Spanner::unsmob(smob) else {
    return null_dereference(FUNCTION, "an argument that is not a spanner");
  };
  let me_grob = me.grob();
  let orig = me.original();

  let mut height = Drul::<f64>::from_value(
    me.get_property(sym!("edge-height"))?,
    Drul::new(0.0, 0.0),
  );
  let shorten = Drul::<f64>::from_value(
    me.get_property(sym!("shorten-pair"))?,
    Drul::new(0.0, 0.0),
  );
  let mut flare = Drul::<f64>::from_value(
    me.get_property(sym!("bracket-flare"))?,
    Drul::new(0.0, 0.0),
  );
  let mut broken = Drul::new(false, false);

  let [left_bound, right_bound] = me.get_bounds()?;
  let Some(left_bound) = left_bound else {
    return null_dereference(FUNCTION, "the left bound");
  };
  let mut common =
    left_bound.common_refpoint(right_bound.map(Item::grob), Axis::X);
  let textbit = Grob::unsmob(me.get_object(sym!("pedal-text"))?);

  if let Some(textbit) = textbit {
    let Some(c) = common else {
      return null_dereference(
        FUNCTION,
        "the common X reference point of the bounds",
      );
    };
    common = c.common_refpoint(Some(textbit), Axis::X);
  }

  let Some(right_bound) = right_bound else {
    return null_dereference(FUNCTION, "the right bound");
  };
  let bounds = Drul::new(left_bound, right_bound);

  let mut span_points = Interval::new(0.0, 0.0);
  for d in [LEFT, RIGHT] {
    let b = bounds[d];
    broken[d] = b.break_status_dir() != CENTER;
    if broken[d] {
      if let Some(orig) = orig
        && ((d == RIGHT
          && me.get_break_index() != orig.broken_intos().len().wrapping_sub(1))
          || (d == LEFT && me.get_break_index() != 0))
      {
        height[d] = 0.0;
      } else {
        flare[d] = 0.0;
      }

      // Deviation: the reference point of
      // `Axis_group_interface::generic_bound_extent` is not optional here.
      let Some(common_grob) = common else {
        return null_dereference(
          FUNCTION,
          "the common X reference point of the bounds",
        );
      };
      *span_points.at_mut(d) = axis_group_interface::generic_bound_extent(
        b.grob(),
        Some(common_grob),
        Axis::X,
      )?
      .at(RIGHT);
    } else {
      *span_points.at_mut(d) = b.relative_coordinate(common, Axis::X)?;
    }
  }

  // For pedals of the mixed style, i.e. a bracket preceded by text
  // (Ped._____|), the bracket is shortened by the extent of the text grob.
  if let Some(textbit) = textbit {
    height[LEFT] = 0.0;

    let padding = me.get_property_real(sym!("bound-padding"), 0.0)?;

    *span_points.at_mut(LEFT) =
      padding + robust_relative_extent(textbit, common, Axis::X)?.at(RIGHT);
  }

  let mut m = Stencil::default();
  if !span_points.is_empty() && span_points.length() > 0.001 {
    m = bracket::make_bracket(
      me_grob,
      Axis::Y,
      Offset::new(span_points.length(), 0.0),
      height,
      Interval::EMPTY,
      flare,
      shorten,
    )?;
  }
  m.translate_axis(
    span_points.at(LEFT) - me.relative_coordinate(common, Axis::X)?,
    Axis::X,
  )?;
  Ok(m.to_value())
}

pub(crate) fn init() {
  prim!("ly:piano-pedal-bracket::print", 1, 0, false, |a| print(
    a[0]
  ));
}
