//! Volta brackets with their numbers (lily/volta-bracket.cc,
//! lily/include/volta-bracket.hh).

use lilytub_scheme::{R, Value, error, prim, sym};

use crate::font::text_interface;
use crate::grob::add_bound_item;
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

/// `Volta_bracket_interface::print`, the Scheme callback `ly:volta-bracket-interface::print`.
pub fn print(smob: Value) -> R {
  const FUNCTION: &str = "Volta_bracket_interface::print";
  // Upstream does not check the argument.
  let Some(me) = Spanner::unsmob(smob) else {
    return null_dereference(FUNCTION, "an argument that is not a spanner");
  };
  let me_grob = me.grob();
  let orig_span = me.original();
  let broken_first_bracket =
    orig_span.is_some_and(|orig| orig.broken_intos().first() == Some(&me));

  let Some(bound) = me.get_bound(LEFT)? else {
    return null_dereference(FUNCTION, "the left bound");
  };

  // A volta bracket that appears after a line break starts after the
  // prefatory matter.  Otherwise it is attached to the bar line, which
  // is moved to the right, and the left edge needs no compensation.
  let mut left = 0.0;
  if bound.break_status_dir() == RIGHT {
    let Some(pc) = bound.get_column() else {
      return null_dereference(FUNCTION, "the column of the left bound");
    };
    // `break_align_width` is relative to the X parent of the column.
    left = PaperColumn::break_align_width(pc.grob(), sym!("break-alignment"))?
      .at(RIGHT)
      - bound.relative_coordinate(pc.get_x_parent(), Axis::X)?;
  }

  modify_edge_height(me)?;
  if !me.is_live() {
    return Ok(Value::NIL);
  }

  let mut edge_height = Drul::<f64>::from_value(
    me.get_property(sym!("edge-height"))?,
    Drul::new(2.0, 2.0),
  );
  let flare = Drul::<f64>::from_value(
    me.get_property(sym!("bracket-flare"))?,
    Drul::new(0.0, 0.0),
  );
  let shorten = Drul::<f64>::from_value(
    me.get_property(sym!("shorten-pair"))?,
    Drul::new(0.0, 0.0),
  );

  edge_height.scale(-get_grob_direction(me_grob)?.sign());

  let start = Offset::new(me.spanner_length()? - left, 0.0);

  let mut total = bracket::make_bracket(
    me_grob,
    Axis::Y,
    start,
    edge_height,
    Interval::EMPTY,
    flare,
    shorten,
  )?;

  if orig_span.is_none() || broken_first_bracket {
    let text = me.get_property(sym!("text"))?;
    let offset = me.get_property_offset(
      sym!("volta-number-offset"),
      Offset::new(1.0, -0.5),
    )?;

    let mut num = text_interface::grob_interpret_markup(me_grob, text)?;
    num.align_to(Axis::Y, UP.sign())?;
    num.translate_axis(offset.y, Axis::Y)?;
    total.add_at_edge(
      Axis::X,
      LEFT,
      &num,
      -num.extent(Axis::X).length() - offset.x,
    )?;
  }

  total.translate_axis(left, Axis::X)?;
  Ok(total.to_value())
}

/// `Volta_bracket_interface::modify_edge_height`: `static void modify_edge_height (Spanner *)`
pub fn modify_edge_height(me: Spanner) -> R<()> {
  let orig_span = me.original();

  let broken_first_bracket =
    orig_span.is_some_and(|orig| orig.broken_intos().first() == Some(&me));
  let broken_last_bracket =
    orig_span.is_some_and(|orig| orig.broken_intos().last() == Some(&me));
  let no_vertical_start = orig_span.is_some() && !broken_first_bracket;
  let no_vertical_end = orig_span.is_some() && !broken_last_bracket;

  if no_vertical_end || no_vertical_start {
    let mut edge_height = Drul::<f64>::from_value(
      me.get_property(sym!("edge-height"))?,
      Drul::new(2.0, 2.0),
    );
    if no_vertical_start {
      edge_height[LEFT] = 0.0;
    }

    if no_vertical_end {
      edge_height[RIGHT] = 0.0;
    }

    me.set_property(
      sym!("edge-height"),
      Value::cons(
        Value::real(edge_height[LEFT]),
        Value::real(edge_height[RIGHT]),
      ),
    )?;
  }

  // Quirk: this condition can never hold.
  if broken_last_bracket
    && no_vertical_end
    && no_vertical_start
    && !broken_first_bracket
  {
    me.suicide();
  }
  Ok(())
}

/// `Volta_bracket_interface::add_bar`: `static void add_bar (Spanner *me, Item *bar, Direction d)`
pub fn add_bar(me: Spanner, bar: Item, d: Direction) -> R<()> {
  let bars = if d == LEFT {
    sym!("bars-left")
  } else {
    sym!("bars-right")
  };
  pointer_group_interface::add_grob(me.grob(), bars, bar.grob())?;
  add_bound_item(me, bar.grob())
}

pub(crate) fn init() {
  prim!("ly:volta-bracket-interface::print", 1, 0, false, |a| print(
    a[0]
  ));
}
