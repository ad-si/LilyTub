//! Repeats that look like percent signs (lily/percent-repeat-interface.cc;
//! the class has no header upstream).

use lilytub_scheme::{R, Value, error, prim, sym};

use crate::layout::prelude::*;
use crate::layout::{font_interface, staff_symbol_referencer};
use crate::stencil::repeat_slash;

/// `Percent_repeat_interface::brew_slash`: `static Stencil brew_slash (Grob *, int)`
pub fn brew_slash(me: &'static Grob, count: i32) -> R<Stencil> {
  // Everything scales with the staff space; the thickness does not
  // scale with the line thickness, which serves to keep thin lines from
  // getting too thin at small staff sizes and is not always proportional
  // to the staff space.  Percent repeat signs have the same proportions
  // at all staff sizes.
  let staff_space = staff_symbol_referencer::staff_space(me)?;
  let slope = me.get_property_real(sym!("slope"), 1.0)?;
  let wid = 2.0 / slope * staff_space;
  let thick = me.get_property_real(sym!("thickness"), 1.0)? * staff_space;
  let slash = repeat_slash(wid, slope, thick);
  let mut m = slash;

  let slash_neg_kern =
    me.get_property_real(sym!("slash-negative-kern"), 1.6)? * staff_space;
  // Quirk: `for (int i = count - 1; i--;)` only ends at once for a
  // count of at least one.
  let mut i = count.wrapping_sub(1);
  while i != 0 {
    i = i.wrapping_sub(1);
    m.add_at_edge(Axis::X, RIGHT, &slash, -slash_neg_kern)?;
  }

  m.align_to(Axis::Y, 0.0)?;
  Ok(m)
}

/// `Percent_repeat_interface::x_percent`: `static Stencil x_percent (Grob *, int)`
pub fn x_percent(me: &'static Grob, count: i32) -> R<Stencil> {
  let staff_space = staff_symbol_referencer::staff_space(me)?;
  let mut m = brew_slash(me, count)?;

  let dot_neg_kern =
    me.get_property_real(sym!("dot-negative-kern"), 0.75)? * staff_space;

  let mut d1 = font_interface::get_default_font(me)?
    .expect("font")
    .find_by_name("dots.dot");
  let mut d2 = d1;
  d1.translate_axis(0.5 * staff_space, Axis::Y)?;
  d2.translate_axis(-0.5 * staff_space, Axis::Y)?;

  m.add_at_edge(Axis::X, LEFT, &d1, -dot_neg_kern)?;
  m.add_at_edge(Axis::X, RIGHT, &d2, -dot_neg_kern)?;
  Ok(m)
}

/// `Percent_repeat_interface::percent`, the Scheme callback `ly:percent-repeat-interface::percent`.
pub fn percent(grob: Value) -> R {
  let me = assert_smob::<Grob>("percent", 1, grob, "Grob")?;
  let m = x_percent(me, 1)?;
  Ok(m.to_value())
}

/// `Percent_repeat_interface::double_percent`, the Scheme callback `ly:percent-repeat-interface::double-percent`.
pub fn double_percent(grob: Value) -> R {
  let me = assert_smob::<Grob>("double_percent", 1, grob, "Grob")?;
  let mut m = x_percent(me, 2)?;
  m.align_to(Axis::X, 0.0)?;
  Ok(m.to_value())
}

/// `Percent_repeat_interface::beat_slash`, the Scheme callback `ly:percent-repeat-interface::beat-slash`.
pub fn beat_slash(grob: Value) -> R {
  let me = assert_smob::<Grob>("beat_slash", 1, grob, "Grob")?;
  // Upstream dereferences the cause unchecked.
  let Some(cause) = me.event_cause()? else {
    return error::misc(
      "Percent_repeat_interface::beat_slash",
      "grob ~a has no event cause",
      &[Value::string(me.name())],
    );
  };
  let count = cause
    .get_property(sym!("slash-count"))
    .as_fixnum()
    .and_then(|n| i32::try_from(n).ok())
    .unwrap_or(1);

  let m = if count == 0 {
    x_percent(me, 2)?
  } else {
    brew_slash(me, count)?
  };

  Ok(m.to_value())
}

pub(crate) fn init() {
  prim!(
    "ly:percent-repeat-interface::beat-slash",
    1,
    0,
    false,
    |a| beat_slash(a[0])
  );
  prim!("ly:percent-repeat-interface::percent", 1, 0, false, |a| {
    percent(a[0])
  });
  prim!(
    "ly:percent-repeat-interface::double-percent",
    1,
    0,
    false,
    |a| double_percent(a[0])
  );
}
