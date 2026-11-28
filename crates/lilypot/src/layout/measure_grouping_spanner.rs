//! Brackets and triangles over groups of beats
//! (lily/measure-grouping-spanner.cc, lily/include/measure-grouping-spanner.hh).

use lilypot_scheme::{R, Value, error, prim, sym};

use crate::grob::robust_relative_extent;
use crate::layout::prelude::*;
use crate::layout::staff_symbol_referencer;
use crate::stencil::{bracket, triangle};

fn null_dereference<T>(what: &str) -> R<T> {
    error::misc("Measure_grouping::print", "GNU LilyPond dereferences a null pointer for ~a", &[Value::str(what)])
}

/// `Measure_grouping::print`, the Scheme callback `ly:measure-grouping::print`.
pub fn print(grob: Value) -> R {
    // Upstream does not check the argument.
    let Some(me) = Spanner::unsmob(grob) else {
        return null_dereference("an argument that is not a spanner");
    };

    let which = me.get_property(sym!("style"))?;
    let height = me.get_property_real(sym!("height"), 1.0)?;

    let t = staff_symbol_referencer::line_thickness(me.grob())? * me.get_property_real(sym!("thickness"), 1.0)?;

    let lb = me.get_bound(LEFT)?;
    let rb = me.get_bound(RIGHT)?;
    let (Some(lb), Some(rb)) = (lb, rb) else {
        return null_dereference("a missing bound");
    };
    let common = lb.common_refpoint(Some(rb.grob()), Axis::X);

    let right_point = robust_relative_extent(rb.grob(), common, Axis::X)?.center();
    let left_point = lb.relative_coordinate(common, Axis::X)?;

    let iv = Interval::new(left_point, right_point);
    let mut m = Stencil::default();

    if which == sym!("bracket") {
        m = bracket(Axis::X, iv, t, -height, t);
    } else if which == sym!("triangle") {
        m = triangle(iv, t, height);
    }

    m.align_to(Axis::Y, DOWN.sign())?;
    m.translate_axis(-me.relative_coordinate(common, Axis::X)?, Axis::X)?;
    Ok(m.to_value())
}

pub(crate) fn init() {
    prim!("ly:measure-grouping::print", 1, 0, false, |a| print(a[0]));
}
