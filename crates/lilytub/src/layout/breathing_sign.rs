//! Breathing signs and the divisiones of Gregorian chant
//! (lily/breathing-sign.cc, lily/include/breathing-sign.hh).

use lilytub_scheme::prims::control::object_property;
use lilytub_scheme::{R, Value, error, prim, sym, write_string};

use crate::context::context_arg;
use crate::cxx_sort;
use crate::general::assq;
use crate::layout::directional_element_interface::get_strict_grob_direction;
use crate::layout::prelude::*;
use crate::layout::{staff_symbol, staff_symbol_referencer};
use crate::stencil::round_filled_box;

/// `me->layout ()->get_dimension ("blot-diameter")`; upstream
/// dereferences the layout without a check.
fn blot_diameter(me: &'static Grob, function: &str) -> R<f64> {
    match me.layout() {
        Some(layout) => Ok(layout.get_dimension(sym!("blot-diameter"))?),
        None => error::misc(function, "grob ~a has no layout (it was not typeset in a system)", &[Value::string(me.name())]),
    }
}

/// `Breathing_sign::set_breath_properties`, the Scheme callback `ly:breathing-sign::set-breath-properties`.
pub fn set_breath_properties_callback(smob: Value, context: Value, breath_type: Value) -> R {
    let me = assert_smob::<Grob>("set_breath_properties", 1, smob, "Grob")?;
    let ctx = context_arg("set_breath_properties", 2, context)?;
    set_breath_properties(me, ctx, breath_type)?;
    Ok(Value::UNSPECIFIED)
}

/// `Breathing_sign::set_breath_properties`: `static void set_breath_properties (Grob *, Context *, SCM type_sym)`
///
/// Modelled on similar (but more complicated) code in the script
/// engraver; a change here might warrant a change there.
pub fn set_breath_properties(me: &'static Grob, ctx: &'static Context, breath_type: Value) -> R<()> {
    assert_type(breath_type.is_symbol(), "set_breath_properties", 3, breath_type, "symbol")?;

    let alist = ctx.get_property(sym!("breathMarkDefinitions"));
    let Some(s) = assq(breath_type, alist) else {
        me.warning(&format!("do not know how to interpret breath type: {}", breath_type.symbol_name().unwrap_or("")));
        return Ok(());
    };

    let mut s = s.cdr()?;
    while let Some(cell) = s.as_pair() {
        s = cell.cdr();
        let prop_pair = cell.car();
        let sym = prop_pair.car()?;
        let ty = object_property(sym, sym!("backend-type?"));
        if !ty.is_procedure() {
            me.programming_error(&format!("invalid grob property name in breath definition: {}", write_string(sym)));
            continue;
        }

        let val = prop_pair.cdr()?;

        let preset = me.get_property_data(sym);
        if val.is_nil() || apply(ty, &[preset])?.is_false() {
            me.set_property(sym, val)?;
        }
    }
    Ok(())
}

/// `Breathing_sign::divisio_minima`, the Scheme callback `ly:breathing-sign::divisio-minima`.
pub fn divisio_minima(smob: Value) -> R {
    let me = assert_smob::<Grob>("divisio_minima", 1, smob, "Grob")?;
    let staff_space = staff_symbol_referencer::staff_space(me)?;

    let mut thickness = staff_symbol_referencer::line_thickness(me)?;
    thickness *= me.get_property_real(sym!("thickness"), 1.0)?;

    let blotdiameter = blot_diameter(me, "Breathing_sign::divisio_minima")?;

    // A small vertical line through the uppermost (or, depending on the
    // direction, lowermost) staff line.
    let xdim = Interval::new(0.0, thickness);
    let ydim = Interval::new(-0.5 * staff_space, 0.5 * staff_space);
    let b = Box::new(xdim, ydim);
    let out = round_filled_box(b, blotdiameter);
    Ok(out.to_value())
}

/// `Breathing_sign::divisio_maior`, the Scheme callback `ly:breathing-sign::divisio-maior`.
pub fn divisio_maior(smob: Value) -> R {
    let me = assert_smob::<Grob>("divisio_maior", 1, smob, "Grob")?;
    let mut thickness = staff_symbol_referencer::line_thickness(me)?;
    thickness *= me.get_property_real(sym!("thickness"), 1.0)?;

    let blotdiameter = blot_diameter(me, "Breathing_sign::divisio_maior")?;

    // A vertical line that is roughly centred vertically in the staff
    // (like a bar line), such that
    // 1. its length is at least half the size of the staff, and
    // 2. both ends are in the middle of a staff space.
    // The requirements contradict each other if the first or the last
    // space is larger than half of the staff (e.g. a staff of two lines);
    // then the first one wins.
    let mut ydim = Interval::new(0.0, 0.0);
    if let Some(staff) = staff_symbol_referencer::get_staff_symbol(me)? {
        let mut line_pos = Vec::new();
        let mut s = staff.get_property(sym!("line-positions"))?;
        while let Some(cell) = s.as_pair() {
            match number::to_f64(cell.car()) {
                Some(pos) => line_pos.push(pos),
                None => return error::wrong_type("", 1, cell.car()),
            }
            s = cell.cdr();
        }
        if !line_pos.is_empty() {
            cxx_sort::sort_arithmetic(&mut line_pos);
            *ydim.at_mut(DOWN) = line_pos[0];
            *ydim.at_mut(UP) = line_pos[line_pos.len() - 1];

            let height = ydim.length();
            if height != 0.0 {
                ydim.widen(-0.25 * height);

                // `ydim` has the required height now.  For the second
                // requirement, find the staff spaces that contain its
                // ends.  A line exactly at a quarter of the staff (the
                // lower end) calls for the space below it, a line exactly
                // at three quarters (the upper end) for the space above
                // it.  If the middle of the space found is not low or
                // high enough, the next space is taken, if there is one.
                let it = line_pos.partition_point(|v| *v < ydim.at(DOWN));
                // The second condition only fails for positions that are
                // not numbers, where upstream reads past the end.
                if it == 0 || it >= line_pos.len() {
                    return error::misc("Breathing_sign::divisio_maior", "assertion failed: line_pos.begin () < it", &[]);
                }
                let mut val = (line_pos[it - 1] + line_pos[it]) / 2.0;
                if ydim.at(DOWN) < val && 0 < it - 1 {
                    val = (line_pos[it - 2] + line_pos[it - 1]) / 2.0;
                }
                ydim.add_point(val);

                let it = line_pos.partition_point(|v| *v <= ydim.at(UP));
                if it >= line_pos.len() {
                    return error::misc("Breathing_sign::divisio_maior", "assertion failed: it < line_pos.end ()", &[]);
                }
                val = (line_pos[it - 1] + line_pos[it]) / 2.0;
                if val < ydim.at(UP) && it + 1 < line_pos.len() {
                    val = (line_pos[it] + line_pos[it + 1]) / 2.0;
                }
                ydim.add_point(val);
            }
        }
    }

    ydim *= staff_symbol_referencer::staff_space(me)? / 2.0;

    let xdim = Interval::new(0.0, thickness);
    let b = Box::new(xdim, ydim);
    let out = round_filled_box(b, blotdiameter);
    Ok(out.to_value())
}

/// `Breathing_sign::divisio_maxima`, the Scheme callback `ly:breathing-sign::divisio-maxima`.
pub fn divisio_maxima(smob: Value) -> R {
    let me = assert_smob::<Grob>("divisio_maxima", 1, smob, "Grob")?;
    let staff_space = staff_symbol_referencer::staff_space(me)?;
    let mut thickness = staff_symbol_referencer::line_thickness(me)?;
    thickness *= me.get_property_real(sym!("thickness"), 1.0)?;

    let blotdiameter = blot_diameter(me, "Breathing_sign::divisio_maxima")?;

    // Like a "|" bar line.
    let xdim = Interval::new(0.0, thickness);
    let mut ydim = staff_symbol_referencer::staff_span(me)?;
    ydim *= staff_space / 2.0;
    let b = Box::new(xdim, ydim);
    let out = round_filled_box(b, blotdiameter);
    Ok(out.to_value())
}

/// `Breathing_sign::finalis`, the Scheme callback `ly:breathing-sign::finalis`.
pub fn finalis(smob: Value) -> R {
    let me = assert_smob::<Grob>("finalis", 1, smob, "Grob")?;
    let staff_space = staff_symbol_referencer::staff_space(me)?;
    let mut thickness = staff_symbol_referencer::line_thickness(me)?;
    thickness *= me.get_property_real(sym!("thickness"), 1.0)?;

    let blotdiameter = blot_diameter(me, "Breathing_sign::finalis")?;

    // Like a "||" bar line.
    let xdim = Interval::new(0.0, thickness);
    let mut ydim = staff_symbol_referencer::staff_span(me)?;
    ydim *= staff_space / 2.0;
    let b = Box::new(xdim, ydim);
    let mut line1 = round_filled_box(b, blotdiameter);
    let mut line2 = line1;
    line2.translate_axis(0.5 * staff_space, Axis::X)?;
    line1.add_stencil(&line2);

    Ok(line1.to_value())
}

/// `Breathing_sign::offset_callback`, the Scheme callback `ly:breathing-sign::offset-callback`.
pub fn offset_callback(smob: Value) -> R {
    let me = assert_smob::<Grob>("offset_callback", 1, smob, "Grob")?;

    let d = get_strict_grob_direction(me)?;

    if let Some(staff) = staff_symbol_referencer::get_staff_symbol(me)? {
        let iv = staff_symbol::line_span(staff)?;
        let inter = staff_symbol::staff_space(staff)? / 2.0;
        return Ok(Value::real(inter * iv.at(d)));
    }

    Ok(Value::real(0.0))
}

pub(crate) fn init() {
    prim!("ly:breathing-sign::set-breath-properties", 3, 0, false, |a| set_breath_properties_callback(a[0], a[1], a[2]));
    prim!("ly:breathing-sign::divisio-minima", 1, 0, false, |a| divisio_minima(a[0]));
    prim!("ly:breathing-sign::divisio-maior", 1, 0, false, |a| divisio_maior(a[0]));
    prim!("ly:breathing-sign::divisio-maxima", 1, 0, false, |a| divisio_maxima(a[0]));
    prim!("ly:breathing-sign::finalis", 1, 0, false, |a| finalis(a[0]));
    prim!("ly:breathing-sign::offset-callback", 1, 0, false, |a| offset_callback(a[0]));
}
