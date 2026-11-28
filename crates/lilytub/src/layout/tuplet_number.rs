//! lily/tuplet-number.cc (lily/include/tuplet-number.hh)

use lilytub_scheme::{R, Value, prim, sym};

use crate::grob::{common_refpoint_of_array, extract_grob_set, has_interface};
use crate::layout::beam::{grob_interpret_markup, nonzero, null_dereference, std_max, std_min};
use crate::layout::directional_element_interface::get_grob_direction;
use crate::layout::prelude::*;
use crate::layout::{axis_group_interface, note_column, staff_symbol_referencer, stem};
use crate::misc::contract;

/// `Text_interface::print (Grob *)`.
fn text_interface_print(me: &'static Grob) -> R<Stencil> {
    let text = me.get_property(sym!("text"))?;
    // Perhaps the text callback caused this grob to suicide.
    if !me.is_live() {
        return Ok(Stencil::default());
    }
    grob_interpret_markup(me, text)
}

/// The bracket of the number, which upstream uses without a check.
fn bracket_of(me: Spanner, function: &str) -> R<Spanner> {
    match Spanner::unsmob(me.get_object(sym!("bracket"))?) {
        Some(tuplet) => Ok(tuplet),
        None => null_dereference(function, "the bracket of a tuplet number"),
    }
}

/// `Tuplet_number::select_reference_stem`.
///
/// The reference stem determines on which side of the beam the tuplet
/// number goes when it is positioned independently of a bracket: always on
/// the side opposite to this stem.
pub fn select_reference_stem(me: Spanner, cols: &[&'static Grob]) -> R<Option<&'static Grob>> {
    let col_count = cols.len();

    if col_count == 0 {
        return Ok(None);
    }

    // With an odd number of stems, the middle stem is the reference.
    let ref_stem = note_column::get_stem(cols[col_count / 2])?;

    if col_count % 2 == 1 {
        return Ok(ref_stem.map(Item::grob));
    }

    // With an even number of stems, it is one of the central two stems.
    let me_dir = me.get_property_direction(sym!("direction"), UP)?;
    let bounding_stems = Drul::new(note_column::get_stem(cols[col_count / 2 - 1])?, note_column::get_stem(cols[col_count / 2])?);

    for d in [LEFT, RIGHT] {
        if bounding_stems[d].is_none() {
            return Ok(bounding_stems[-d].map(Item::grob));
        }
    }
    let (Some(left), Some(right)) = (bounding_stems[LEFT], bounding_stems[RIGHT]) else { unreachable!("both stems exist") };

    // If the central stems point in opposite directions, the number may be
    // placed on either side unless there is a fractional beam, in which
    // case the number goes opposite to the partial beam.  When there is an
    // option, the setting of TupletNumber.direction is used.
    //
    // If the central stems point in the same direction, it does not matter
    // which is the reference; it is the one on the left.
    let dir_left = get_grob_direction(left.grob())?;
    let dir_right = get_grob_direction(right.grob())?;

    let ref_stem = if dir_left == dir_right {
        left
    } else {
        let beam_count_l_r = stem::get_beaming(left.grob(), RIGHT)?;
        let beam_count_r_l = stem::get_beaming(right.grob(), LEFT)?;
        if beam_count_l_r == beam_count_r_l {
            if dir_left == me_dir { left } else { right }
        } else if beam_count_l_r > beam_count_r_l {
            left
        } else {
            right
        }
    };

    Ok(Some(ref_stem.grob()))
}

/// `Tuplet_number::adjacent_note_columns`.
///
/// When the number is placed close to the beam, the note columns adjoining
/// it on the same side of the beam matter: the number may not fit in the
/// available space, or may need to be shifted horizontally out of the way
/// of stems and ledger lines.
pub fn adjacent_note_columns(me: Spanner, ref_stem: &'static Grob) -> R<Drul<Option<&'static Grob>>> {
    let tuplet = Spanner::unsmob(me.get_object(sym!("bracket"))?);

    let columns = extract_grob_set(tuplet.map(Spanner::grob), sym!("note-columns"))?;
    let ref_col = ref_stem.get_x_parent(); // the X parent of a Stem is its NoteColumn
    let ref_stem_dir = get_grob_direction(ref_stem)?;
    let mut filtered_cols: Vec<&'static Grob> = Vec::new();
    let mut ref_pos = 0;

    let mut counter = 0;
    for column in columns {
        if let Some(stem) = note_column::get_stem(column)?
            && get_grob_direction(stem.grob())? == -ref_stem_dir
        {
            filtered_cols.push(column);
            counter += 1;
        }
        if Some(column) == ref_col {
            filtered_cols.push(column);
            ref_pos = counter;
        }
    }

    // Quirk: upstream compares with `size () - 1` in unsigned arithmetic,
    // and reads beyond the end of an empty vector; that gives nothing here.
    Ok(Drul::new(
        if ref_pos > 0 { filtered_cols.get(ref_pos - 1).copied() } else { None },
        if ref_pos < filtered_cols.len().wrapping_sub(1) { filtered_cols.get(ref_pos + 1).copied() } else { None },
    ))
}

/// `Tuplet_number::knee_position_against_beam`.
///
/// Whether the tuplet number is put next to the beam, independently of
/// the positioning of the associated tuplet bracket.  That is the case if
/// - the bracket is not visible, and
/// - there is a beam above or below the number, and
/// - this beam is kneed, and
/// - the tuplet number fits between the adjoining note columns.
pub fn knee_position_against_beam(me: Spanner, ref_stem: &'static Grob) -> R<bool> {
    const SUBR: &str = "Tuplet_number::knee_position_against_beam";
    let tuplet = Spanner::unsmob(me.get_object(sym!("bracket"))?);

    let bracket_visible = to_bool(me.get_property(sym!("bracket-visibility"))?) || {
        let Some(tuplet) = tuplet else { return null_dereference(SUBR, "the bracket of a tuplet number") };
        !tuplet.extent(Some(tuplet.grob()), Axis::Y)?.is_empty()
    };

    if bracket_visible || !to_bool(me.get_property(sym!("knee-to-beam"))?) {
        return Ok(false);
    }

    match stem::get_beam(ref_stem)? {
        Some(beam) if to_bool(beam.get_property(sym!("knee"))?) => {}
        _ => return Ok(false),
    }

    let Some(system) = me.get_system()? else {
        warn::programming_error("Tuplet_number::knee_position_against_beam called before line breaking", "");
        return Ok(true);
    };
    let commonx = system.grob();

    let number_ext = me.extent(Some(commonx), Axis::X)?;

    let adj_cols = adjacent_note_columns(me, ref_stem)?;

    let (Some(left_bound), Some(right_bound)) = (me.get_bound(LEFT)?, me.get_bound(RIGHT)?) else { return Ok(false) };
    let bounds = Drul::new(left_bound, right_bound);

    let mut available_ext = Interval::EMPTY;
    let padding = me.get_property_real(sym!("padding"), 0.5)?;

    // If there is no note column on a given side of the tuplet number, a
    // paper column is used instead to determine the available space.
    // Padding is only considered in the case of a note column.
    for d in [LEFT, RIGHT] {
        *available_ext.at_mut(d) = match adj_cols[d] {
            Some(column) => {
                contract(-d.sign(), padding, axis_group_interface::generic_bound_extent(column, Some(commonx), Axis::X)?.at(-d))
            }
            None => axis_group_interface::generic_bound_extent(bounds[d].grob(), Some(commonx), Axis::X)?.at(-d),
        };
    }

    if number_ext.length() > available_ext.length() {
        warn::programming_error("not enough space for tuplet number against beam", "");
        return Ok(false);
    }

    Ok(true)
}

/// `Tuplet_number::print`, the Scheme callback `ly:tuplet-number::print`.
pub fn print(smob: Value) -> R {
    let Some(me) = Spanner::unsmob(smob) else { return null_dereference("Tuplet_number::print", "an argument that is not a spanner") };

    match Spanner::unsmob(me.get_object(sym!("bracket"))?) {
        Some(tuplet) if tuplet.is_live() => {}
        _ => {
            me.suicide();
            return Ok(Value::NIL);
        }
    }

    let mut stc = text_interface_print(me.grob())?;

    stc.align_to(Axis::X, CENTER.sign())?;
    stc.align_to(Axis::Y, CENTER.sign())?;

    Ok(stc.to_value())
}

/// For a given horizontal displacement of the tuplet number, how much
/// vertical shift is necessary to keep it the same distance from the beam?
fn calc_beam_y_shift(ref_stem: &'static Grob, dx: f64) -> R<f64> {
    let Some(beam) = stem::get_beam(ref_stem)? else { return null_dereference("calc_beam_y_shift", "the beam of a stem") };
    let x_pos = beam.get_property_interval(sym!("X-positions"), Interval::new(0.0, 0.0))?;
    let y_pos = beam.get_property_interval(sym!("quantized-positions"), Interval::new(0.0, 0.0))?;
    let beam_dx = x_pos.length();
    let beam_dy = y_pos.at(RIGHT) - y_pos.at(LEFT);
    let slope = if beam_dx != 0.0 { beam_dy / beam_dx } else { 0.0 };

    Ok(slope * dx)
}

/// `Tuplet_number::calc_x_offset`, the Scheme callback `ly:tuplet-number::calc-x-offset`.
///
/// The X and Y offset of the tuplet number are relative either to the
/// bracket associated with it, or to the beam it is placed against.
pub fn calc_x_offset(smob: Value) -> R {
    const SUBR: &str = "Tuplet_number::calc_x_offset";
    let Some(me) = Spanner::unsmob(smob) else { return null_dereference(SUBR, "an argument that is not a spanner") };

    let mut bounds = me.get_bounds()?;
    let left_bound = bounds[0];

    let tuplet = Spanner::unsmob(me.get_object(sym!("bracket"))?);

    let Some(system) = me.get_system()? else {
        warn::programming_error("TupletNumber.X-offset accessed before line breaking", "");
        return Ok(Value::int(0));
    };
    let commonx = system.grob();

    let mut bound_poss = Interval::EMPTY;

    for (i, d) in [LEFT, RIGHT].into_iter().enumerate() {
        if let Some(b) = bounds[i]
            && has_interface(Some(b.grob()), sym!("note-column-interface"))
            && note_column::get_stem(b.grob())?.is_some()
        {
            bounds[i] = note_column::get_stem(b.grob())?;
        }
        let Some(b) = bounds[i] else { return null_dereference(SUBR, "a spanner bound") };
        *bound_poss.at_mut(d) = axis_group_interface::generic_bound_extent(b.grob(), Some(commonx), Axis::X)?.at(-d);
    }

    let cols = extract_grob_set(tuplet.map(Spanner::grob), sym!("note-columns"))?;
    let ref_stem = match select_reference_stem(me, &cols)? {
        Some(ref_stem) if knee_position_against_beam(me, ref_stem)? => ref_stem,
        // Return the bracket-based positioning.
        _ => {
            let Some(tuplet) = tuplet else { return null_dereference(SUBR, "the bracket of a tuplet number") };
            let x_positions = tuplet.get_property_interval(sym!("X-positions"), Interval::new(0.0, 0.0))?;
            return Ok(Value::real(x_positions.center()));
        }
    };

    // Horizontally centre the number on the beam.
    let Some(left_bound) = left_bound else { return null_dereference(SUBR, "a spanner bound") };
    let col_pos = left_bound.relative_coordinate(Some(commonx), Axis::X)?;
    let mut x_offset = bound_poss.center() - col_pos;

    // Consider possible collisions with adjacent note columns.
    let adj_cols = adjacent_note_columns(me, ref_stem)?;
    let mut number_ext = me.extent(Some(commonx), Axis::X)?;
    number_ext.translate(x_offset);
    let padding = me.get_property_real(sym!("padding"), 0.5)?;
    number_ext.widen(padding);

    for d in [LEFT, RIGHT] {
        if let Some(column) = adj_cols[d] {
            let nc_ext = column.extent(Some(commonx), Axis::X)?;
            let mut overlap = nc_ext;
            overlap.intersect(number_ext);
            let mut cor = 0.0;
            if !overlap.is_empty() {
                cor = overlap.length() * -d.sign();
            }
            x_offset += cor;
        }
    }

    Ok(Value::real(x_offset))
}

/// `Tuplet_number::calc_y_offset`, the Scheme callback `ly:tuplet-number::calc-y-offset`.
pub fn calc_y_offset(smob: Value) -> R {
    const SUBR: &str = "Tuplet_number::calc_y_offset";
    let Some(me) = Spanner::unsmob(smob) else { return null_dereference(SUBR, "an argument that is not a spanner") };
    let tuplet = bracket_of(me, SUBR)?;
    let positions = tuplet.get_property_interval(sym!("positions"), Interval::new(0.0, 0.0))?;
    let to_bracket = Value::real((positions.at(LEFT) + positions.at(RIGHT)) / 2.0);

    let Some(system) = me.get_system()? else {
        // The text names the bracket, as upstream.
        warn::programming_error("TupletBracket.Y-offset accessed before line breaking", "");
        return Ok(Value::int(0));
    };
    let commonx = Some(system.grob());
    let x_coord = me.relative_coordinate(commonx, Axis::X)?;
    let columns = extract_grob_set(Some(tuplet.grob()), sym!("note-columns"))?;
    let ref_stem = match select_reference_stem(me, &columns)? {
        Some(ref_stem) if knee_position_against_beam(me, ref_stem)? => ref_stem,
        _ => return Ok(to_bracket),
    };

    // First, the Y offset of the tuplet number as if it were positioned
    // at the reference stem.
    let mut commony = common_refpoint_of_array(&columns, Some(tuplet.grob()), Axis::Y);
    // Quirk: upstream calls `common_refpoint` on what may be a null
    // pointer here, which does not crash and gives a null pointer.
    commony = commony.and_then(|common| common.common_refpoint(Some(me.grob()), Axis::Y));
    let tuplets = extract_grob_set(Some(me.grob()), sym!("tuplets"))?;
    commony = common_refpoint_of_array(&tuplets, commony, Axis::Y);
    if let Some(st) = staff_symbol_referencer::get_staff_symbol(me.grob())? {
        commony = st.common_refpoint(commony, Axis::Y);
    }

    let ref_stem_ext = ref_stem.extent(commony, Axis::Y)?;
    let tuplet_y = tuplet.relative_coordinate(commony, Axis::Y)?;
    let ref_stem_dir = nonzero(get_grob_direction(ref_stem)?, SUBR)?;

    let mut y_offset = ref_stem_ext.at(ref_stem_dir) - tuplet_y;
    let padding = me.get_property_real(sym!("padding"), 0.5)?;
    let num_height = me.extent(commony, Axis::Y)?.length();

    y_offset = contract(ref_stem_dir.sign(), padding + num_height / 2.0, y_offset);

    // Now the vertical position of the number is adjusted to its actual
    // horizontal placement along the beam.
    let ref_stem_x = ref_stem.relative_coordinate(commonx, Axis::X)?;
    y_offset += calc_beam_y_shift(ref_stem, x_coord - ref_stem_x)?;

    // If the number is between the beam and the staff, it collides with
    // ledger lines; move it into the staff.
    if let Some(st) = staff_symbol_referencer::get_staff_symbol(ref_stem)? {
        let staff_ext_y = st.extent(commony, Axis::Y)?;
        let do_move =
            if ref_stem_dir == DOWN { ref_stem_ext.at(DOWN) > staff_ext_y.at(UP) } else { staff_ext_y.at(DOWN) > ref_stem_ext.at(UP) };
        if do_move {
            let ledger_domain =
                Interval::new(std_min(staff_ext_y.at(UP), ref_stem_ext.at(UP)), std_max(staff_ext_y.at(DOWN), ref_stem_ext.at(DOWN)));
            let mut num_y = me.extent(commony, Axis::Y)?;
            num_y.translate(y_offset);
            let mut num_ledger_overlap = num_y;
            num_ledger_overlap.intersect(ledger_domain);
            let line_thickness = staff_symbol_referencer::line_thickness(st)?;
            let staff_space = staff_symbol_referencer::staff_space(st)?;
            // The number will touch the outer staff line.
            if !num_ledger_overlap.is_empty() && num_ledger_overlap.length() > (staff_space / 2.0) {
                y_offset += contract(line_thickness, ref_stem_dir.sign(), staff_ext_y.at(-ref_stem_dir) - num_y.at(-ref_stem_dir));
            }
        }
    }

    // Now consider possible collisions with accidentals on the right: the
    // number is moved away from the beam.
    let adj_cols = adjacent_note_columns(me, ref_stem)?;

    let Some(right_col) = adj_cols[RIGHT] else { return Ok(Value::real(y_offset)) };

    // Collect the Y extents of the accidentals that overlap the number
    // along the X axis.
    let heads = extract_grob_set(Some(right_col), sym!("note-heads"))?;
    let mut colliding_acc_ext_y = Interval::EMPTY;

    for head in heads {
        if let Some(acc) = Grob::unsmob(head.get_object(sym!("accidental-grob"))?) {
            commony = commony.and_then(|common| common.common_refpoint(Some(acc), Axis::Y));
            let acc_ext_y = acc.extent(commony, Axis::Y)?;

            let mut num_ext_x = me.extent(commonx, Axis::X)?;
            num_ext_x.widen(padding);
            let mut overlap_x = num_ext_x;
            let acc_x = acc.extent(commonx, Axis::X)?;
            overlap_x.intersect(acc_x);

            if !overlap_x.is_empty() {
                colliding_acc_ext_y.unite(acc_ext_y);
            }
        }
    }
    // Does the number intersect vertically with the accidental Y extents
    // combined above?  If so, move it.
    let mut overlap_acc_y = colliding_acc_ext_y;
    let mut num_ext_y = me.extent(commony, Axis::Y)?;
    num_ext_y.translate(y_offset);
    overlap_acc_y.intersect(num_ext_y);

    if !overlap_acc_y.is_empty() {
        y_offset += contract(padding, ref_stem_dir.sign(), colliding_acc_ext_y.at(ref_stem_dir) - num_ext_y.at(-ref_stem_dir));
    }

    Ok(Value::real(y_offset))
}

/// `Tuplet_number::calc_cross_staff`: declared in tuplet-number.hh, but
/// defined nowhere upstream.
pub fn calc_cross_staff(arg1: Value) -> R {
    let _ = arg1;
    unported("Tuplet_number::calc_cross_staff")
}

pub(crate) fn init() {
    prim!("ly:tuplet-number::print", 1, 0, false, |a| print(a[0]));
    prim!("ly:tuplet-number::calc-x-offset", 1, 0, false, |a| calc_x_offset(a[0]));
    prim!("ly:tuplet-number::calc-y-offset", 1, 0, false, |a| calc_y_offset(a[0]));
}
