//! Positioning a grob next to other grobs, its support
//! (lily/side-position-interface.cc, lily/include/side-position-interface.hh).

use std::cell::Cell;

use lilytub_scheme::{R, Value, error, prim, sym};

use crate::grob::{chain_offset_callback, common_refpoint_of_array, core_proc, extract_grob_set, has_interface, scm_to_vsize, uniquify};
use crate::layout::axis_group_interface::{self, max, null_dereference};
use crate::layout::directional_element_interface::get_grob_direction;
use crate::layout::prelude::*;
use crate::layout::{staff_grouper_interface, staff_symbol, staff_symbol_referencer};
use crate::misc::{contract, contract_sub_mul, directed_round};
use crate::program_option::STRICT_INFINITY_CHECKING;
use crate::unpure_pure::UnpurePureContainer;

/// `Side_position_interface::add_support`
pub fn add_support(me: &'static Grob, e: &'static Grob) -> R<()> {
    pointer_group_interface::add_unordered_grob(me, sym!("side-support-elements"), e)
}

/// `get_support_set`: the `side-support-elements`, with the accidentals of
/// an AccidentalPlacement in place of the placement itself.
///
/// Upstream collects them in a `std::unordered_set<Grob *>`.  libc++
/// links a new node at the front of the list when it starts a bucket or
/// joins the bucket at the front, so the set iterates in the reverse of
/// the order of insertion, unless a node joins a bucket further down,
/// which depends on the hashes of the addresses.  The order matters:
/// when pure, `aligned_side` skips a stem without direction, and reading
/// the X coordinate of a note head or accidental settles the direction of
/// its stem, so a stem met after its head is counted and one met before
/// it is not.  The order here is the reverse of the order in which the
/// grobs are first met: always libc++'s for two grobs, and its most likely
/// one for more (for which upstream's output varies from run to run).
fn get_support_set(me: &'static Grob) -> R<Vec<&'static Grob>> {
    let proto_support = extract_grob_set(Some(me), sym!("side-support-elements"))?;
    let mut support = Vec::new();

    for proto in proto_support {
        if has_interface(Some(proto), sym!("accidental-placement-interface")) {
            let mut acs = proto.get_object(sym!("accidental-grobs"))?;
            while let Some(p) = acs.as_pair() {
                let mut s = p.car().cdr()?;
                while let Some(sp) = s.as_pair() {
                    if let Some(a) = Grob::unsmob(sp.car()) {
                        support.push(a);
                    }
                    s = sp.cdr();
                }
                acs = p.cdr();
            }
        } else {
            support.push(proto);
        }
    }
    uniquify(&mut support);
    support.reverse();
    Ok(support)
}

/// `axis_aligned_side_helper`: positions `me` next to its support, taking
/// into account its own dimensions and padding.
fn axis_aligned_side_helper(me: &'static Grob, a: Axis, mut pure: bool, start: usize, end: usize, current_off_scm: Value) -> R {
    let current_off = if number::is_number(current_off_scm) { Some(to_real(current_off_scm, 0.0)) } else { None };

    // Widths of spanners are only ever wanted after line breaking.
    if a == Axis::X && me.as_spanner().is_some() {
        pure = false;
    }

    aligned_side(me, a, pure, start, end, current_off)
}

/// `Side_position_interface::x_aligned_side`, the Scheme callback `ly:side-position-interface::x-aligned-side`.
pub fn x_aligned_side(smob: Value, current_off: Value) -> R {
    // Horizontal skylines need vertical heights, so unpure calculations
    // would be triggered too soon if this ran before line breaking.  Pure
    // heights are used always; horizontal skylines are almost always used
    // before line breaking anyway.
    let me = assert_smob::<Grob>("x_aligned_side", 1, smob, "Grob")?;
    axis_aligned_side_helper(me, Axis::X, true, 0, 0, current_off)
}

/// `Side_position_interface::y_aligned_side`, the Scheme callback `ly:side-position-interface::y-aligned-side`.
pub fn y_aligned_side(smob: Value, current_off: Value) -> R {
    let me = assert_smob::<Grob>("y_aligned_side", 1, smob, "Grob")?;
    axis_aligned_side_helper(me, Axis::Y, false, 0, 0, current_off)
}

/// `Side_position_interface::pure_y_aligned_side`, the Scheme callback `ly:side-position-interface::pure-y-aligned-side`.
pub fn pure_y_aligned_side(smob: Value, start: Value, end: Value, cur_off: Value) -> R {
    let me = assert_smob::<Grob>("pure_y_aligned_side", 1, smob, "Grob")?;
    axis_aligned_side_helper(me, Axis::Y, true, scm_to_vsize(start)?, scm_to_vsize(end)?, cur_off)
}

/// `Side_position_interface::calc_cross_staff`, the Scheme callback `ly:side-position-interface::calc-cross-staff`.
pub fn calc_cross_staff(smob: Value) -> R {
    let me = assert_smob::<Grob>("calc_cross_staff", 1, smob, "Grob")?;
    let elts = extract_grob_set(Some(me), sym!("side-support-elements"))?;

    let my_dir = get_grob_direction(me)?;

    for elt in &elts {
        // If `me` is placed relative to a cross-staff element with a
        // direction callback, its placement is likely to depend on
        // staff-spacing, so it counts as cross-staff.
        if elt.get_property_bool(sym!("cross-staff"))? && !Direction::is_scm(elt.get_property_data(sym!("direction"))) {
            return Ok(Value::TRUE);
        }

        // A cross-staff element pointing in the same direction as `me`
        // is assumed to influence the alignment of `me`.
        if elt.get_property_bool(sym!("cross-staff"))? && my_dir == get_grob_direction(elt)? {
            return Ok(Value::TRUE);
        }
    }

    let myvag = Grob::get_vertical_axis_group(Some(me));
    for elt in &elts {
        if myvag != Grob::get_vertical_axis_group(Some(elt)) {
            return Ok(Value::TRUE);
        }
    }

    Ok(Value::FALSE)
}

fn skylines_symbol(a: Axis) -> Value {
    if a == Axis::X { sym!("horizontal-skylines") } else { sym!("vertical-skylines") }
}

/// The Y parent, which upstream takes for granted.
fn y_parent_or_error(me: &'static Grob) -> R<&'static Grob> {
    match me.get_y_parent() {
        Some(p) => Ok(p),
        None => null_dereference("Side_position_interface::aligned_side", "the Y parent of a side-positioned grob"),
    }
}

/// `Side_position_interface::aligned_side`: the offset on axis `a` that
/// puts `me` next to its support; `current_off` is the offset it has
/// already, if any (upstream: `Real *current_off`, which may be null).
pub fn aligned_side(me: &'static Grob, a: Axis, pure: bool, start: usize, end: usize, current_off: Option<f64>) -> R {
    let dir = get_grob_direction(me)?;

    if dir == CENTER {
        // This is occasionally useful, for example to place scripts in the
        // middle of two piano staves using a Dynamics context.
        return Ok(Value::real(current_off.unwrap_or(0.0)));
    }

    let support = get_support_set(me)?;

    let mut common: [Option<&'static Grob>; 2] = [None, None];
    for ax in Axis::BOTH {
        common[ax as usize] = common_refpoint_of_array(&support, if ax == a { me.get_parent(ax) } else { Some(me) }, ax);
    }
    let x = Axis::X as usize;
    let y = Axis::Y as usize;

    let staff_symbol = staff_symbol_referencer::get_staff_symbol(me)?;
    let quantize_position = to_bool(me.get_maybe_pure_property(sym!("quantize-position"), pure, start, end)?);
    let me_cross_staff = me.get_property_bool(sym!("cross-staff"))?;

    let include_staff = staff_symbol.is_some()
        && a == Axis::Y
        && number::is_number(me.get_maybe_pure_property(sym!("staff-padding"), pure, start, end)?)
        && !quantize_position;

    if include_staff && let Some(staff_symbol) = staff_symbol {
        common[y] = staff_symbol.common_refpoint(common[y], Axis::Y);
    }

    let mut my_dim = Skyline::new(-dir);
    let skyp_scm = me.get_maybe_pure_property(skylines_symbol(a), pure, start, end)?;
    if SkylinePair::is_scm(skyp_scm) {
        // For pure heights of spanners the horizontal spacing is unknown,
        // so a spanner has no meaningful X coordinate; it gets its
        // parent's, as its skyline is likely of infinite width anyway and
        // horizontal spacing must not be triggered prematurely.
        let xc = if a == Axis::X {
            me.parent_relative(common[x], Axis::X)?
        } else if !pure {
            me.relative_coordinate(common[x], Axis::X)?
        } else {
            // Calling X-offset callbacks here may trigger stem and beam
            // directions.
            0.0
        };

        // Likewise, spacing on the X axis should only happen before line
        // breaking; as there is no "pure" X spacing, it is all taken to
        // be pure.
        let yc = if a == Axis::X {
            me.pure_relative_y_coordinate(common[y], start, end)?
        } else {
            y_parent_or_error(me)?.maybe_pure_coordinate(common[y], Axis::Y, pure, start, end)?
        };
        let mut skyp = SkylinePair::from_value(skyp_scm)?;
        skyp.shift(if a == Axis::X { yc } else { xc });
        skyp.raise(if a == Axis::X { xc } else { yc });
        my_dim = skyp[-dir].clone();
    }

    let boxes: Vec<Box> = Vec::new();
    let mut skyps: Vec<SkylinePair> = Vec::new();

    for e in support.iter().copied() {
        let cross_staff = e.get_property_bool(sym!("cross-staff"))?;
        // `me` promised not to adapt to staff-spacing, but `e` might move
        // based on it, so `me` may not move in response to `e`.
        if a == Axis::Y && !me_cross_staff && cross_staff {
            continue;
        }

        if a == Axis::Y && has_interface(Some(e), sym!("stem-interface")) {
            // When pure, a stem may not be forced to set its direction.
            if pure && !Direction::is_scm(e.get_property_data(sym!("direction"))) {
                continue;
            }
            // There is no need to consider stems pointing away.
            if dir == -get_grob_direction(e)? {
                continue;
            }
        }

        let skyp_scm = e.get_maybe_pure_property(skylines_symbol(a), pure, start, end)?;

        if SkylinePair::is_scm(skyp_scm) {
            let xc = if pure && e.as_spanner().is_some() {
                e.parent_relative(common[x], Axis::X)?
            } else {
                e.relative_coordinate(common[x], Axis::X)?
            };
            // Same logic as above: horizontal spacing is always pure.
            let yc = if a == Axis::X {
                e.pure_relative_y_coordinate(common[y], start, end)?
            } else {
                e.maybe_pure_coordinate(common[y], Axis::Y, pure, start, end)?
            };
            let mut skyp = SkylinePair::from_value(skyp_scm)?;
            if a == Axis::Y
                && has_interface(Some(e), sym!("stem-interface"))
                && to_bool(me.get_maybe_pure_property(sym!("add-stem-support"), pure, start, end)?)
            {
                let h = skyp[dir].max_height();
                skyp[dir].set_minimum_height(h);
            }
            skyp.shift(if a == Axis::X { yc } else { xc });
            skyp.raise(if a == Axis::X { xc } else { yc });
            skyps.push(skyp);
        }
    }

    let mut dim = Skyline::from_boxes(&boxes, a.other(), dir);
    if !skyps.is_empty() {
        let merged = SkylinePair::from_skyline_pairs(&skyps);
        dim.merge(&merged[dir]);
    }

    if include_staff && let Some(staff_symbol) = staff_symbol {
        common[y] = staff_symbol.common_refpoint(common[y], Axis::Y);
        let staff_extents = staff_symbol.maybe_pure_extent(common[y], Axis::Y, pure, start, end)?;
        dim.set_minimum_height(staff_extents.at(dir));
    }

    // Some grobs are side-positioned without anything to position against:
    // a StanzaNumber whose lyrics are hara-kiri'd, a SystemStartBracket, an
    // InstrumentName.  Then the height of the support is 0, which is like
    // the self-alignment-interface, but with padding.
    if dim.is_empty() {
        dim = Skyline::new(dim.direction());
        dim.set_minimum_height(0.0);
    }

    let ss = staff_symbol_referencer::staff_space(me)?;
    let dist = dim.distance(&my_dim, to_real(me.get_maybe_pure_property(sym!("horizon-padding"), pure, start, end)?, 0.0));
    let mut total_off = if !dist.is_infinite() { dir.sign() * dist } else { 0.0 };

    let mut padding = to_real(me.get_maybe_pure_property(sym!("padding"), pure, start, end)?, 0.0);
    if a == Axis::X {
        let x_padding = me.get_maybe_pure_property(sym!("X-padding"), pure, start, end)?;
        if number::is_number(x_padding) {
            padding = to_real(x_padding, 0.0);
        }
    }

    total_off = contract(dir.sign() * ss, padding, total_off);

    let mut minimum_space = ss * to_real(me.get_maybe_pure_property(sym!("minimum-space"), pure, start, end)?, -1.0);
    if a == Axis::X {
        let minimum_x_space = me.get_maybe_pure_property(sym!("minimum-X-space"), pure, start, end)?;
        if number::is_number(minimum_x_space) {
            minimum_space = ss * to_real(minimum_x_space, 0.0);
        }
    }

    if minimum_space >= 0.0 && total_off * dir.sign() < minimum_space {
        total_off = minimum_space * dir.sign();
    }

    if let Some(current_off) = current_off {
        total_off = dir.sign() * max(dir.sign() * total_off, dir.sign() * current_off);
    }

    // FIXME (upstream): 1000 should relate to paper size.
    if total_off.abs() > 1000.0 {
        let msg = format!("Improbable offset for grob {}: {:.6}", me.name(), total_off);

        warn::programming_error(&msg, "");
        if STRICT_INFINITY_CHECKING.with(Cell::get) {
            return error::misc("aligned_side", "Improbable offset.", &[]);
        }
    }

    // Ensure `staff-padding` from my refpoint to the staff.  This is like
    // side-position with padding, but puts adjoining objects on a row if
    // stuff sticks out of the staff a little.
    let staff = staff_symbol_referencer::get_staff_symbol(me)?;
    if let Some(staff) = staff
        && a == Axis::Y
    {
        if quantize_position {
            let common = me.common_refpoint(Some(staff), Axis::Y);
            let my_off = y_parent_or_error(me)?.maybe_pure_coordinate(common, Axis::Y, pure, start, end)?;
            let staff_off = staff.maybe_pure_coordinate(common, Axis::Y, pure, start, end)?;
            let ss = staff_symbol::staff_space(staff)?;
            let position = 2.0 * (my_off + total_off - staff_off) / ss;
            let rounded = directed_round(position, dir);
            let head = me.get_x_parent();

            let mut staff_span = staff_symbol::line_span(staff)?;
            staff_span.widen(1.0);
            // Between note head and staff, quantize for ledger lines.
            if staff_span.contains(position) || (has_interface(head, sym!("note-head-interface")) && dir.sign() * position < 0.0) {
                total_off = contract((rounded - position) * 0.5, ss, total_off);
                if staff_symbol_referencer::on_line(me, rounded as i32)? {
                    total_off = contract(dir.sign() * 0.5, ss, total_off);
                }
            }
        } else if number::is_number(me.get_maybe_pure_property(sym!("staff-padding"), pure, start, end)?) {
            // C++ leaves the order of these two evaluations open.
            let staff_padding = staff_symbol_referencer::staff_space(me)?
                * to_real(me.get_maybe_pure_property(sym!("staff-padding"), pure, start, end)?, 0.0);

            let parent = y_parent_or_error(me)?;
            let common = me.common_refpoint(Some(staff), Axis::Y);
            let parent_position = parent.maybe_pure_coordinate(common, Axis::Y, pure, start, end)?;
            let staff_position = staff.maybe_pure_coordinate(common, Axis::Y, pure, start, end)?;
            let staff_extent = staff.maybe_pure_extent(Some(staff), a, pure, start, end)?;
            let diff = contract(
                dir.sign(),
                staff_position - parent_position,
                contract_sub_mul(contract(dir.sign(), staff_extent.at(dir), staff_padding), dir.sign(), total_off),
            );
            total_off = contract(dir.sign(), max(diff, 0.0), total_off);
        }
    }
    Ok(Value::real(total_off))
}

/// `Side_position_interface::set_axis`
pub fn set_axis(me: &'static Grob, a: Axis) -> R<()> {
    if !number::is_number(me.get_property(sym!("side-axis"))?) {
        me.set_property(sym!("side-axis"), a.to_value())?;
        let proc = if a == Axis::X {
            core_proc!("ly:side-position-interface::x-aligned-side")
        } else {
            UnpurePureContainer::make(
                core_proc!("ly:side-position-interface::y-aligned-side"),
                Some(core_proc!("ly:side-position-interface::pure-y-aligned-side")),
            )
        };
        chain_offset_callback(me, proc, a)?;
    }
    Ok(())
}

/// `Side_position_interface::set_axis_x`, the Scheme callback `ly:side-position-interface::set-axis!`.
pub fn set_axis_x(grob: Value, axis: Value) -> R {
    let g = assert_smob::<Grob>("set_axis_x", 1, grob, "Grob")?;
    let Some(a) = Axis::from_value(axis) else { return type_error("set_axis_x", 2, axis, "axis") };
    set_axis(g, a)?;
    Ok(Value::UNSPECIFIED)
}

fn is_on_axis(me: &'static Grob, a: Axis) -> R<bool> {
    let axis_scm = me.get_property(sym!("side-axis"))?;
    if let Some(axis) = Axis::from_value(axis_scm) {
        return Ok(axis == a);
    }

    if me.get_property(sym!("stencil"))? != Value::FALSE {
        me.programming_error(&format!("no side-axis setting found for grob {}.", me.name()));
    }
    Ok(false)
}

/// `Side_position_interface::is_on_x_axis`
pub fn is_on_x_axis(me: &'static Grob) -> R<bool> {
    is_on_axis(me, Axis::X)
}

/// `Side_position_interface::is_on_y_axis`
pub fn is_on_y_axis(me: &'static Grob) -> R<bool> {
    is_on_axis(me, Axis::Y)
}

/// `Side_position_interface::move_to_extremal_staff`, the Scheme callback `ly:side-position-interface::move-to-extremal-staff`.
pub fn move_to_extremal_staff(smob: Value) -> R {
    let me = assert_smob::<Grob>("move_to_extremal_staff", 1, smob, "Grob")?;

    let mut dir = get_grob_direction(me)?;
    if dir != DOWN {
        dir = UP;
    }

    let sys = me.get_system()?.map(|s| s.grob());
    let mut iv = me.extent(sys, Axis::X)?;
    iv.widen(1.0);

    let mut grouper = me.get_y_parent();
    if has_interface(grouper, sym!("staff-grouper-interface")) {
        // Find the extremal staff of this group.
    } else if grouper == sys {
        // Find the extremal staff of the whole system.
        let Some(sys) = sys else {
            return null_dereference("Side_position_interface::move_to_extremal_staff", "the system of a grob without Y parent");
        };
        grouper = Grob::unsmob(sys.get_object(sym!("vertical-alignment"))?);
        if grouper.is_none() {
            return Ok(Value::FALSE);
        }
    } else {
        // Do not move marks from other staves to the top staff.
        return Ok(Value::FALSE);
    }
    let Some(grouper) = grouper else { return Ok(Value::FALSE) };

    // It is ugly to pass a VerticalAlignment to this staff-grouper
    // function; see the comments there.
    let Some(top_staff) = staff_grouper_interface::get_extremal_staff(grouper, sys, dir, iv)? else {
        return Ok(Value::FALSE);
    };

    me.set_y_parent(Some(top_staff));
    me.flush_extent_cache(Axis::Y);
    axis_group_interface::add_element(top_staff, me)?;

    // Remove any cross-staff side-support dependencies.
    if let Some(ga) = GrobArray::unsmob(me.get_object(sym!("side-support-elements"))?) {
        let elts = ga.array();
        let new_elts: Vec<&'static Grob> =
            elts.into_iter().filter(|elt| me.common_refpoint(Some(elt), Axis::Y) == Some(top_staff)).collect();
        ga.set_array(&new_elts);
    }
    Ok(Value::TRUE)
}

pub(crate) fn init() {
    prim!("ly:side-position-interface::x-aligned-side", 1, 1, false, |a| x_aligned_side(
        a[0],
        a.get(1).copied().unwrap_or(Value::UNDEFINED)
    ));
    prim!("ly:side-position-interface::y-aligned-side", 1, 1, false, |a| y_aligned_side(
        a[0],
        a.get(1).copied().unwrap_or(Value::UNDEFINED)
    ));
    prim!("ly:side-position-interface::pure-y-aligned-side", 3, 1, false, |a| pure_y_aligned_side(
        a[0],
        a[1],
        a[2],
        a.get(3).copied().unwrap_or(Value::UNDEFINED)
    ));
    prim!("ly:side-position-interface::calc-cross-staff", 1, 0, false, |a| calc_cross_staff(a[0]));
    prim!("ly:side-position-interface::move-to-extremal-staff", 1, 0, false, |a| move_to_extremal_staff(a[0]));
    prim!("ly:side-position-interface::set-axis!", 2, 0, false, |a| set_axis_x(a[0], a[1]));
}
