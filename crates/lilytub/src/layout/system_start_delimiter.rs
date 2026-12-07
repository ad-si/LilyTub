//! The brace, bracket or bar in front of a system
//! (lily/system-start-delimiter.cc, lily/include/system-start-delimiter.hh).

use lilytub_scheme::{R, Value, error, prim, sym};

use crate::dimensions::POINT_CONSTANT;
use crate::font::text_interface;
use crate::grob::{common_refpoint_of_array, extract_grob_set};
use crate::layout::prelude::*;
use crate::layout::{font_interface, line_interface, staff_symbol_referencer};
use crate::stencil::{filled_box, round_filled_box};

/// The layout of a grob, which upstream dereferences without a check.
fn layout_of(me: &'static Grob, function: &str) -> R<&'static OutputDef> {
  match me.layout() {
    Some(layout) => Ok(layout),
    None => error::misc(
      function,
      "grob ~a has no layout (it was not typeset in a system)",
      &[Value::string(me.name())],
    ),
  }
}

/// `System_start_delimiter::try_collapse`: `static void try_collapse (Grob *)`
///
/// Declared in the header, but defined nowhere upstream.
pub fn try_collapse(me: &'static Grob) -> R<()> {
  let _ = me;
  unported("System_start_delimiter::try_collapse")
}

/// `System_start_delimiter::staff_bracket`: `static Stencil staff_bracket (Grob *, Real)`
pub fn staff_bracket(me: &'static Grob, height: f64) -> R<Stencil> {
  let fm = font_interface::get_default_font(me)?.expect("font");

  let tips = Drul::new(
    fm.find_by_name("brackettips.down"),
    fm.find_by_name("brackettips.up"),
  );

  let thickness = me.get_property_real(sym!("thickness"), 0.25)?;

  let overlap = 0.1 * thickness;

  let bracket_line_extents = Box::new(
    Interval::new(0.0, thickness),
    Interval::new(-1.0, 1.0) * (height / 2.0 + overlap),
  );

  let mut bracket = filled_box(bracket_line_extents);
  for d in [DOWN, UP] {
    bracket.add_at_edge(Axis::Y, d, &tips[d], -overlap)?;
  }

  // The reference for positioning the delimiter horizontally is the
  // bracket line, not the right edge of the tips.  Vertically the tips
  // count, for correct bounding boxes in the EPS backend.  So the X
  // dimensions come from the line, the Y dimensions from the whole.
  let bracket_extents =
    Box::new(bracket_line_extents[Axis::X], bracket.extent(Axis::Y));
  bracket = Stencil::new(bracket_extents, bracket.expr());

  bracket.translate_axis(-0.8, Axis::X)?;

  Ok(bracket)
}

/// `System_start_delimiter::old_staff_bracket`: `static Stencil old_staff_bracket (Grob *, Real)`
///
/// Declared in the header, but defined nowhere upstream.
pub fn old_staff_bracket(me: &'static Grob, arg2: f64) -> R<Stencil> {
  let _ = (me, arg2);
  unported("System_start_delimiter::old_staff_bracket")
}

/// `System_start_delimiter::staff_brace`: `static Stencil staff_brace (Grob *, Real)`
pub fn staff_brace(me: &'static Grob, y: f64) -> R<Stencil> {
  let output_scale_scm = layout_of(me, "System_start_delimiter::staff_brace")?
    .lookup_variable(sym!("output-scale"));
  let output_scale = match output_scale_scm.and_then(number::to_f64) {
    Some(scale) => scale,
    None => {
      return error::wrong_type(
        "",
        1,
        output_scale_scm.unwrap_or(Value::UNDEFINED),
      );
    }
  };
  let mkup = apply(
    lily!("make-left-brace-markup"),
    &[Value::real(y * output_scale / POINT_CONSTANT)],
  )?;
  let mut stil = text_interface::grob_interpret_markup(me, mkup)?;
  stil.align_to(Axis::X, 0.0)?;
  stil.translate_axis(-0.2, Axis::X)?;
  Ok(stil)
}

/// `System_start_delimiter::simple_bar`: `static Stencil simple_bar (Grob *, Real)`
pub fn simple_bar(me: &'static Grob, h: f64) -> R<Stencil> {
  let lt = layout_of(me, "System_start_delimiter::simple_bar")?
    .get_dimension(sym!("line-thickness"))?;
  let w = lt * me.get_property_real(sym!("thickness"), 1.0)?;
  Ok(round_filled_box(
    Box::new(Interval::new(0.0, w), Interval::new(-h / 2.0, h / 2.0)),
    lt,
  ))
}

/// `System_start_delimiter::line_bracket`: `static Stencil line_bracket (Grob *, Real)`
pub fn line_bracket(me: &'static Grob, height: f64) -> R<Stencil> {
  let thick = layout_of(me, "System_start_delimiter::line_bracket")?
    .get_dimension(sym!("line-thickness"))?
    * me.get_property_real(sym!("thickness"), 1.0)?;
  let w = 0.8;

  let tip1 = line_interface::make_line(
    thick,
    Offset::new(0.0, -height / 2.0),
    Offset::new(w, -height / 2.0),
  )?;
  let tip2 = line_interface::make_line(
    thick,
    Offset::new(0.0, height / 2.0),
    Offset::new(w, height / 2.0),
  )?;
  let mut vline = line_interface::make_line(
    thick,
    Offset::new(0.0, -height / 2.0),
    Offset::new(0.0, height / 2.0),
  )?;

  vline.add_stencil(&tip1);
  vline.add_stencil(&tip2);
  vline.translate_axis(-w, Axis::X)?;
  Ok(vline)
}

/// `System_start_delimiter::print`, the Scheme callback `ly:system-start-delimiter::print`.
pub fn print(smob: Value) -> R {
  // Upstream does not check the argument.
  let Some(me) = Spanner::unsmob(smob) else {
    return error::misc(
      "System_start_delimiter::print",
      "not a spanner: ~s",
      &[smob],
    );
  };
  let me_grob = me.grob();
  let elts = extract_grob_set(Some(me_grob), sym!("elements"))?;
  let common = common_refpoint_of_array(&elts, Some(me_grob), Axis::Y);

  let mut ext = Interval::EMPTY;
  let mut staffspace = 1.0;
  for elt in elts.iter().rev() {
    if let Some(sp) = elt.as_spanner()
      && sp.get_bound(LEFT)? == me.get_bound(LEFT)?
    {
      let dims = sp.extent(common, Axis::Y)?;
      if !dims.is_empty() {
        ext.unite(dims);
        staffspace = staff_symbol_referencer::staff_space(sp.grob())?;
      }
    }
  }

  let glyph_sym = me_grob.get_property(sym!("style"))?;
  let len = ext.length();

  // The collapse height is in multiples of the staff space.
  if ext.is_empty()
    || me_grob.get_property_real(sym!("collapse-height"), 0.0)?
      >= len / staffspace
  {
    me_grob.suicide();
    return Ok(Value::UNSPECIFIED);
  }

  let mut m = Stencil::default();
  if glyph_sym == sym!("bracket") {
    m = staff_bracket(me_grob, len)?;
  } else if glyph_sym == sym!("brace") {
    m = staff_brace(me_grob, len)?;
  } else if glyph_sym == sym!("bar-line") {
    m = simple_bar(me_grob, len)?;
  } else if glyph_sym == sym!("line-bracket") {
    m = line_bracket(me_grob, len)?;
  }

  m.translate_axis(ext.center(), Axis::Y)?;
  Ok(m.to_value())
}

pub(crate) fn init() {
  prim!("ly:system-start-delimiter::print", 1, 0, false, |a| print(
    a[0]
  ));
}
