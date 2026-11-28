//! Spacing from a breakable symbol on the left (a clef, a bar line) to
//! another object, e.g. the optical spacing from a bar line to a note
//! (lily/staff-spacing.cc, lily/include/staff-spacing.hh).

use lilytub_scheme::{R, sym};

use crate::general::assq;
use crate::grob::has_interface;
use crate::layout::prelude::*;
use crate::layout::spacing_interface::{self, null_dereference};
use crate::layout::{note_column, staff_symbol_referencer, stem};
use crate::spring::{max, to_double};

/// `std::min`: the result is `a` if either is NaN.
fn min(a: f64, b: f64) -> f64 {
    if b < a { b } else { a }
}

/// `Staff_spacing::optical_correction`: a stem following a bar line
/// creates an optical illusion similar to the one corrected for in
/// note-spacing.cc.
pub fn optical_correction(me: &'static Grob, g: &'static Grob, bar_height: Interval) -> R<f64> {
    if !has_interface(Some(g), sym!("note-column-interface")) {
        return Ok(0.0);
    }

    let stem = note_column::get_stem(g)?;
    let mut ret = 0.0;

    if !bar_height.is_empty()
        && let Some(stem) = stem
    {
        let stem = stem.grob();
        let d = stem.get_property_direction(sym!("direction"), CENTER)?;
        if stem::is_normal_stem(stem)? && d == DOWN {
            let mut stem_posns = stem.pure_y_extent(Some(stem), 0, i32::MAX as usize)?;

            stem_posns.intersect(bar_height);

            ret = min((stem_posns.length() / 7.0).abs(), 1.0);
            ret *= me.get_property_real(sym!("stem-spacing-correction"), 1.0)?;
        }
    }
    Ok(ret)
}

/// `Staff_spacing::bar_y_positions`: the Y positions covered by
/// `bar_grob`, if it is a bar line.
pub fn bar_y_positions(bar_grob: &'static Grob) -> R<Interval> {
    let mut bar_size = Interval::EMPTY;

    if bar_grob.internal_has_interface(sym!("bar-line-interface")) {
        let glyph = bar_grob.get_property(sym!("glyph-name"))?;
        let staff_sym = staff_symbol_referencer::get_staff_symbol(bar_grob)?;

        let glyph_string = glyph.as_string().unwrap_or_default();
        if glyph_string.starts_with('|') || glyph_string.starts_with('.') {
            let common = bar_grob.common_refpoint(staff_sym, Axis::Y);
            bar_size = bar_grob.extent(common, Axis::Y)?;
            bar_size *= 1.0 / staff_symbol_referencer::staff_space(bar_grob)?;
        }
    }
    Ok(bar_size)
}

/// `Staff_spacing::next_notes_correction`.
pub fn next_notes_correction(me: &'static Grob, last_grob: &'static Grob) -> R<f64> {
    let bar_size = bar_y_positions(last_grob)?;
    let orig = me.original().unwrap_or(me);
    let note_columns = spacing_interface::right_note_columns(orig)?;

    let mut max_optical = 0.0;

    for nc in note_columns {
        max_optical = max(max_optical, optical_correction(me, nc.grob(), bar_size)?);
    }

    Ok(max_optical)
}

/// `Staff_spacing::get_spacing`.  Three things are calculated: the ideal
/// distance, the minimum distance (at which collisions occur) and the
/// "fixed" distance, at which things start to look really bad.  The fixed
/// distance is attained when the line is compressed with a force of 1.
pub fn get_spacing(me: &'static Grob, right_col: &'static Grob, situational_space: f64) -> R<Spring> {
    let Some(me_item) = me.as_item() else { return null_dereference("Staff_spacing::get_spacing", "a spacing grob that is not an item") };
    let left_col = me_item.get_column();

    let break_dir = me_item.break_status_dir();
    let (last_grob, last_ext) = spacing_interface::extremal_break_aligned_grob(me, LEFT, break_dir)?;
    // Without a break-aligned grob there is nothing to space from.
    // Upstream used to warn here, which was mostly spurious.
    let Some(last_grob) = last_grob else { return Ok(Spring::default()) };

    let alist = last_grob.get_property(sym!("space-alist"))?;
    if !alist.is_list() {
        return Ok(Spring::default());
    }

    let mut space_def = assq(sym!("first-note"), alist);
    if me_item.break_status_dir() == CENTER {
        let nndef = assq(sym!("next-note"), alist);
        if nndef.is_some() {
            space_def = nndef;
        }
    }

    let Some(space_def) = space_def else {
        warn::programming_error("unknown prefatory spacing", "");
        return Ok(Spring::default());
    };

    let space_def = space_def.cdr()?;
    let distance = to_double(space_def.cdr()?)?;
    let type_ = space_def.car()?;
    let mut is_stretchable = true;

    let mut fixed = last_ext.at(RIGHT);
    let mut ideal = fixed + 1.0;

    if type_ == sym!("fixed-space") {
        fixed += distance;
        ideal = fixed;
    } else if type_ == sym!("extra-space") {
        ideal = fixed + distance;
    } else if type_ == sym!("semi-fixed-space") {
        fixed += distance / 2.0;
        ideal = fixed + distance / 2.0;
    } else if type_ == sym!("minimum-space") {
        ideal = last_ext.at(LEFT) + max(last_ext.length(), distance);
    } else if type_ == sym!("minimum-fixed-space") {
        fixed = last_ext.at(LEFT) + max(last_ext.length(), distance);
        ideal = fixed;
    } else if type_ == sym!("shrink-space") {
        ideal = fixed + distance;
        is_stretchable = false;
    } else if type_ == sym!("semi-shrink-space") {
        fixed += distance / 2.0;
        ideal = fixed + distance / 2.0;
        is_stretchable = false;
    }

    let stretchability = if is_stretchable { ideal - fixed } else { 0.0 };

    // `situational_space` could include full-measure-extra-space.
    ideal += situational_space;

    let optical_correction = next_notes_correction(me, last_grob)?;
    fixed += optical_correction;
    ideal += optical_correction;

    // Upstream passes the column unchecked.
    let Some(left_col) = left_col else { return null_dereference("Paper_column::minimum_distance", "a spacing grob that is in no column") };
    let min_dist = PaperColumn::minimum_distance(left_col.grob(), right_col)?;

    // Ensure that the "fixed" distance leaves a gap of at least 0.3 staff spaces.
    let min_dist_correction = max(0.0, 0.3 + min_dist - fixed);
    fixed += min_dist_correction;
    ideal = max(ideal, fixed);

    let mut ret = Spring::new(ideal, min_dist);
    ret.set_inverse_stretch_strength(max(0.0, stretchability));
    ret.set_inverse_compress_strength(max(0.0, ideal - fixed));
    Ok(ret)
}

pub(crate) fn init() {}
