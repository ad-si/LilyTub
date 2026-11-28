//! Text balloons around a grob (lily/balloon.cc).

use lilypot_scheme::{R, Value, error, number, prim, sym};

use crate::font::text_interface;
use crate::geometry::sign;
use crate::grob::{robust_relative_extent, robust_relative_pure_y_extent, vsize_to_scm};
use crate::layout::prelude::*;
use crate::layout::{line_interface, staff_symbol_referencer};
use crate::stencil::frame;

/// `from_scm<vsize>`: an exact non-negative integer.
fn scm_to_vsize(v: Value) -> R<usize> {
    let out_of_range = || {
        error::scm_error(
            sym!("out-of-range"),
            "",
            "Value out of range ~S to< ~S: ~S",
            Value::list(&[Value::int(0), vsize_to_scm(usize::MAX), v]),
            Value::list(&[v]),
        )
    };
    if let Some(n) = v.as_fixnum() {
        return match usize::try_from(n) {
            Ok(n) => Ok(n),
            Err(_) => out_of_range(),
        };
    }
    if number::is_exact_integer(v) {
        // A bignum: within range only if it is positive and fits.
        return match number::to_string_radix(v, 10).and_then(|s| s.parse::<usize>().ok()) {
            Some(n) => Ok(n),
            None => out_of_range(),
        };
    }
    error::scm_error(
        sym!("wrong-type-arg"),
        "",
        "Wrong type (expecting ~A): ~S",
        Value::list(&[Value::str("exact integer"), v]),
        Value::list(&[v]),
    )
}

/// `Balloon_interface::print`, the Scheme callback `ly:balloon-interface::print`.
pub fn print(smob: Value) -> R {
    let me = assert_smob::<Grob>("print", 1, smob, "Grob")?;

    let Some(annotated) = Grob::unsmob(me.get_object(sym!("sticky-host"))?) else {
        me.programming_error("sticky grob without host");
        return Ok(Stencil::default().to_value());
    };
    // C++ leaves the order of the coordinate computations open.
    let off = Offset::new(me.relative_coordinate(Some(annotated), Axis::X)?, me.relative_coordinate(Some(annotated), Axis::Y)?);
    let b = Box::new(
        robust_relative_extent(annotated, Some(annotated), Axis::X)?,
        robust_relative_extent(annotated, Some(annotated), Axis::Y)?,
    );

    Ok(internal_balloon_print(me, b, off)?.to_value())
}

/// `Balloon_interface::width`, the Scheme callback `ly:balloon-interface::width`.
pub fn width(smob: Value) -> R {
    let me = assert_smob::<Grob>("width", 1, smob, "Grob")?;
    let Some(annotated) = Grob::unsmob(me.get_object(sym!("sticky-host"))?) else {
        me.programming_error("sticky grob without host");
        return Ok(Interval::EMPTY.to_value());
    };
    let b = Box::new(robust_relative_extent(annotated, Some(annotated), Axis::X)?, Interval::new(0.0, 0.0));
    let off = me.relative_coordinate(Some(annotated), Axis::X)?;
    Ok(internal_balloon_print(me, b, Offset::new(off, 0.0))?.extent(Axis::X).to_value())
}

/// `Balloon_interface::pure_height`, the Scheme callback `ly:balloon-interface::pure-height`.
pub fn pure_height(smob: Value, start_scm: Value, end_scm: Value) -> R {
    let me = assert_smob::<Grob>("pure_height", 1, smob, "Grob")?;
    let Some(annotated) = Grob::unsmob(me.get_object(sym!("sticky-host"))?) else {
        me.programming_error("sticky grob without host");
        return Ok(Interval::EMPTY.to_value());
    };

    let start = scm_to_vsize(start_scm)?;
    let end = scm_to_vsize(end_scm)?;

    let y = robust_relative_pure_y_extent(annotated, Some(annotated), start, end)?;

    let off = me.relative_coordinate(Some(annotated), Axis::Y)?;

    Ok(internal_balloon_print(me, Box::new(Interval::new(0.0, 0.0), y), Offset::new(0.0, off))?.extent(Axis::Y).to_value())
}

/// `Balloon_interface::internal_balloon_print`: the balloon for a host
/// with extent `b`, drawn by a grob that is `off` away from the host.
pub fn internal_balloon_print(me: &'static Grob, b: Box, off: Offset) -> R<Stencil> {
    let mut b = b;
    let padding = me.get_property_real(sym!("padding"), 0.1)?;
    b.widen(padding, padding);

    let mut result = Stencil::default();
    if me.get_property_bool(sym!("annotation-balloon"))? {
        let mut thickness = me.get_property_real(sym!("thickness"), 1.0)?;
        thickness *= staff_symbol_referencer::line_thickness(me)?;
        // Hardcoded upstream.
        let blot_diameter = 0.05;
        result = frame(b, thickness, blot_diameter);
    }

    let bt = me.get_property(sym!("text"))?;
    let mut text_stil = text_interface::grob_interpret_markup(me, bt)?;

    let mut z1 = Offset::default();

    for a in Axis::BOTH {
        // By default the text is aligned such that it lies beyond the
        // end of the line, on the side away from the host:
        //
        //   Balloon text                           Balloon text
        //               \       Balloon text      /
        //                \           |           /
        //                 grob      grob     grob
        let off_sign = sign(off[a]);
        let text_align_prop = if a == Axis::X { sym!("text-alignment-X") } else { sym!("text-alignment-Y") };
        let text_align = me.get_property_real(text_align_prop, -off_sign)?;
        let attach_align_prop = if a == Axis::X { sym!("X-attachment") } else { sym!("Y-attachment") };
        let attach_align = me.get_property_real(attach_align_prop, off_sign)?;
        z1[a] = b[a].linear_combination(attach_align);
        text_stil.align_to(a, text_align)?;
    }

    let z2 = z1 + off;

    if me.get_property_bool(sym!("annotation-line"))? {
        result.add_stencil(&line_interface::line(me, z1, z2)?);
    }

    text_stil.translate(z2)?;
    result.add_stencil(&text_stil);

    result.translate(-off)?;
    Ok(result)
}

pub(crate) fn init() {
    prim!("ly:balloon-interface::print", 1, 0, false, |a| print(a[0]));
    prim!("ly:balloon-interface::width", 1, 0, false, |a| width(a[0]));
    prim!("ly:balloon-interface::pure-height", 3, 0, false, |a| pure_height(a[0], a[1], a[2]));
}
