//! Keeping fingerings placed next to a chord apart and flush
//! (lily/fingering-column.cc, lily/include/fingering-column.hh).

use lilytub_scheme::{R, Value, prim, sym};

use crate::cxx_sort;
use crate::grob::{common_refpoint_of_array, core_proc, extract_grob_set, robust_relative_extent};
use crate::layout::directional_element_interface::get_grob_direction;
use crate::layout::prelude::*;
use crate::layout::staff_symbol_referencer;
use crate::misc::contract;

/// `pure_position_less` of lily/staff-symbol-referencer.cc, which has no
/// skeleton in `layout::staff_symbol_referencer`.
fn pure_position_less(a: &'static Grob, b: &'static Grob) -> R<bool> {
    // C++ leaves the order of the two calls open.
    let pa = staff_symbol_referencer::pure_get_position(a)?;
    let pb = staff_symbol_referencer::pure_get_position(b)?;
    Ok(pa < pb)
}

/// `minmax`: whichever is further along in direction `d`.
fn minmax(d: Direction, a: f64, b: f64) -> f64 {
    if d == UP {
        // std::max
        if a < b { b } else { a }
    } else {
        // std::min
        if b < a { b } else { a }
    }
}

/// `Fingering_column::calc_positioning_done`, the Scheme callback `ly:fingering-column::calc-positioning-done`.
pub fn calc_positioning_done(smob: Value) -> R {
    let me = assert_smob::<Grob>("calc_positioning_done", 1, smob, "Grob")?;
    if !me.is_live() {
        return Ok(Value::TRUE);
    }

    me.set_property(sym!("positioning-done"), Value::TRUE)?;

    do_y_positioning(me)?;
    do_x_positioning(me)?;

    Ok(Value::TRUE)
}

/// `Fingering_column::do_y_positioning`
pub fn do_y_positioning(me: &'static Grob) -> R<()> {
    let mut fingerings = extract_grob_set(Some(me), sym!("fingerings"))?;

    if fingerings.len() < 2 {
        me.programming_error("This FingeringColumn should have never been created.");
        return Ok(());
    }

    let common_x = common_refpoint_of_array(&fingerings, Some(me), Axis::X);
    let common_y = common_refpoint_of_array(&fingerings, Some(me), Axis::Y);

    let padding = me.get_property_real(sym!("padding"), 0.2)?;

    // Order the fingerings from bottom to top.
    cxx_sort::sort_by(&mut fingerings, |a, b| pure_position_less(a, b))?;

    let mut shift = vec![0.0; fingerings.len()];

    // Try stacking the fingerings top-to-bottom, and then bottom-to-top.
    // The average of the resulting locations gives the final positions.
    for d in [UP, DOWN] {
        let mut stack_end = (-d).sign() * f64::INFINITY;
        let mut prev_x_ext = Interval::EMPTY;
        let order: Vec<usize> = if d == UP { (0..fingerings.len()).collect() } else { (0..fingerings.len()).rev().collect() };
        for i in order {
            let x_ext = robust_relative_extent(fingerings[i], common_x, Axis::X)?;
            let y_ext = robust_relative_extent(fingerings[i], Some(fingerings[i]), Axis::Y)?;
            let parent_y = fingerings[i].parent_relative(common_y, Axis::Y)?;

            // Checking only between sequential neighbors seems good enough.
            let mut overlap = x_ext;
            overlap.intersect(prev_x_ext);
            if !overlap.is_empty() {
                stack_end = contract(d.sign(), y_ext.length() + padding, stack_end);
            }
            stack_end = minmax(d, stack_end, parent_y);

            shift[i] = contract(0.5, stack_end - y_ext.at(d) - parent_y, shift[i]);

            prev_x_ext = x_ext;
        }
    }

    for (i, fingering) in fingerings.iter().enumerate() {
        fingering.translate_axis(shift[i], Axis::Y);
    }
    Ok(())
}

/// `Fingering_column::do_x_positioning`
pub fn do_x_positioning(me: &'static Grob) -> R<()> {
    let fingerings = extract_grob_set(Some(me), sym!("fingerings"))?;
    if fingerings.is_empty() {
        return Ok(());
    }

    let common_x = common_refpoint_of_array(&fingerings, Some(me), Axis::X);

    let snap = me.get_property_real(sym!("snap-radius"), 0.3)?;
    // `Fingering_and_offset`
    let mut fos: Vec<(&'static Grob, f64)> = Vec::with_capacity(fingerings.len());

    for fingering in &fingerings {
        fos.push((fingering, fingering.relative_coordinate(common_x, Axis::X)?));
    }

    cxx_sort::sort_by_less(&mut fos, |fo0, fo1| fo0.1 < fo1.1);
    let dir = get_grob_direction(fingerings[0])?;
    if dir == RIGHT {
        fos.reverse();
    }

    // For a fingering without direction this is NaN, as upstream, and
    // nothing snaps.
    let mut prev = f64::INFINITY * dir.sign();
    const EPS: f64 = 1.0e-5;
    for fo in &mut fos {
        if (fo.1 - prev).abs() < snap && (fo.1 - prev).abs() > EPS {
            fo.1 = prev;
        }

        prev = fo.1;
    }

    for (fingering, offset) in &fos {
        fingering.translate_axis(offset - fingering.relative_coordinate(common_x, Axis::X)?, Axis::X);
    }
    Ok(())
}

/// `Fingering_column::add_fingering`
pub fn add_fingering(fc: &'static Grob, f: &'static Grob) -> R<()> {
    pointer_group_interface::add_grob(fc, sym!("fingerings"), f)?;
    f.set_x_parent(Some(fc));
    // The X parent positioning procedure for the Y offset, as upstream.
    f.set_property(sym!("Y-offset"), core_proc!("ly:grob::x-parent-positioning"))
}

pub(crate) fn init() {
    prim!("ly:fingering-column::calc-positioning-done", 1, 0, false, |a| calc_positioning_done(a[0]));
}
