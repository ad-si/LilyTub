//! lily/tuplet-bracket.cc (lily/include/tuplet-bracket.hh)
//!
//! TODO upstream:
//! - the tuplet bracket should probably be subject to the same rules as
//!   beam sloping and quanting;
//! - there is no support for kneed brackets;
//! - number placement for parallel beams should be much more advanced: for
//!   sloped beams some extra horizontal offset must be introduced;
//! - number placement is usually done over the centre note, not the
//!   graphical centre.

use lilytub_scheme::{R, Value, error, number, prim, sym};

use crate::bezier::slur_shape;
use crate::font::text_interface;
use crate::grob::{add_bound_item, common_refpoint_of_array, extract_grob_set, has_interface, robust_relative_extent};
use crate::layout::beam::{
    bound, drul_or, grob_interpret_markup, interval_or, nonzero, null_dereference, refpoint, scale_drul, sign, std_max, std_min,
};
use crate::layout::directional_element_interface::get_grob_direction;
use crate::layout::prelude::*;
use crate::layout::{axis_group_interface, bracket, note_column, staff_symbol_referencer, stem};
use crate::misc::contract;
use crate::scm::index_get_cell;
use crate::stencil::{self, as_stencil};

/// `from_scm (v, Drul_array<bool> ())`: a pair of booleans.
fn bool_drul(v: Value) -> Drul<bool> {
    let is_bool = |b: Value| b == Value::TRUE || b == Value::FALSE;
    match v.as_pair() {
        Some(p) if is_bool(p.car()) && is_bool(p.cdr()) => Drul::new(to_bool(p.car()), to_bool(p.cdr())),
        _ => Drul::new(false, false),
    }
}

/// `minmax (d, a, b)`: the maximum for a positive direction, else the minimum.
fn minmax(d: Direction, a: f64, b: f64) -> f64 {
    if d == UP { std_max(a, b) } else { std_min(a, b) }
}

/// The item the bracket extends to horizontally: the stem of the bound
/// note column if it points in the direction of the bracket and is visible.
fn get_x_bound_item(me: Spanner, hdir: Direction, my_dir: Direction) -> R<Item> {
    // Upstream returns a null pointer if there is no bound, which all
    // callers dereference.
    let mut g = bound(me, hdir, "get_x_bound_item")?;
    if has_interface(Some(g.grob()), sym!("note-column-interface"))
        && note_column::get_stem(g.grob())?.is_some()
        && note_column::dir(g.grob())? == my_dir
        && let Some(s) = note_column::get_stem(g.grob())?
        && !stem::is_invisible(s.grob())?
        && as_stencil(s.get_property(sym!("stencil"))?).is_some()
    {
        g = s;
    }

    Ok(g)
}

/// `equal_bounds`: whether both spanners start and end in the same columns.
fn equal_bounds(s1: Option<Spanner>, s2: Spanner) -> R<bool> {
    let Some(s1) = s1 else { return Ok(false) };
    Ok(bound(s1, LEFT, "equal_bounds")?.get_column() == bound(s2, LEFT, "equal_bounds")?.get_column()
        && bound(s1, RIGHT, "equal_bounds")?.get_column() == bound(s2, RIGHT, "equal_bounds")?.get_column())
}

/// `Tuplet_bracket::bracket_basic_visibility`: `static bool bracket_basic_visibility (Spanner *me)`
pub fn bracket_basic_visibility(me: Spanner) -> R<bool> {
    const SUBR: &str = "Tuplet_bracket::bracket_basic_visibility";
    let par_beam = Spanner::unsmob(me.get_object(sym!("beam"))?); // may be none
    let equally_long = equal_bounds(par_beam, me)?;
    let mut bracket_visibility = !(par_beam.is_some() && equally_long);

    let bracket_vis_prop = me.get_property(sym!("bracket-visibility"))?;
    let bracket_prop = bracket_vis_prop.is_true();
    let if_no_beam = bracket_vis_prop == sym!("if-no-beam");
    let is_bool = bracket_vis_prop == Value::TRUE || bracket_vis_prop == Value::FALSE;

    if is_bool {
        bracket_visibility = bracket_prop;
    } else if if_no_beam {
        bracket_visibility = par_beam.is_none();
    }

    if !is_bool && !bracket_visibility {
        let bracket_over_heads = to_bool(me.get_property(sym!("visible-over-note-heads"))?);
        if bracket_over_heads {
            // The bracket is invisible here only if there is a beam.
            let Some(par_beam) = par_beam else { return null_dereference(SUBR, "the beam of a tuplet bracket") };
            if !to_bool(par_beam.get_property(sym!("knee"))?) {
                let default_dir = Direction::from_value(par_beam.get_property(sym!("direction"))?);
                let dir = get_grob_direction(me.grob())?;

                if default_dir != dir {
                    bracket_visibility = true;
                }
            }
        }
    }

    // If the tuplet does not span any time, i.e. a single-note tuplet,
    // the bracket is hidden, but the number is still displayed, unless the
    // user has set bracket-visibility to #t.
    if !to_bool(bracket_vis_prop) {
        let left = bound(me, LEFT, SUBR)?;
        let right = bound(me, RIGHT, SUBR)?;
        let (Some(start_col), Some(end_col)) = (left.get_column(), right.get_column()) else {
            return null_dereference(SUBR, "the column of a spanner bound");
        };
        let start_mom = Moment::from_value(start_col.get_property(sym!("when"))?, Moment::ZERO);
        let end_mom = Moment::from_value(end_col.get_property(sym!("when"))?, Moment::ZERO);
        if start_mom == end_mom && left.break_status_dir() == CENTER {
            bracket_visibility = false;
        }
    }

    Ok(bracket_visibility)
}

/// `Tuplet_bracket::calc_x_positions`, the Scheme callback `ly:tuplet-bracket::calc-x-positions`.
pub fn calc_x_positions(smob: Value) -> R {
    const SUBR: &str = "Tuplet_bracket::calc_x_positions";
    let Some(me) = Spanner::unsmob(smob) else { return type_error("calc_x_positions", 1, smob, "Spanner") };
    let columns = extract_grob_set(Some(me.grob()), sym!("note-columns"))?;

    // FIXME upstream: get_system () should also work before line breaking.
    let Some(system) = me.get_system()? else {
        warn::programming_error("TupletBracket.X-positions requested before line breaking", "");
        return Ok(Interval::new(0.0, 0.0).to_value());
    };
    let commonx = system.grob();

    let dir = get_grob_direction(me.grob())?;

    let bounds = Drul::new(get_x_bound_item(me, LEFT, dir)?, get_x_bound_item(me, RIGHT, dir)?);

    let connect_to_other = bool_drul(me.get_property(sym!("connect-to-neighbor"))?);

    let span_note_heads = to_bool(me.get_property(sym!("span-all-note-heads"))?);
    let mut bracket_visibility = false;

    if span_note_heads {
        bracket_visibility = bracket_basic_visibility(me)?;
    }

    let mut x_span = Interval::EMPTY;
    for d in [LEFT, RIGHT] {
        let note_column_parent = if bracket_visibility { bounds[d].get_x_parent() } else { None }
            .filter(|parent| has_interface(Some(parent), sym!("note-column-interface")));
        *x_span.at_mut(d) = match note_column_parent {
            Some(parent) => axis_group_interface::generic_bound_extent(parent, Some(commonx), Axis::X)?.at(d),
            None => axis_group_interface::generic_bound_extent(bounds[d].grob(), Some(commonx), Axis::X)?.at(d),
        };

        if connect_to_other[d] {
            let overshoot = me.get_property_interval(sym!("break-overshoot"), Interval::new(-0.5, 0.0))?;

            if d == RIGHT {
                *x_span.at_mut(d) += d.sign() * overshoot.at(d);
            } else {
                *x_span.at_mut(d) = (if bounds[d].break_status_dir() != CENTER {
                    axis_group_interface::generic_bound_extent(bounds[d].grob(), Some(commonx), Axis::X)?.at(-d)
                } else {
                    robust_relative_extent(bounds[d].grob(), Some(commonx), Axis::X)?.at(-d)
                }) - overshoot.at(LEFT);
            }
        } else if d == RIGHT
            && (match columns.last() {
                None => true,
                Some(last) => {
                    let Some(last) = last.as_item() else { return null_dereference(SUBR, "a note column that is not an item") };
                    bounds[d].get_column() != last.get_column()
                }
            })
        {
            // We're connecting to a column, for the last bit of a broken
            // fullLength bracket.
            let mut padding = me.get_property_real(sym!("full-length-padding"), 1.0)?;

            if bounds[d].break_status_dir() != CENTER {
                padding = 0.0;
            }

            let mut coord = bounds[d].relative_coordinate(Some(commonx), Axis::X)?;
            if to_bool(me.get_property(sym!("full-length-to-extent"))?) {
                coord = robust_relative_extent(bounds[d].grob(), Some(commonx), Axis::X)?.at(LEFT);
            }

            coord = std_max(coord, x_span.at(LEFT));

            *x_span.at_mut(d) = coord - padding;
        }
    }

    x_span.translate(-bound(me, LEFT, SUBR)?.relative_coordinate(Some(commonx), Axis::X)?);
    Ok(x_span.to_value())
}

/// `make_tuplet_slur`.
pub fn make_tuplet_slur(me: &'static Grob, mut left_cp: Offset, mut right_cp: Offset, shorten: Drul<f64>) -> R<Stencil> {
    let dz = right_cp - left_cp;
    let length = dz.length();

    left_cp += shorten[LEFT] / length * dz;
    right_cp -= shorten[RIGHT] / length * dz;

    let shortened_dz = right_cp - left_cp;
    let shortened_length = shortened_dz.length();

    // First, get a horizontal curve.  It points upwards.
    let height_limit = 1.5;
    let ratio = 0.33;
    let mut curve = slur_shape(shortened_length, height_limit, ratio);

    // Flip the curve if needed.
    let dir = get_grob_direction(me)?;
    curve.scale(1.0, dir.sign());

    // Rotate the curve to the proper incline.
    let height = right_cp[Axis::Y] - left_cp[Axis::Y];
    let slope = height / shortened_length;
    curve.rotate(slope.atan() * 180.0 / std::f64::consts::PI);

    // Move the rotated curve to the correct starting point.
    curve.translate(left_cp - curve.control[0]);

    let dash_definition = me.get_property(sym!("dash-definition"))?;
    let Some(layout) = me.layout() else { return null_dereference("make_tuplet_slur", "the layout of a grob") };
    let lt = layout.get_dimension(sym!("line-thickness"))?;
    let mut mol = stencil::slur(curve, lt, lt, dash_definition)?;

    if let Some(number_grob) = Grob::unsmob(me.get_object(sym!("tuplet-number"))?) {
        let padding = number_grob.get_property_real(sym!("padding"), 0.3)?;
        mol.translate_axis(padding * dir.sign(), Axis::Y)?;
    }

    Ok(mol)
}

/// `Tuplet_bracket::print`, the Scheme callback `ly:tuplet-bracket::print`.
///
/// TODO upstream: if there is no bracket, but there is a (single) beam,
/// follow the beam precisely for determining the tuplet number location.
pub fn print(smob: Value) -> R {
    let Some(me) = Spanner::unsmob(smob) else { return type_error("print", 1, smob, "Spanner") };
    let mut mol = Stencil::default();

    let tuplet_slur = me.get_property(sym!("tuplet-slur"))?.is_true();

    let mut bracket_visibility = bracket_basic_visibility(me)?;
    let bracket_vis_prop = me.get_property(sym!("bracket-visibility"))?;

    // Don't print a tuplet bracket and number if no X or Y positions were
    // calculated.
    let scm_x_span = me.get_property(sym!("X-positions"))?;
    let scm_positions = me.get_property(sym!("positions"))?;
    if !scm_x_span.is_pair() || !scm_positions.is_pair() {
        me.suicide();
        return Ok(Value::NIL);
    }

    let x_span = interval_or(scm_x_span, Interval::new(0.0, 0.0));
    let positions = interval_or(scm_positions, Interval::new(0.0, 0.0));

    let points = Drul::new(Offset::new(x_span.at(LEFT), positions.at(LEFT)), Offset::new(x_span.at(RIGHT), positions.at(RIGHT)));

    let number_grob = Grob::unsmob(me.get_object(sym!("tuplet-number"))?);

    // Don't print the bracket when it would be smaller than the number,
    // unless the user has set bracket-visibility to #t.
    let mut gap = 0.0;
    if bracket_visibility && let Some(number_grob) = number_grob {
        let ext = number_grob.extent(Some(number_grob), Axis::X)?;
        if !ext.is_empty() {
            gap = ext.length() + 1.0;

            if !to_bool(bracket_vis_prop) && gap > x_span.length() {
                bracket_visibility = false;
            }
        }
    }

    if bracket_visibility {
        let zero = Drul::new(0.0, 0.0);

        let mut shorten = drul_or(me.get_property(sym!("shorten-pair"))?, zero);

        let ss = staff_symbol_referencer::staff_space(me.grob())?;
        scale_drul(&mut shorten, ss);

        if tuplet_slur {
            let brack = make_tuplet_slur(me.grob(), points[LEFT], points[RIGHT], shorten)?;
            mol.add_stencil(&brack);
        } else {
            let mut edge_stencils = Drul::new(Stencil::default(), Stencil::default());

            let mut height = drul_or(me.get_property(sym!("edge-height"))?, zero);
            let mut flare = drul_or(me.get_property(sym!("bracket-flare"))?, zero);
            let dir = get_grob_direction(me.grob())?;

            scale_drul(&mut height, -ss * dir.sign());
            scale_drul(&mut flare, ss);

            let connect_to_other = bool_drul(me.get_property(sym!("connect-to-neighbor"))?);

            for d in [LEFT, RIGHT] {
                if connect_to_other[d] {
                    height[d] = 0.0;
                    flare[d] = 0.0;
                    shorten[d] = 0.0;

                    let edge_text = me.get_property(sym!("edge-text"))?;

                    if edge_text.is_pair() {
                        let text = index_get_cell(edge_text, d)?;
                        if text_interface::is_markup(text)? {
                            let mut es = grob_interpret_markup(me.grob(), text)?;
                            es.translate_axis(x_span.at(d) - x_span.at(LEFT), Axis::X)?;
                            edge_stencils[d] = es;
                        }
                    }
                }
            }

            // (Upstream tests for the tuplet slur once more here, in vain.)
            // 0.1: more space at the right due to italics.
            // TODO upstream: use the italic correction of the font.
            let mut brack = bracket::make_bracket(
                me.grob(),
                Axis::Y,
                points[RIGHT] - points[LEFT],
                height,
                Interval::new(-0.5, 0.5) * gap + 0.1,
                flare,
                shorten,
            )?;

            for d in [LEFT, RIGHT] {
                if !edge_stencils[d].is_empty() {
                    brack.add_stencil(&edge_stencils[d]);
                }
            }

            mol.add_stencil(&brack);
            mol.translate(points[LEFT])?;
        }
    }
    Ok(mol.to_value())
}

/// `Tuplet_bracket::get_bounds`: the outer note columns that are not rests.
pub fn get_bounds(me: &'static Grob) -> R<Drul<Option<&'static Grob>>> {
    let columns = extract_grob_set(Some(me), sym!("note-columns"))?;
    let mut l = 0;
    while l < columns.len() && note_column::has_rests(columns[l])? {
        l += 1;
    }

    let mut r = columns.len();
    while r > l && note_column::has_rests(columns[r - 1])? {
        r -= 1;
    }

    Ok(if l < r { Drul::new(Some(columns[l]), Some(columns[r - 1])) } else { Drul::new(None, None) })
}

/// `Tuplet_bracket::calc_position_and_height`:
/// `static void calc_position_and_height (Spanner *, Real *, Real *dy)`.
///
/// Uses the first and the last note for the slope, and then corrects for
/// disturbing notes in between.  `offset` and `dy` keep their values if
/// the bracket is not on a system yet.
pub fn calc_position_and_height(me: Spanner, offset: &mut f64, dy: &mut f64) -> R<()> {
    const SUBR: &str = "Tuplet_bracket::calc_position_and_height";
    let columns = extract_grob_set(Some(me.grob()), sym!("note-columns"))?;
    let tuplets = extract_grob_set(Some(me.grob()), sym!("tuplets"))?;

    let mut commony = common_refpoint_of_array(&columns, Some(me.grob()), Axis::Y);
    commony = common_refpoint_of_array(&tuplets, commony, Axis::Y);
    if let Some(st) = staff_symbol_referencer::get_staff_symbol(me.grob())? {
        commony = st.common_refpoint(commony, Axis::Y);
    }
    let my_offset = me.relative_coordinate(commony, Axis::Y)?;

    // FIXME upstream: get_system () should also work before line breaking.
    let Some(system) = me.get_system()? else {
        warn::programming_error("TupletBracket.positions requested before line breaking", "");
        return Ok(());
    };
    let commonx = Some(system.grob());

    let mut staff = Interval::EMPTY;
    let st = staff_symbol_referencer::get_staff_symbol(me.grob())?;

    // staff-padding does not work correctly on cross-staff tuplets,
    // because it only considers one staff symbol.  Until this works, it is
    // disabled.
    if let Some(st) = st
        && !to_bool(me.get_property(sym!("cross-staff"))?)
    {
        let pad = me.get_property_real(sym!("staff-padding"), -1.0)?;
        if pad >= 0.0 {
            staff = st.extent(commony, Axis::Y)?;
            staff.translate(-my_offset);
            staff.widen(pad);
        }
    }

    let dir = get_grob_direction(me.grob())?;

    let par_beam = Grob::unsmob(me.get_object(sym!("beam"))?); // may be none

    let lgr = get_x_bound_item(me, LEFT, dir)?;
    let rgr = get_x_bound_item(me, RIGHT, dir)?;
    let x0 = robust_relative_extent(lgr.grob(), commonx, Axis::X)?.at(LEFT);
    let x1 = robust_relative_extent(rgr.grob(), commonx, Axis::X)?.at(RIGHT);

    let max_slope_factor = me.get_property_real(sym!("max-slope-factor"), 0.0)?;

    let follow_beam = match par_beam {
        Some(par_beam) => get_grob_direction(par_beam)? == dir && !to_bool(par_beam.get_property(sym!("knee"))?),
        None => false,
    };

    let mut points: Vec<Offset> = Vec::new();
    if !columns.is_empty()
        && follow_beam
        && note_column::get_stem(columns[0])?.is_some()
        && note_column::get_stem(columns[columns.len() - 1])?.is_some()
    {
        let (Some(left_stem), Some(right_stem)) = (note_column::get_stem(columns[0])?, note_column::get_stem(columns[columns.len() - 1])?)
        else {
            return null_dereference(SUBR, "the stem of a note column");
        };
        let stems = Drul::new(left_stem.grob(), right_stem.grob());

        let mut poss = Interval::EMPTY;
        for side in [LEFT, RIGHT] {
            // Trigger setting of stem lengths if necessary.
            if let Some(beam) = stem::get_beam(stems[side])? {
                beam.get_property(sym!("quantized-positions"))?;
            }
            let ext = stems[side].extent(Some(stems[side]), Axis::Y)?;
            *poss.at_mut(side) =
                ext.at(nonzero(get_grob_direction(stems[side])?, SUBR)?) + stems[side].parent_relative(commony, Axis::Y)?;
        }

        *dy = poss.at(RIGHT) - poss.at(LEFT);

        points.push(Offset::new(stems[LEFT].relative_coordinate(commonx, Axis::X)? - x0, poss.at(LEFT)));
        points.push(Offset::new(stems[RIGHT].relative_coordinate(commonx, Axis::X)? - x0, poss.at(RIGHT)));
    } else {
        // Use the outer non-rest columns to determine the slope.
        let bounds = get_bounds(me.grob())?;
        if let (Some(left_col), Some(right_col)) = (bounds[LEFT], bounds[RIGHT]) {
            let mut rv = note_column::cross_staff_extent(right_col, refpoint(commony, SUBR)?)?;
            let mut lv = note_column::cross_staff_extent(left_col, refpoint(commony, SUBR)?)?;
            rv.unite(staff);
            lv.unite(staff);

            let dir = nonzero(dir, SUBR)?;
            let graphical_dy = rv.at(dir) - lv.at(dir);

            let ls = note_column::head_positions_interval(left_col)?;
            let rs = note_column::head_positions_interval(right_col)?;

            let musical_dy_up = f64::from(rs.at(UP).wrapping_sub(ls.at(UP)));
            let musical_dy_down = f64::from(rs.at(DOWN).wrapping_sub(ls.at(DOWN)));

            if sign(musical_dy_up) != sign(musical_dy_down) || sign(graphical_dy) != sign(musical_dy_down) {
                *dy = 0.0;
            } else {
                *dy = graphical_dy;
            }
        } else {
            *dy = 0.0;
        }

        let mut x = 0.0;
        for column in &columns {
            let note_ext = note_column::cross_staff_extent(column, refpoint(commony, SUBR)?)?;
            x = column.relative_coordinate(commonx, Axis::X)? - x0;

            points.push(Offset::new(x, note_ext.at(nonzero(dir, SUBR)?)));
        }

        let last_x = x;

        if *dy != 0.0 {
            let mut slope = (*dy / (x1 - x0)).abs();
            let max_slope;
            let max_dy = max_slope_factor * last_x * f64::from(sign(*dy));
            let beam_slope;
            let mut sub_x0 = 0.0;
            let mut sub_x1 = 0.0;

            let mut beam_positions = Drul::new(0.0, 0.0);

            if let Some(par_beam) = par_beam {
                beam_positions = drul_or(par_beam.get_property(sym!("quantized-positions"))?, Drul::new(0.0, 0.0));
            } else {
                for column in columns.iter().rev() {
                    if let Some(stem) = note_column::get_stem(column)?
                        && let Some(beam) = stem::get_beam(stem.grob())?
                    {
                        beam_positions = drul_or(beam.get_property(sym!("quantized-positions"))?, Drul::new(0.0, 0.0));
                        sub_x0 = robust_relative_extent(beam.grob(), commonx, Axis::X)?.at(LEFT);
                        sub_x1 = robust_relative_extent(beam.grob(), commonx, Axis::X)?.at(RIGHT);
                        break;
                    }
                }
            }

            let beam_dy = beam_positions[RIGHT] - beam_positions[LEFT];

            if beam_dy != 0.0 {
                if sub_x1 == 0.0 {
                    beam_slope = (beam_dy / (x1 - x0)).abs();
                } else {
                    beam_slope = (beam_dy / (sub_x1 - sub_x0)).abs();
                }

                if beam_slope != 0.0 {
                    max_slope = std_max(beam_slope, max_slope_factor);
                } else {
                    max_slope = max_slope_factor;
                }

                slope = std_min(slope, max_slope);

                if dy.abs() > max_dy.abs() {
                    if (*dy * slope).abs() <= max_dy.abs() {
                        *dy *= slope;
                    } else {
                        *dy = max_dy;
                    }
                }
            } else if dy.abs() > max_dy.abs() {
                *dy = max_dy;
            }
        }
    }

    if !follow_beam {
        let dir = nonzero(dir, SUBR)?;
        // As upstream: not a number if x0 is not finite.
        #[allow(clippy::eq_op)]
        points.push(Offset::new(x0 - x0, staff.at(dir)));
        points.push(Offset::new(x1 - x0, staff.at(dir)));
    }

    // This is a slight hack.  Two encompass points are computed from the
    // bounding box of the smaller tuplets, assuming that the smaller
    // bracket is 1.0 space high.
    let ss = staff_symbol_referencer::staff_space(me.grob())?;
    for tuplet in &tuplets {
        let tuplet_x = tuplet.extent(commonx, Axis::X)?;
        let tuplet_y = tuplet.extent(commony, Axis::Y)?;

        if !tuplet.is_live() {
            continue;
        }

        let positions = drul_or(tuplet.get_property(sym!("positions"))?, Drul::new(0.0, 0.0));

        let other_dy = positions[RIGHT] - positions[LEFT];

        for d in [LEFT, RIGHT] {
            let y = tuplet_y.linear_combination(f64::from(d.0 * sign(other_dy)));

            // Padding is not taken into account for nested tuplets: the
            // edges can come very close to the stems.
            points.push(Offset::new(tuplet_x.at(d) - x0, y));
        }

        // Check for number-on-bracket collisions.
        if let Some(number) = Grob::unsmob(tuplet.get_object(sym!("tuplet-number"))?) {
            let x_ext = robust_relative_extent(number, commonx, Axis::X)?;
            let y_ext = robust_relative_extent(number, commony, Axis::Y)?;
            points.push(Offset::new(x_ext.center() - x0, y_ext.at(nonzero(dir, SUBR)?)));
        }
    }

    if to_bool(me.get_property(sym!("avoid-scripts"))?) && !number::is_number(me.get_property(sym!("outside-staff-priority"))?) {
        let scripts = extract_grob_set(Some(me.grob()), sym!("scripts"))?;
        for script in scripts {
            if !script.is_live() {
                continue;
            }
            if number::is_number(script.get_property(sym!("outside-staff-priority"))?) {
                continue;
            }

            // A script that avoids slurs is assumed not to be placed
            // under a tuplet bracket.
            if Grob::unsmob(script.get_object(sym!("slur"))?).is_some() {
                continue;
            }

            let script_x = robust_relative_extent(script, commonx, Axis::X)?;
            let script_y = robust_relative_extent(script, commony, Axis::Y)?;

            points.push(Offset::new(script_x.center() - x0, script_y.at(nonzero(dir, SUBR)?)));
        }
    }

    *offset = -dir.sign() * f64::INFINITY;
    let factor = if columns.len() > 1 { 1.0 / (x1 - x0) } else { 1.0 };
    for point in &points {
        let x = point[Axis::X];
        let tuplety = contract((*dy) * x, factor, my_offset);

        if point[Axis::Y] * dir.sign() > (*offset + tuplety) * dir.sign() {
            *offset = point[Axis::Y] - tuplety;
        }
    }

    let padding = me.get_property(sym!("padding"))?;
    let padding = match number::to_f64(padding) {
        Some(padding) => padding,
        None => return error::wrong_type("", 1, padding),
    };
    *offset = contract(padding, dir.sign(), *offset);

    // Horizontal brackets should not collide with staff lines.  This does
    // not seem to support cross-staff tuplets at the moment.
    if dy.abs() < 0.01 {
        // Quantize, then do the collision check.
        *offset /= 0.5 * ss;

        let mut staff_span = staff_symbol_referencer::staff_span(me.grob())?;

        // Include in the staff span also the tuplet brackets that might
        // collide with the extremal staff lines.
        staff_span.widen(ss);

        if staff_span.contains(*offset) {
            // Round to a staff line or the middle of a staff space.
            *offset = offset.round_ties_even();
            if staff_symbol_referencer::on_line(me.grob(), *offset as i32)? {
                *offset += dir.sign();
            }
        }

        *offset *= 0.5 * ss;
    }
    Ok(())
}

/// `Tuplet_bracket::calc_direction`, the Scheme callback `ly:tuplet-bracket::calc-direction`.
pub fn calc_direction(smob: Value) -> R {
    let me = assert_smob::<Grob>("calc_direction", 1, smob, "Grob")?;
    let dir = get_default_dir(me)?;
    Ok(dir.to_value())
}

/// `Tuplet_bracket::calc_positions`, the Scheme callback `ly:tuplet-bracket::calc-positions`.
pub fn calc_positions(smob: Value) -> R {
    let Some(me) = Spanner::unsmob(smob) else { return type_error("calc_positions", 1, smob, "Spanner") };

    let mut dy = 0.0;
    let mut offset = 0.0;
    calc_position_and_height(me, &mut offset, &mut dy)?;

    Ok(Value::cons(Value::real(offset), Value::real(offset + dy)))
}

/// `Tuplet_bracket::get_default_dir`: similar to that of beams?
pub fn get_default_dir(me: &'static Grob) -> R<Direction> {
    const SUBR: &str = "Tuplet_bracket::get_default_dir";
    let mut dirs = Drul::new(0i32, 0i32);
    let columns = extract_grob_set(Some(me), sym!("note-columns"))?;
    for nc in &columns {
        if note_column::has_rests(nc)? {
            continue;
        }
        let d = note_column::dir(nc)?;
        if d != CENTER {
            dirs[d] += 1;
        }
    }

    if dirs[UP] == dirs[DOWN] {
        if dirs[UP] == 0 {
            return Ok(UP);
        }
        let Some(staff) = staff_symbol_referencer::get_staff_symbol(me)? else { return Ok(UP) };
        let staff_extent = staff.extent(Some(staff), Axis::Y)?;
        let mut extremal_positions = Interval::EMPTY;
        for column in &columns {
            let d = nonzero(note_column::dir(column)?, SUBR)?;
            *extremal_positions.at_mut(d) =
                minmax(d, 1.0 * f64::from(note_column::head_positions_interval(column)?.at(d)), extremal_positions.at(d));
        }
        for d in [LEFT, RIGHT] {
            *extremal_positions.at_mut(d) = -d.sign() * (staff_extent.at(d) - extremal_positions.at(d));
        }

        return Ok(if extremal_positions.at(UP) <= extremal_positions.at(DOWN) { UP } else { DOWN });
    }

    Ok(if dirs[UP] > dirs[DOWN] { UP } else { DOWN })
}

/// `Tuplet_bracket::add_column`: `static void add_column (Spanner *me, Item *)`
pub fn add_column(me: Spanner, n: Item) -> R<()> {
    pointer_group_interface::add_grob(me.grob(), sym!("note-columns"), n.grob())?;
    add_bound_item(me, n.grob())
}

/// `Tuplet_bracket::add_script`: `static void add_script (Grob *me, Item *)`
pub fn add_script(me: &'static Grob, s: Item) -> R<()> {
    pointer_group_interface::add_grob(me, sym!("scripts"), s.grob())
}

/// `Tuplet_bracket::add_tuplet_bracket`: `static void add_tuplet_bracket (Grob *me, Grob *smaller_bracket)`
pub fn add_tuplet_bracket(me: &'static Grob, smaller_bracket: &'static Grob) -> R<()> {
    pointer_group_interface::add_grob(me, sym!("tuplets"), smaller_bracket)
}

/// `Tuplet_bracket::calc_cross_staff`, the Scheme callback `ly:tuplet-bracket::calc-cross-staff`.
pub fn calc_cross_staff(smob: Value) -> R {
    let Some(me) = Spanner::unsmob(smob) else { return type_error("calc_cross_staff", 1, smob, "Spanner") };
    let cols = extract_grob_set(Some(me.grob()), sym!("note-columns"))?;
    let tuplets = extract_grob_set(Some(me.grob()), sym!("tuplets"))?;

    let mut commony = common_refpoint_of_array(&cols, Some(me.grob()), Axis::Y);
    commony = common_refpoint_of_array(&tuplets, commony, Axis::Y);
    if let Some(st) = staff_symbol_referencer::get_staff_symbol(me.grob())? {
        commony = st.common_refpoint(commony, Axis::Y);
    }
    if me.check_cross_staff(commony) {
        return Ok(Value::TRUE);
    }

    // Whether a parallel beam is used depends on whether the bracket is
    // going to be broken.  That is known only after line breaking, while
    // cross-staff must be known before.  Therefore the bracket is
    // conservatively marked as cross-staff if there is a potential beam.
    let par_beam = Grob::unsmob(me.get_object(sym!("potential-beam"))?); // may be none

    if let Some(par_beam) = par_beam
        && to_bool(par_beam.get_property(sym!("cross-staff"))?)
    {
        return Ok(Value::TRUE);
    }

    for col in cols {
        if let Some(stem) = Grob::unsmob(col.get_object(sym!("stem"))?)
            && to_bool(stem.get_property(sym!("cross-staff"))?)
        {
            return Ok(Value::TRUE);
        }
    }

    Ok(Value::FALSE)
}

/// `Tuplet_bracket::calc_connect_to_neighbors`: declared in
/// tuplet-bracket.hh, but defined nowhere upstream (the property is
/// computed in Scheme).
pub fn calc_connect_to_neighbors(arg1: Value) -> R {
    let _ = arg1;
    unported("Tuplet_bracket::calc_connect_to_neighbors")
}

pub(crate) fn init() {
    prim!("ly:tuplet-bracket::calc-direction", 1, 0, false, |a| calc_direction(a[0]));
    prim!("ly:tuplet-bracket::calc-positions", 1, 0, false, |a| calc_positions(a[0]));
    prim!("ly:tuplet-bracket::calc-x-positions", 1, 0, false, |a| calc_x_positions(a[0]));
    prim!("ly:tuplet-bracket::print", 1, 0, false, |a| print(a[0]));
    prim!("ly:tuplet-bracket::calc-cross-staff", 1, 0, false, |a| calc_cross_staff(a[0]));
}
