//! Lines between two objects, e.g. glissandi and text spanners
//! (lily/line-spanner.cc): the classes `Line_spanner` and
//! `Horizontal_line_spanner`.
//!
//! There are two types of non-vertical line spanners.  The normal ones
//! (such as `Glissando` and `VoiceFollower`) usually compute Y positions
//! automatically, relative to their vertical axis group.  The horizontal
//! ones (`TextSpanner`, `DynamicTextSpanner`, ...) do not compute
//! reference points: their Y values are relative to the spanner itself, so
//! they can be side-positioned without cyclic dependencies.

use lilypot_scheme::{R, Value, apply, error, number, prim, sym};

use crate::font::text_interface;
use crate::geometry::is_number_pair;
use crate::grob::{extract_grob_set, has_interface, robust_relative_extent};
use crate::layout::line_interface::{std_max, std_min};
use crate::layout::prelude::*;
use crate::layout::{axis_group_interface, line_interface, note_column, staff_symbol_referencer};
use crate::misc::{contract, contract_sub_mul};
use crate::scm::mangle_cxx_identifier;
use crate::stencil::as_stencil;

/// `ly_assoc_get (key, alist, default_value)` for a symbol `key`.
fn ly_assoc_get(key: Value, alist: Value, default_value: Value) -> R {
    assert_type(alist.is_pair() || alist.is_nil(), "ly_assoc_get", 2, alist, "list")?;
    let mut ls = alist;
    while let Some(cell) = ls.as_pair() {
        // `scm_assq` rejects an entry that is not a pair when it gets there.
        let Some(entry) = cell.car().as_pair() else { return error::wrong_type_expecting("assq", 2, "association list", alist) };
        if entry.car() == key {
            return Ok(entry.cdr());
        }
        ls = cell.cdr();
    }
    Ok(default_value)
}

/// `scm_acons`.
fn acons(key: Value, value: Value, alist: Value) -> Value {
    Value::cons(Value::cons(key, value), alist)
}

/// The error for a situation in which upstream dereferences a null pointer.
fn null_dereference<T>(function: &str, what: &str) -> R<T> {
    error::misc(function, "~a: GNU LilyPond dereferences a null pointer for ~a", &[Value::str(function), Value::str(what)])
}

/// `offsets_maybe`: the Y coordinates of two grobs, either of which may be
/// missing, relative to their common reference point, and that point.
fn offsets_maybe(grobs: Drul<Option<&'static Grob>>) -> R<(Drul<f64>, Option<&'static Grob>)> {
    let g1 = grobs[LEFT];
    let g2 = grobs[RIGHT];
    match (g1, g2) {
        (Some(g1), Some(g2)) => {
            let common = g1.common_refpoint(Some(g2), Axis::Y);
            let coord1 = g1.relative_coordinate(common, Axis::Y)?;
            let coord2 = g2.relative_coordinate(common, Axis::Y)?;
            Ok((Drul::new(coord1, coord2), common))
        }
        (Some(g1), None) => {
            let coord1 = g1.relative_coordinate(Some(g1), Axis::Y)?;
            // The 0.0 should not get used.
            Ok((Drul::new(coord1, 0.0), Some(g1)))
        }
        (None, Some(g2)) => {
            let coord2 = g2.relative_coordinate(Some(g2), Axis::Y)?;
            Ok((Drul::new(0.0, coord2), Some(g2)))
        }
        (None, None) => Ok((Drul::new(0.0, 0.0), None)),
    }
}

/// `Line_spanner::calc_bound_info`: `static SCM calc_bound_info (SCM, Direction, bool)`
pub fn calc_bound_info(smob: Value, dir: Direction, horizontal: bool) -> R {
    const FUNCTION: &str = "Line_spanner::calc_bound_info";
    // `LY_ASSERT_SMOB` with position 0: Guile leaves the position out of
    // the message.
    let Some(me) = Spanner::unsmob(smob) else {
        return error::scm_error(
            sym!("wrong-type-arg"),
            &mangle_cxx_identifier("calc_bound_info"),
            "Wrong type (expecting ~A): ~S",
            Value::list(&[Value::str("Spanner"), smob]),
            Value::list(&[smob]),
        );
    };
    let me_grob = me.grob();

    let bound_item = me.get_bound(dir)?;

    let bound_details = me.get_property(sym!("bound-details"))?;

    let mut details = ly_assoc_get(if dir == LEFT { sym!("left") } else { sym!("right") }, bound_details, Value::FALSE)?;

    // Not `bound_item->break_status_dir ()`: a spanner running to the end
    // of the piece has a broken right bound, but should not get details
    // from right-broken.
    let checker = if dir == LEFT { lily!("unbroken-or-first-broken-spanner?") } else { lily!("unbroken-or-last-broken-spanner?") };
    let unfinished_at_bound = !to_bool(apply(checker, &[smob])?);
    if unfinished_at_bound {
        let extra = ly_assoc_get(if dir == LEFT { sym!("left-broken") } else { sym!("right-broken") }, bound_details, Value::NIL)?;

        let Some(extra_items) = extra.list_to_vec() else { return error::wrong_type("append", 1, extra) };
        details = Value::list_with_tail(&extra_items, if details.is_false() { Value::NIL } else { details });
    }

    if details.is_false() {
        details = ly_assoc_get(sym!("default"), bound_details, Value::NIL)?;
    }

    let text = ly_assoc_get(sym!("text"), details, Value::FALSE)?;
    if text_interface::is_markup(text)? {
        details = acons(sym!("stencil"), text_interface::grob_interpret_markup(me_grob, text)?.to_value(), details);
    }

    if !number::is_number(ly_assoc_get(sym!("X"), details, Value::FALSE)?) {
        let Some(left_bound) = me.get_bound(LEFT)? else { return null_dereference(FUNCTION, "the left bound") };
        let commonx = left_bound.common_refpoint(me.get_bound(RIGHT)?.map(Item::grob), Axis::X);
        let commonx = me.common_refpoint(commonx, Axis::X);

        let attach_scm = ly_assoc_get(sym!("attach-dir"), details, Value::FALSE)?;
        let attach = Direction::from_value(attach_scm);

        let mut bound_grob = bound_item.map(Item::grob);
        let end_note = ly_assoc_get(sym!("end-on-note"), details, Value::FALSE)?;
        if to_bool(end_note) && unfinished_at_bound {
            let columns = extract_grob_set(Some(me_grob), sym!("note-columns"))?;
            if !columns.is_empty() {
                bound_grob = if dir == LEFT { columns.first().copied() } else { columns.last().copied() };
            }
        }

        let Some(bound_grob) = bound_grob else { return null_dereference(FUNCTION, "the bound") };
        let bound_extent = if has_interface(Some(bound_grob), sym!("paper-column-interface")) {
            // Deviation: the reference point of
            // `Axis_group_interface::generic_bound_extent` is not optional here.
            let Some(commonx) = commonx else { return null_dereference(FUNCTION, "the common X reference point of the bounds") };
            axis_group_interface::generic_bound_extent(bound_grob, Some(commonx), Axis::X)?
        } else {
            robust_relative_extent(bound_grob, commonx, Axis::X)?
        };
        let mut x_coord = bound_extent.linear_combination(attach.sign());

        let end_acc = ly_assoc_get(sym!("end-on-accidental"), details, Value::FALSE)?;
        if to_bool(end_acc) {
            let mut maybe_note_column = None;
            // If the bound is already a note column, use it.
            if has_interface(Some(bound_grob), sym!("note-column-interface")) {
                maybe_note_column = Some(bound_grob);
            } else {
                // The bound may be a note head or rest, so try the parent
                // axis group.
                let ag = Grob::unsmob(bound_grob.get_object(sym!("axis-group-parent-Y"))?);
                if has_interface(ag, sym!("note-column-interface")) {
                    maybe_note_column = ag;
                }
            }
            if let Some(note_column) = maybe_note_column
                && let Some(acc_placement) = note_column::accidentals(note_column)?
            {
                x_coord = robust_relative_extent(acc_placement, commonx, Axis::X)?.linear_combination(attach.sign());
            }
        }

        let dot = Grob::unsmob(bound_grob.get_object(sym!("dot"))?);
        if let Some(dot) = dot
            && to_bool(ly_assoc_get(sym!("start-at-dot"), details, Value::FALSE)?)
        {
            x_coord = robust_relative_extent(dot, commonx, Axis::X)?.linear_combination(attach.sign());
        }

        let adj = ly_assoc_get(sym!("adjust-on-neighbor"), details, Value::FALSE)?;
        if to_bool(adj) {
            let sym = if dir == LEFT { sym!("left-neighbor") } else { sym!("right-neighbor") };
            if let Some(neighbor) = Grob::unsmob(me.get_object(sym)?) {
                let neighbor_ext = neighbor.extent(commonx, Axis::X)?;
                let neighbor_x = neighbor_ext.at(-dir);
                x_coord = if dir == LEFT { std_max(x_coord, neighbor_x) } else { std_min(x_coord, neighbor_x) };
            }
        }

        details = acons(sym!("X"), Value::real(x_coord), details);
    }

    let common_y: Option<&'static Grob>;
    if horizontal {
        common_y = Some(me_grob);
    } else {
        let y_needed = !number::is_number(ly_assoc_get(sym!("Y"), details, Value::FALSE)?);
        // Even when no Y value needs computing, part of the code below
        // runs in order to convey a reference point, which makes user
        // tweaks to the Y value relative to the relevant staff in the
        // case of cross-staff line spanners.
        let mut y = 0.0;

        if unfinished_at_bound {
            // The slope of something like a glissando that is broken
            // across several systems is made continuous: all pieces get
            // the same slope, chosen such that it could be one line if the
            // systems were stuck together in a row.  For this, vertical
            // coordinates on two different systems are brought to a common
            // reference: the vertical axis group of the staff, which is
            // broken just like the glissando.  For a cross-staff glissando
            // the distance between the two staves can vary across the
            // break, so there is no obvious choice; this code aligns the
            // middles of each pair of staves.
            let Some(orig) = me.original() else { return null_dereference(FUNCTION, "the original of a broken spanner") };
            let sys_here = me_grob.get_system()?;
            let broken_intos = orig.broken_intos();
            let mut extreme_bounds: Drul<Option<Item>> = Drul::new(None, None);
            let mut extreme_bound_groups: Drul<Option<&'static Grob>> = Drul::new(None, None);
            for d in [LEFT, RIGHT] {
                let extreme = if d == LEFT { broken_intos.first() } else { broken_intos.last() };
                let Some(extreme) = extreme else { return null_dereference(FUNCTION, "the pieces of a broken spanner") };
                extreme_bounds[d] = extreme.get_bound(d)?;
                extreme_bound_groups[d] = Grob::get_vertical_axis_group(extreme_bounds[d].map(Item::grob));
                if extreme_bound_groups[d].is_none() {
                    warn::programming_error("extremal broken spanner's bound has no parent vertical axis group", "");
                    return Ok(details);
                }
            }
            let Some(extreme_bound) = extreme_bounds[dir] else { return null_dereference(FUNCTION, "an extremal bound") };
            let sys_there = extreme_bound.grob().get_system()?;
            let mut extreme_bound_groups_here: Drul<Option<&'static Grob>> = Drul::new(None, None);
            let mut extreme_bound_groups_there: Drul<Option<&'static Grob>> = Drul::new(None, None);
            for d in [LEFT, RIGHT] {
                let group = extreme_bound_groups[d].expect("checked above");
                let Some(group_orig) = group.original() else {
                    return null_dereference(FUNCTION, "the original of a vertical axis group");
                };
                let (Some(sys_here), Some(sys_there)) = (sys_here, sys_there) else {
                    return null_dereference(FUNCTION, "the system of a broken spanner");
                };
                // Missing if the corresponding staff ended prematurely or
                // started after the beginning of the score.
                extreme_bound_groups_here[d] = group_orig.find_broken_piece(sys_here)?;
                // May be missing for the direction other than `dir`.
                extreme_bound_groups_there[d] = group_orig.find_broken_piece(sys_there)?;
            }
            let (offsets_here, common_here) = offsets_maybe(extreme_bound_groups_here)?;
            let (offsets_there, common_there) = offsets_maybe(extreme_bound_groups_there)?;

            if y_needed {
                // All the edge cases that can happen when staves are added
                // or removed midway.
                assert!(extreme_bound_groups_there[dir].is_some(), "the extremal bound has a vertical axis group on its system");
                if extreme_bound_groups_here[dir].is_none() && extreme_bound_groups_here[-dir].is_none() {
                    // If neither of the staves is present on this system,
                    // just disappear.  This can happen with contorted
                    // input that starts a glissando, stops that staff,
                    // then later spawns another staff and ends the
                    // glissando there.
                    me.suicide();
                    return Ok(Value::UNSPECIFIED);
                }
                let offset_here;
                let offset_there;
                if extreme_bound_groups_there[-dir].is_some() {
                    if extreme_bound_groups_here[dir].is_some() && extreme_bound_groups_here[-dir].is_some() {
                        offset_here = (offsets_here[LEFT] + offsets_here[RIGHT]) / 2.0;
                        offset_there = (offsets_there[LEFT] + offsets_there[RIGHT]) / 2.0;
                    } else if extreme_bound_groups_here[dir].is_some() {
                        offset_here = offsets_here[dir];
                        offset_there = offsets_there[dir];
                    } else {
                        offset_here = offsets_here[-dir];
                        offset_there = offsets_there[-dir];
                    }
                } else if extreme_bound_groups_here[dir].is_some() {
                    offset_here = offsets_here[dir];
                    offset_there = offsets_there[dir];
                } else {
                    offset_here = offsets_here[-dir];
                    offset_there = offsets_there[dir];
                }
                let extent = extreme_bound.extent(common_there, Axis::Y)?;
                let coord_there = extent.center();
                y = coord_there - offset_there + offset_here;
            }
            if let Some(group_here) = extreme_bound_groups_here[dir] {
                common_y = Some(group_here);
                if y_needed {
                    y -= offsets_here[dir];
                }
            } else {
                common_y = common_here;
            }
        } else {
            let Some(bound_item) = bound_item else { return null_dereference(FUNCTION, "the bound") };
            let mut group = Grob::get_vertical_axis_group(Some(bound_item.grob()));
            if group.is_none() {
                warn::programming_error("bound item has no parent vertical axis group", "");
                group = Some(bound_item.grob());
            }
            common_y = group;
            if y_needed {
                let ii = bound_item.extent(common_y, Axis::Y)?;
                if !ii.is_empty() {
                    y = ii.center();
                }
            }
        }

        if y_needed {
            let extra_dy = me.get_property_real(sym!("extra-dy"), 0.0)?;
            y += dir.sign() * extra_dy / 2.0;
            details = acons(sym!("Y"), Value::real(y), details);
        }
    }
    let Some(common_y) = common_y else { return null_dereference(FUNCTION, "the common Y reference point") };
    Ok(acons(sym!("common-Y"), common_y.self_scm(), details))
}

/// `Line_spanner::calc_right_bound_info`, the Scheme callback `ly:line-spanner::calc-right-bound-info`.
pub fn calc_right_bound_info(smob: Value) -> R {
    calc_bound_info(smob, RIGHT, false)
}

/// `Line_spanner::calc_left_bound_info`, the Scheme callback `ly:line-spanner::calc-left-bound-info`.
pub fn calc_left_bound_info(smob: Value) -> R {
    calc_bound_info(smob, LEFT, false)
}

/// `Horizontal_line_spanner::calc_right_bound_info`, the Scheme callback
/// `ly:horizontal-line-spanner::calc-right-bound-info`.
pub fn horizontal_calc_right_bound_info(smob: Value) -> R {
    calc_bound_info(smob, RIGHT, true)
}

/// `Horizontal_line_spanner::calc_left_bound_info`, the Scheme callback
/// `ly:horizontal-line-spanner::calc-left-bound-info`.
pub fn horizontal_calc_left_bound_info(smob: Value) -> R {
    calc_bound_info(smob, LEFT, true)
}

/// `Line_spanner::calc_left_bound_info_and_text (SCM, bool)`.
pub fn calc_left_bound_info_and_text_internal(smob: Value, horizontal: bool) -> R {
    let mut alist = calc_bound_info(smob, LEFT, horizontal)?;
    // `calc_bound_info` has checked the type.
    let me = Spanner::unsmob(smob).expect("spanner");

    let text = me.get_property(sym!("text"))?;
    if text_interface::is_markup(text)?
        && to_bool(apply(lily!("unbroken-or-first-broken-spanner?"), &[smob])?)
        && ly_assoc_get(sym!("stencil"), alist, Value::FALSE)?.is_false()
    {
        alist = acons(sym!("stencil"), text_interface::grob_interpret_markup(me.grob(), text)?.to_value(), alist);
    }

    Ok(alist)
}

/// `Line_spanner::calc_left_bound_info_and_text`, the Scheme callback
/// `ly:line-spanner::calc-left-bound-info-and-text`.
pub fn calc_left_bound_info_and_text(smob: Value) -> R {
    calc_left_bound_info_and_text_internal(smob, false)
}

/// `Horizontal_line_spanner::calc_left_bound_info_and_text`, the Scheme
/// callback `ly:horizontal-line-spanner::calc-left-bound-info-and-text`.
pub fn horizontal_calc_left_bound_info_and_text(smob: Value) -> R {
    calc_left_bound_info_and_text_internal(smob, true)
}

/// `Line_spanner::calc_cross_staff`, the Scheme callback `ly:line-spanner::calc-cross-staff`.
pub fn calc_cross_staff(smob: Value) -> R {
    const FUNCTION: &str = "Line_spanner::calc_cross_staff";
    let Some(me) = Spanner::unsmob(smob) else { return Ok(Value::FALSE) };

    let lb = me.get_bound(LEFT)?;
    let rb = me.get_bound(RIGHT)?;
    let (Some(lb), Some(rb)) = (lb, rb) else { return null_dereference(FUNCTION, "a bound") };
    let left_staff = staff_symbol_referencer::get_staff_symbol(lb.grob())?;
    let right_staff = staff_symbol_referencer::get_staff_symbol(rb.grob())?;
    Ok(Value::bool(left_staff != right_staff))
}

/// `Line_spanner::print`, the Scheme callback `ly:line-spanner::print`.
pub fn print(smob: Value) -> R {
    const FUNCTION: &str = "Line_spanner::print";
    // Upstream does not check the argument.
    let Some(me) = Spanner::unsmob(smob) else { return null_dereference(FUNCTION, "an argument that is not a spanner") };
    let me_grob = me.grob();

    // C++ leaves the order of these two property reads open; the oracle
    // reads the left one first.
    let left_info = me.get_property(sym!("left-bound-info"))?;
    let right_info = me.get_property(sym!("right-bound-info"))?;
    let bounds = Drul::new(left_info, right_info);

    let Some(left_bound) = me.get_bound(LEFT)? else { return null_dereference(FUNCTION, "the left bound") };
    let commonx = left_bound.common_refpoint(me.get_bound(RIGHT)?.map(Item::grob), Axis::X);
    let commonx = me.common_refpoint(commonx, Axis::X);

    let mut span_points = Drul::new(Offset::default(), Offset::default());

    for d in [LEFT, RIGHT] {
        span_points[d] = Offset::new(
            to_real(ly_assoc_get(sym!("X"), bounds[d], Value::FALSE)?, 0.0),
            to_real(ly_assoc_get(sym!("Y"), bounds[d], Value::FALSE)?, 0.0),
        );
    }

    let mut gaps = Drul::new(0.0, 0.0);
    let mut arrows = Drul::new(false, false);
    let mut stencils: Drul<Option<&'static Stencil>> = Drul::new(None, None);
    let mut common_y: Drul<&'static Grob> = Drul::new(me_grob, me_grob);

    // For the scaling of `padding` and `stencil-offset`.
    let magstep = 2.0_f64.powf(me.get_property_real(sym!("font-size"), 0.0)? / 6.0);

    for d in [LEFT, RIGHT] {
        gaps[d] = to_real(ly_assoc_get(sym!("padding"), bounds[d], Value::FALSE)?, 0.0);
        arrows[d] = to_bool(ly_assoc_get(sym!("arrow"), bounds[d], Value::FALSE)?);
        stencils[d] = as_stencil(ly_assoc_get(sym!("stencil"), bounds[d], Value::FALSE)?);
        match Grob::unsmob(ly_assoc_get(sym!("common-Y"), bounds[d], Value::FALSE)?) {
            Some(g) => common_y[d] = g,
            None => {
                warn::programming_error("no common-Y in bound details", "");
                common_y[d] = me_grob;
            }
        }
    }

    let my_common_y = common_y[LEFT].common_refpoint(Some(common_y[RIGHT]), Axis::Y);
    for d in [LEFT, RIGHT] {
        span_points[d].y += common_y[d].relative_coordinate(my_common_y, Axis::Y)?;
    }

    let normalized_endpoints = me.get_property_interval(sym!("normalized-endpoints"), Interval::new(0.0, 1.0))?;
    let y_length = span_points[RIGHT].y - span_points[LEFT].y;

    span_points[LEFT].y = contract(normalized_endpoints.at(LEFT), y_length, span_points[LEFT].y);
    span_points[RIGHT].y = contract_sub_mul(span_points[RIGHT].y, 1.0 - normalized_endpoints.at(RIGHT), y_length);

    let dz = span_points[RIGHT] - span_points[LEFT];
    let dz_dir = dz.direction();
    if gaps[LEFT] + gaps[RIGHT] > dz.length() {
        return Ok(Value::NIL);
    }

    let mut line = Stencil::default();
    for d in [LEFT, RIGHT] {
        span_points[d] += -d.sign() * gaps[d] * magstep * dz.direction();

        if let Some(stencil) = stencils[d] {
            let mut s = *stencil;
            let align = ly_assoc_get(sym!("stencil-align-dir-y"), bounds[d], Value::FALSE)?;
            let off = ly_assoc_get(sym!("stencil-offset"), bounds[d], Value::FALSE)?;

            if number::is_number(align) {
                s.align_to(Axis::Y, to_real(align, 0.0))?;
            }

            if is_number_pair(off) {
                s.translate(Offset::from_value(off) * magstep)?;
            }

            s.translate(span_points[d])?;

            line.add_stencil(&s);
        }
    }

    for d in [LEFT, RIGHT] {
        if let Some(stencil) = stencils[d]
            && !stencil.is_empty()
        {
            span_points[d] += dz_dir * (stencil.extent(Axis::X).at(-d) / dz_dir.x);
        }
    }

    let adjust = dz.direction() * staff_symbol_referencer::staff_space(me_grob)?;
    let line_left = span_points[LEFT] + if arrows[LEFT] { adjust * 1.4 } else { Offset::new(0.0, 0.0) };
    let line_right = span_points[RIGHT] - if arrows[RIGHT] { adjust * 0.55 } else { Offset::new(0.0, 0.0) };

    if line_right.x > line_left.x {
        line.add_stencil(&line_interface::line(me_grob, line_left, line_right)?);

        line.add_stencil(&line_interface::arrows(me_grob, span_points[LEFT], span_points[RIGHT], arrows[LEFT], arrows[RIGHT])?);
    }

    // C++ leaves the order of the two coordinate computations open.
    let x = me.relative_coordinate(commonx, Axis::X)?;
    let y = me.relative_coordinate(my_common_y, Axis::Y)?;
    line.translate(Offset::new(-x, -y))?;

    Ok(line.to_value())
}

pub(crate) fn init() {
    prim!("ly:line-spanner::calc-right-bound-info", 1, 0, false, |a| calc_right_bound_info(a[0]));
    prim!("ly:line-spanner::calc-left-bound-info", 1, 0, false, |a| calc_left_bound_info(a[0]));
    prim!("ly:horizontal-line-spanner::calc-right-bound-info", 1, 0, false, |a| horizontal_calc_right_bound_info(a[0]));
    prim!("ly:horizontal-line-spanner::calc-left-bound-info", 1, 0, false, |a| horizontal_calc_left_bound_info(a[0]));
    prim!("ly:line-spanner::calc-left-bound-info-and-text", 1, 0, false, |a| calc_left_bound_info_and_text(a[0]));
    prim!("ly:horizontal-line-spanner::calc-left-bound-info-and-text", 1, 0, false, |a| horizontal_calc_left_bound_info_and_text(a[0]));
    prim!("ly:line-spanner::calc-cross-staff", 1, 0, false, |a| calc_cross_staff(a[0]));
    prim!("ly:line-spanner::print", 1, 0, false, |a| print(a[0]));
}
