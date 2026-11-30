//! The line that shows the length of a melisma (lily/lyric-extender.cc,
//! lily/include/lyric-extender.hh).

use lilytub_scheme::{R, Value, error, prim, sym};

use crate::grob::{common_refpoint_of_array, extract_grob_set, robust_relative_extent};
use crate::layout::line_interface::{std_max, std_min};
use crate::layout::prelude::*;
use crate::stencil::round_filled_box;

fn null_dereference<T>(what: &str) -> R<T> {
    error::misc("Lyric_extender::print", "GNU LilyPond dereferences a null pointer for ~a", &[Value::str(what)])
}

/// `Lyric_extender::print`, the Scheme callback `ly:lyric-extender::print`.
pub fn print(smob: Value) -> R {
    // Upstream does not check the argument.
    let Some(me) = Spanner::unsmob(smob) else {
        return null_dereference("an argument that is not a spanner");
    };
    let Some(left_edge) = me.get_bound(LEFT)? else {
        return null_dereference("a missing left bound");
    };
    let right_text = Item::unsmob(me.get_object(sym!("next"))?);

    let mut common = Some(left_edge.grob());
    if let Some(right_text) = right_text {
        common = left_edge.common_refpoint(Some(right_text.grob()), Axis::X);
    }

    let right_bound = me.get_bound(RIGHT)?;
    let Some(c) = common else {
        return null_dereference("grobs without a common reference point");
    };
    common = c.common_refpoint(right_bound.map(Item::grob), Axis::X);
    let system = me.grob().get_system()?;
    let Some(c) = common else {
        return null_dereference("grobs without a common reference point");
    };
    common = c.common_refpoint(system.map(System::grob), Axis::X);

    let Some(layout) = me.layout() else {
        return null_dereference("a grob without layout");
    };
    let sl = layout.get_dimension(sym!("line-thickness"))?;

    let heads = extract_grob_set(Some(me.grob()), sym!("heads"))?;

    if heads.is_empty() {
        return Ok(Value::NIL);
    }

    common = common_refpoint_of_array(&heads, common, Axis::X);

    let mut left_point = if left_edge.internal_has_interface(sym!("lyric-syllable-interface")) {
        left_edge.extent(common, Axis::X)?.at(RIGHT)
    } else {
        // There are heads at this point; upstream has a third, dead branch.
        heads[0].extent(common, Axis::X)?.at(LEFT)
    };

    if left_point.is_infinite() {
        return Ok(Value::NIL);
    }

    // Short extenders seem to be lengthened to go past the note head.
    let minlen = me.get_property(sym!("minimum-length"))?;
    let mut right_point = left_point + to_real(minlen, 0.0);

    {
        let Some(system) = me.grob().get_system()? else {
            return null_dereference("a spanner that is on no system");
        };
        let Some(rb) = system.get_bound(RIGHT)? else {
            return null_dereference("a system without right bound");
        };
        let limit = rb.relative_coordinate(common, Axis::X)?;
        right_point = std_min(right_point, limit);
    }

    if let Some(last) = heads.last() {
        let limit = last.extent(common, Axis::X)?.at(RIGHT);
        right_point = std_max(right_point, limit);
    }

    let h = sl * me.get_property_real(sym!("thickness"), 0.0)?;
    let left_padding = me.get_property_real(sym!("left-padding"), h)?;
    let right_padding = me.get_property_real(sym!("right-padding"), h)?;
    let paddings = Drul::new(left_padding, right_padding);

    if let Some(right_text) = right_text {
        let limit = robust_relative_extent(right_text.grob(), common, Axis::X)?.at(LEFT) - paddings[RIGHT];
        right_point = std_min(right_point, limit);
    }

    // Run to the end of the line.
    {
        let Some(rb) = me.get_bound(RIGHT)? else {
            return null_dereference("a missing right bound");
        };
        if rb.break_status_dir() != CENTER {
            let limit = robust_relative_extent(rb.grob(), common, Axis::X)?.at(LEFT) - paddings[RIGHT];
            right_point = std_max(right_point, limit);
        }
    }

    left_point += paddings[LEFT];
    let w = right_point - left_point;

    if w < 1.5 * h {
        return Ok(Value::NIL);
    }

    if !heads.is_empty()
        && apply(lily!("unbroken-spanner?"), &[smob])? == Value::TRUE
        && me.get_property_bool(sym!("auto-generated"))?
        && me.get_property_bool(sym!("remove-short-autoextender"))?
    {
        let last_notehead_x = heads[heads.len() - 1].extent(common, Axis::X)?.at(LEFT);
        if last_notehead_x < left_point {
            me.suicide();
            return Ok(Value::NIL);
        }
    }

    let mut mol = round_filled_box(Box::new(Interval::new(0.0, w), Interval::new(0.0, h)), 0.8 * h);
    mol.translate_axis(left_point - me.relative_coordinate(common, Axis::X)?, Axis::X)?;
    Ok(mol.to_value())
}

pub(crate) fn init() {
    prim!("ly:lyric-extender::print", 1, 0, false, |a| print(a[0]));
}
