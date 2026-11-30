//! Lines spanned between grid points (lily/grid-line-interface.cc,
//! lily/include/grid-line-interface.hh).

use lilytub_scheme::{R, Value, prim, sym};

use crate::grob::{common_refpoint_of_array, extract_grob_set};
use crate::layout::axis_group_interface::null_dereference;
use crate::layout::prelude::*;
use crate::stencil::filled_box;

/// `me->layout ()->get_dimension (ly_symbol2scm ("line-thickness"))`
fn staff_line_thickness(me: &'static Grob, function: &str) -> R<f64> {
    match me.layout() {
        Some(layout) => Ok(layout.get_dimension(sym!("line-thickness"))?),
        None => null_dereference(function, "the layout of a grob"),
    }
}

/// `Grid_line_interface::print`, the Scheme callback `ly:grid-line-interface::print`.
pub fn print(smobbed_me: Value) -> R {
    let me = assert_smob::<Grob>("print", 1, smobbed_me, "Grob")?;

    let elts = extract_grob_set(Some(me), sym!("elements"))?;
    let refp = common_refpoint_of_array(&elts, Some(me), Axis::Y);
    let mut iv = Interval::EMPTY;

    for point in &elts {
        iv.unite(point.extent(refp, Axis::Y)?);
    }

    if iv.is_empty() {
        me.suicide();
        return Ok(Value::NIL);
    }

    let staffline = staff_line_thickness(me, "Grid_line_interface::print")?;
    let thick = me.get_property_real(sym!("thickness"), 1.0)? * staffline;

    let iv = iv + -me.relative_coordinate(refp, Axis::Y)?;
    let st = filled_box(Box::new(Interval::new(0.0, thick), iv));

    Ok(st.to_value())
}

/// `Grid_line_interface::width`, the Scheme callback `ly:grid-line-interface::width`.
pub fn width(smob: Value) -> R {
    let me = assert_smob::<Grob>("width", 1, smob, "Grob")?;

    let staffline = staff_line_thickness(me, "Grid_line_interface::width")?;
    let thick = me.get_property_real(sym!("thickness"), 1.0)? * staffline;

    Ok(Interval::new(0.0, thick).to_value())
}

/// `Grid_line_interface::add_grid_point`
pub fn add_grid_point(me: &'static Grob, b: &'static Grob) -> R<()> {
    pointer_group_interface::add_grob(me, sym!("elements"), b)
}

pub(crate) fn init() {
    prim!("ly:grid-line-interface::print", 1, 0, false, |a| print(a[0]));
    prim!("ly:grid-line-interface::width", 1, 0, false, |a| width(a[0]));
}
