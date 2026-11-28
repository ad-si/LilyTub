//! Grobs that group other grobs (lily/axis-group-interface.cc,
//! lily/axis-group-interface-scheme.cc, lily/include/axis-group-interface.hh).

use lilytub_scheme::value::Vector;
use lilytub_scheme::{R, Value, error, prim, sym};

use crate::cxx_sort;
use crate::grob::missing::{paper_score_get_break_indices, paper_score_get_break_ranks, paper_score_get_columns};
use crate::grob::{
    common_refpoint_of_array, extract_grob_set, get_root_system, grob_list_to_grob_array, has_interface, robust_relative_extent,
    scm_to_vsize,
};
use crate::interval_set::IntervalSet;
use crate::layout::directional_element_interface::get_grob_direction;
use crate::layout::prelude::*;
use crate::layout::staff_grouper_interface;

/// `INT_MAX` as a column rank: "to the end of the score".
pub(crate) const INT_MAX: usize = i32::MAX as usize;

/// `Axis_group_interface::default_outside_staff_padding_`.
const DEFAULT_OUTSIDE_STAFF_PADDING: f64 = 0.46;

/// The error for a situation in which upstream dereferences a null pointer
/// (and crashes): `function` is the upstream function, `what` describes
/// the object that is missing.
pub(crate) fn null_dereference<T>(function: &str, what: &str) -> R<T> {
    error::misc(function, "~a: GNU LilyPond dereferences a null pointer for ~a", &[Value::str(function), Value::str(what)])
}

/// `from_scm<vsize> (s, fallback)`.
pub(crate) fn vsize_or(v: Value, fallback: usize) -> usize {
    if number::is_exact_integer(v) { scm_to_vsize(v).unwrap_or(fallback) } else { fallback }
}

/// `std::max`: the first argument unless it is less than the second.
pub(crate) fn max(a: f64, b: f64) -> f64 {
    if a < b { b } else { a }
}

/// `std::lower_bound` on ascending ranks.
fn lower_bound(ranks: &[usize], x: usize) -> usize {
    ranks.partition_point(|r| *r < x)
}

/// `get_root_system (me)->paper_score ()`.
fn paper_score_of(me: &'static Grob, function: &str) -> R<Value> {
    match get_root_system(me) {
        Some(system) => Ok(system.paper_score()),
        None => null_dereference(function, "the root system of a grob"),
    }
}

/// `from_scm<Axis>`, which accepts 0 and 1 only.
fn axis_from_scm(v: Value) -> R<Axis> {
    match Axis::from_value(v) {
        Some(a) => Ok(a),
        None if number::is_exact_integer(v) => error::out_of_range("", 1, v),
        None => error::wrong_type("", 1, v),
    }
}

/// `Axis_group_interface::get_default_outside_staff_padding`
pub fn get_default_outside_staff_padding() -> R<f64> {
    Ok(DEFAULT_OUTSIDE_STAFF_PADDING)
}

/// `Axis_group_interface::add_element`: `me` becomes the parent of `e` on
/// its axes, unless `e` has parents already.
pub fn add_element(me: &'static Grob, e: &'static Grob) -> R<()> {
    let axes = me.get_property(sym!("axes"))?;
    if !axes.is_pair() {
        warn::programming_error("axes should be nonempty", "");
    }

    for a in axes.iter() {
        let a = axis_from_scm(a)?;
        if e.get_parent(a).is_none() {
            e.set_parent(Some(me), a);
        }

        e.set_object(if a == Axis::X { sym!("axis-group-parent-X") } else { sym!("axis-group-parent-Y") }, me.self_scm());
    }

    // Must be ordered, because Align_interface also uses Axis_group_interface.
    pointer_group_interface::add_grob(me, sym!("elements"), e)
}

/// `Axis_group_interface::has_axis`
pub fn has_axis(me: &'static Grob, a: Axis) -> R<bool> {
    let axes = me.get_property(sym!("axes"))?;
    Ok(axes.iter().any(|x| x == a.to_value()))
}

/// `Axis_group_interface::relative_group_extent`
pub fn relative_group_extent(elts: &[&'static Grob], common: Option<&'static Grob>, a: Axis) -> R<Interval> {
    relative_maybe_bound_group_extent(elts, common, a, false)
}

/// `Axis_group_interface::relative_maybe_bound_group_extent`
pub fn relative_maybe_bound_group_extent(elts: &[&'static Grob], common: Option<&'static Grob>, a: Axis, bound: bool) -> R<Interval> {
    let mut r = Interval::EMPTY;
    for se in elts {
        if !se.get_property_bool(sym!("cross-staff"))? {
            let dims = if bound && has_interface(Some(se), sym!("axis-group-interface")) {
                generic_bound_extent(se, common, a)?
            } else {
                se.extent(common, a)?
            };
            if !dims.is_empty() {
                r.unite(dims);
            }
        }
    }
    Ok(r)
}

/// `Axis_group_interface::generic_bound_extent`: the extent of the
/// elements with one of the `bound-alignment-interfaces`, or of the whole
/// group if there is none.
pub fn generic_bound_extent(me: &'static Grob, common: Option<&'static Grob>, a: Axis) -> R<Interval> {
    // Trigger the callback to do skyline-spacing on the children.
    if a == Axis::Y {
        me.get_property(sym!("vertical-skylines"))?;
    }

    let elts = extract_grob_set(Some(me), sym!("elements"))?;
    let mut new_elts = Vec::new();

    let interfaces = me.get_property(sym!("bound-alignment-interfaces"))?;

    // An element with several of the interfaces is taken once for each,
    // as upstream.
    for elt in &elts {
        for alignment_interface in interfaces.iter() {
            if elt.internal_has_interface(alignment_interface) {
                new_elts.push(*elt);
            }
        }
    }

    if new_elts.is_empty() {
        return robust_relative_extent(me, common, a);
    }

    let common = match common {
        Some(c) => Some(c),
        None => common_refpoint_of_array(&new_elts, Some(me), a),
    };

    relative_maybe_bound_group_extent(&new_elts, common, a, true)
}

/// `Axis_group_interface::relative_pure_height`
pub fn relative_pure_height(me: &'static Grob, start: usize, end: usize) -> R<Interval> {
    // It saves a lot of time to assume that a VerticalAxisGroup is additive
    // (height (i, k) = max (height (i, j), height (j, k)) for i <= j <= k).
    // That is not always true, particularly with a VerticalAlignment among
    // the descendants.  As the only VerticalAlignment usually comes from
    // Score, a group whose parent is a VerticalAlignment is taken to be
    // additive, and things are cached.
    let p = me.get_y_parent();
    if has_interface(p, sym!("align-interface")) {
        return sum_partial_pure_heights(me, start, end);
    }

    let common = Grob::unsmob(me.get_object(sym!("pure-Y-common"))?);
    let elts = extract_grob_set(Some(me), sym!("pure-relevant-grobs"))?;

    let mut r = Interval::EMPTY;
    for g in elts {
        let Some(g) = g.pure_find_visible_prebroken_piece(start, end)? else { continue };

        let rank_span = g.spanned_column_rank_interval()?;
        if rank_span.at(LEFT) <= end
            && rank_span.at(RIGHT) >= start
            && !(g.get_property_bool(sym!("cross-staff"))? && has_interface(Some(g), sym!("stem-interface")))
        {
            let dims = g.pure_y_extent(common, start, end)?;
            if !dims.is_empty() {
                r.unite(dims);
            }
        }
    }
    Ok(r)
}

/// `Axis_group_interface::width`, the Scheme callback `ly:axis-group-interface::width`.
pub fn width(smob: Value) -> R {
    let me = assert_smob::<Grob>("width", 1, smob, "Grob")?;
    generic_group_extent(me, Axis::X)
}

/// `Axis_group_interface::height`, the Scheme callback `ly:axis-group-interface::height`.
pub fn height(smob: Value) -> R {
    let me = assert_smob::<Grob>("height", 1, smob, "Grob")?;
    generic_group_extent(me, Axis::Y)
}

/// `Axis_group_interface::pure_height`, the Scheme callback `ly:axis-group-interface::pure-height`.
pub fn pure_height(smob: Value, start_scm: Value, end_scm: Value) -> R {
    let me = assert_smob::<Grob>("pure_height", 1, smob, "Grob")?;
    let start = vsize_or(start_scm, 0);
    let end = vsize_or(end_scm, INT_MAX);
    Ok(pure_group_height(me, start, end)?.to_value())
}

/// `Axis_group_interface::pure_group_height`
pub fn pure_group_height(me: &'static Grob, start: usize, end: usize) -> R<Interval> {
    let Some(common) = Grob::unsmob(me.get_object(sym!("pure-Y-common"))?) else {
        warn::programming_error("no pure Y common refpoint", "");
        return Ok(Interval::EMPTY);
    };
    let my_coord = me.pure_relative_y_coordinate(Some(common), start, end)?;
    let r = relative_pure_height(me, start, end)?;

    Ok(r + -my_coord)
}

/// `Axis_group_interface::generic_group_extent`
pub fn generic_group_extent(me: &'static Grob, a: Axis) -> R<Value> {
    let elts = extract_grob_set(Some(me), sym!("elements"))?;

    // Trigger the callback to do skyline-spacing on the children.
    if a == Axis::Y {
        for elt in &elts {
            if !(has_interface(Some(elt), sym!("stem-interface")) && elt.get_property_bool(sym!("cross-staff"))?) {
                elt.get_property(sym!("vertical-skylines"))?;
            }
        }
    }

    let common = common_refpoint_of_array(&elts, Some(me), a);

    let my_coord = me.relative_coordinate(common, a)?;
    let r = relative_group_extent(&elts, common, a)?;

    Ok((r + -my_coord).to_value())
}

/// `Axis_group_interface::staff_extent`: like `generic_group_extent`, but
/// counting only the elements that have `staff` among their ancestors on
/// `parent_a`.  Uncached.
pub fn staff_extent(me: &'static Grob, refp: Option<&'static Grob>, ext_a: Axis, staff: &'static Grob, parent_a: Axis) -> R<Interval> {
    let elts = extract_grob_set(Some(me), sym!("elements"))?;
    let new_elts: Vec<&'static Grob> = elts.into_iter().filter(|elt| elt.has_in_ancestry(Some(staff), parent_a)).collect();

    relative_group_extent(&new_elts, refp, ext_a)
}

/// `Axis_group_interface::calc_pure_relevant_grobs`, the Scheme callback `ly:axis-group-interface::calc-pure-relevant-grobs`.
pub fn calc_pure_relevant_grobs(smob: Value) -> R {
    let me = assert_smob::<Grob>("calc_pure_relevant_grobs", 1, smob, "Grob")?;
    // Elements that belong to a different axis group (such as a tie to a
    // note on another staff) are not filtered out here; that case is
    // trapped in calc_pure_y_common.
    internal_calc_pure_relevant_grobs(me, "elements")
}

/// `Axis_group_interface::sum_partial_pure_heights`
pub fn sum_partial_pure_heights(me: &'static Grob, start: usize, end: usize) -> R<Interval> {
    let mut iv = begin_of_line_pure_height(me, start)?;
    iv.unite(rest_of_line_pure_height(me, start, end)?);

    Ok(iv)
}

/// `Axis_group_interface::part_of_line_pure_height`
pub fn part_of_line_pure_height(me: &'static Grob, begin: bool, start: usize, end: usize) -> R<Interval> {
    let Some(sp) = me.as_spanner() else { return Ok(Interval::new(0.0, 0.0)) };
    let cache_symbol = if begin { sym!("begin-of-line-pure-height") } else { sym!("rest-of-line-pure-height") };
    if let Some(cached) = sp.get_cached_pure_property(cache_symbol, start, end)
        && cached.is_pair()
    {
        return Ok(interval_or(cached, Interval::new(0.0, 0.0)));
    }

    let adjacent_pure_heights = me.get_property(sym!("adjacent-pure-heights"))?;

    let ret = match adjacent_pure_heights.as_pair() {
        None => Interval::new(0.0, 0.0),
        Some(pair) => {
            let these_pure_heights = if begin { pair.car() } else { pair.cdr() };

            if these_pure_heights.get::<Vector>().is_some() {
                combine_pure_heights(me, these_pure_heights, start, end)?
            } else {
                Interval::new(0.0, 0.0)
            }
        }
    };

    sp.cache_pure_property(cache_symbol, start, end, ret.to_value());
    Ok(ret)
}

/// `from_scm<Interval> (s, fallback)`: a pair of reals, or the fallback.
fn interval_or(v: Value, fallback: Interval) -> Interval {
    match v.as_pair() {
        Some(p) if number::is_real(p.car()) && number::is_real(p.cdr()) => Interval::from_value(v),
        _ => fallback,
    }
}

/// `Axis_group_interface::begin_of_line_pure_height`
pub fn begin_of_line_pure_height(me: &'static Grob, start: usize) -> R<Interval> {
    part_of_line_pure_height(me, true, start, start + 1)
}

/// `Axis_group_interface::rest_of_line_pure_height`
pub fn rest_of_line_pure_height(me: &'static Grob, start: usize, end: usize) -> R<Interval> {
    part_of_line_pure_height(me, false, start, end)
}

/// `Axis_group_interface::combine_pure_heights`: the union of the extents
/// of the measures (one vector element per break) from rank `start` up to
/// rank `end`.
pub fn combine_pure_heights(me: &'static Grob, measure_extents: Value, start: usize, end: usize) -> R<Interval> {
    let ps = paper_score_of(me, "Axis_group_interface::combine_pure_heights")?;
    let break_ranks = paper_score_get_break_ranks(ps)?;
    let break_idx = lower_bound(&break_ranks, start);
    let breaks = paper_score_get_break_indices(ps)?;
    let cols = paper_score_get_columns(ps)?;
    let Some(extents) = measure_extents.get::<Vector>() else {
        return error::wrong_type("vector-ref", 1, measure_extents);
    };

    let mut ext = Interval::EMPTY;
    let mut i = break_idx;
    while i + 1 < breaks.len() {
        let r = cols[breaks[i]].get_rank();
        if r >= end {
            break;
        }

        if i >= extents.len() {
            return error::out_of_range("vector-ref", 2, crate::grob::vsize_to_scm(i));
        }
        ext.unite(Interval::from_value(extents.get(i)));
        i += 1;
    }

    Ok(ext)
}

/// `Axis_group_interface::adjacent_pure_heights`, the Scheme callback `ly:axis-group-interface::adjacent-pure-heights`.
///
/// The result is a pair of vectors with one element for every measure of
/// the score.  The first vector has, for each measure, the combined height
/// of the elements that are present only when the bar is at the beginning
/// of a line; the second one that of the elements that are present only
/// when it is not.
pub fn adjacent_pure_heights(smob: Value) -> R {
    let me = assert_smob::<Grob>("adjacent_pure_heights", 1, smob, "Grob")?;

    let common = Grob::unsmob(me.get_object(sym!("pure-Y-common"))?);
    let elts = extract_grob_set(Some(me), sym!("pure-relevant-grobs"))?;

    let ps = paper_score_of(me, "Axis_group_interface::adjacent_pure_heights")?;
    let ranks = paper_score_get_break_ranks(ps)?;
    if ranks.is_empty() {
        // Upstream resizes its vectors to `ranks.size () - 1` and dies.
        return error::misc("ly:axis-group-interface::adjacent-pure-heights", "the score has no breakable column", &[]);
    }

    let mut begin_line_heights = vec![Interval::EMPTY; ranks.len() - 1];
    let mut mid_line_heights = vec![Interval::EMPTY; ranks.len() - 1];
    let mut begin_line_staff_heights: Vec<Interval> = Vec::new();
    let mut mid_line_staff_heights: Vec<Interval> = Vec::new();

    for g in elts {
        if g.get_property_bool(sym!("cross-staff"))? {
            continue;
        }

        if !g.is_live() {
            let Some(it) = g.as_item() else { continue };
            if it.get_column().is_none() {
                continue;
            }
        }

        let outside_staff = number::is_number(g.get_property(sym!("outside-staff-priority"))?);
        let padding = to_real(g.get_property(sym!("outside-staff-padding"))?, get_default_outside_staff_padding()?);

        // At the first outside-staff grob, the heights so far become the
        // estimate of the staff heights.  This approximation ignores
        // collisions between outside-staff grobs; it only takes into
        // account that they may need to be raised above the staff.
        if outside_staff && begin_line_staff_heights.is_empty() {
            begin_line_staff_heights = begin_line_heights.clone();
            mid_line_staff_heights = mid_line_heights.clone();
        }

        let mut d = Direction::from_value(g.get_property_data(sym!("direction")));
        if d == CENTER {
            d = UP;
        }

        let rank_span = g.spanned_column_rank_interval()?;
        let first_break = lower_bound(&ranks, rank_span.at(LEFT)).saturating_sub(1);

        let mut j = first_break;
        while j + 1 < ranks.len() && ranks[j] <= rank_span.at(RIGHT) {
            let start = ranks[j];
            let end = ranks[j + 1];

            // Take grobs that are visible with respect to a slightly longer
            // line.  Otherwise grobs at breakpoints which are not
            // end-of-line-visible would never be included.
            let visibility_end = if j + 2 < ranks.len() { ranks[j + 2] } else { end };

            if let Some(maybe_subst) = g.pure_find_visible_prebroken_piece(start, visibility_end)? {
                let dims = maybe_subst.pure_y_extent(common, start, end)?;
                if !dims.is_empty() {
                    if rank_span.at(LEFT) <= start {
                        if outside_staff {
                            let mut iv = begin_line_staff_heights[j];
                            iv.unite_disjoint(dims, padding, d);
                            begin_line_heights[j].unite(iv);
                        } else {
                            begin_line_heights[j].unite(dims);
                        }
                    }
                    if rank_span.at(RIGHT) > start {
                        if outside_staff {
                            let mut iv = mid_line_staff_heights[j];
                            iv.unite_disjoint(dims, padding, d);
                            mid_line_heights[j].unite(iv);
                        } else {
                            mid_line_heights[j].unite(dims);
                        }
                    }
                }
            }
            j += 1;
        }
    }

    let begin_scm = Value::vector(begin_line_heights.iter().map(|iv| iv.to_value()).collect());
    let mid_scm = Value::vector(mid_line_heights.iter().map(|iv| iv.to_value()).collect());

    Ok(Value::cons(begin_scm, mid_scm))
}

/// `Axis_group_interface::calc_skylines`, the Scheme callback `ly:axis-group-interface::calc-skylines`.
pub fn calc_skylines(smob: Value) -> R {
    let me = assert_smob::<Grob>("calc_skylines", 1, smob, "Grob")?;
    let skylines = skyline_spacing(me)?;
    Ok(skylines.to_value())
}

/// `Axis_group_interface::combine_skylines`, the Scheme callback `ly:axis-group-interface::combine-skylines`.
///
/// Whereas `calc_skylines` is for axis groups with many visible children,
/// this is for axis groups whose only children are other axis groups
/// (i.e. VerticalAlignment): the skylines of the children are merged.
pub fn combine_skylines(smob: Value) -> R {
    let me = assert_smob::<Grob>("combine_skylines", 1, smob, "Grob")?;
    let elements = extract_grob_set(Some(me), sym!("elements"))?;
    let y_common = common_refpoint_of_array(&elements, Some(me), Axis::Y);
    let x_common = common_refpoint_of_array(&elements, Some(me), Axis::X);

    if y_common != Some(me) {
        warn::programming_error("combining skylines that don't belong to me", "");
    }

    let mut ret = SkylinePair::new();
    for element in &elements {
        let skyp_scm = element.get_property(sym!("vertical-skylines"))?;
        if SkylinePair::is_scm(skyp_scm) {
            let offset = element.relative_coordinate(y_common, Axis::Y)?;
            let mut skyp = SkylinePair::from_value(skyp_scm)?;
            skyp.raise(offset);
            skyp.shift(element.relative_coordinate(x_common, Axis::X)?);
            ret.merge(&skyp);
        }
    }
    ret.shift(-me.relative_coordinate(x_common, Axis::X)?);
    Ok(ret.to_value())
}

/// `Axis_group_interface::internal_calc_pure_relevant_grobs`: the grobs of
/// the grob set `grob_set_name`, without the broken pieces of items, in
/// order of their `outside-staff-priority`.
pub fn internal_calc_pure_relevant_grobs(me: &'static Grob, grob_set_name: &str) -> R<Value> {
    let elts = extract_grob_set(Some(me), intern(grob_set_name))?;

    let mut relevant_grobs: Vec<(&'static Grob, f64)> = Vec::new();

    for g in elts {
        if let Some(it) = g.as_item()
            && it.original().is_some()
        {
            continue;
        }
        let priority = to_real(g.get_property(sym!("outside-staff-priority"))?, f64::NEG_INFINITY);
        // This might include potentially suicided items.  Callers should
        // look at the relevant prebroken clone where necessary.
        relevant_grobs.push((g, priority));
    }

    cxx_sort::sort_by_less(&mut relevant_grobs, |g1, g2| g1.1 < g2.1);

    let grobs = GrobArray::new();
    for (g, _) in relevant_grobs {
        grobs.add(g);
    }

    Ok(grobs.self_scm())
}

/// `Axis_group_interface::calc_pure_y_common`, the Scheme callback `ly:axis-group-interface::calc-pure-y-common`.
pub fn calc_pure_y_common(smob: Value) -> R {
    let me = assert_smob::<Grob>("calc_pure_y_common", 1, smob, "Grob")?;

    let elts = extract_grob_set(Some(me), sym!("pure-relevant-grobs"))?;
    let mut common = common_refpoint_of_array(&elts, Some(me), Axis::Y);
    if common != Some(me) && has_interface(common, sym!("align-interface")) {
        me.programming_error("My pure_y_common is a VerticalAlignment, which might contain several staves.");
        common = Some(me);
    }
    let Some(common) = common else {
        me.programming_error("No common parent found in calc_pure_y_common.");
        return Ok(Value::NIL);
    };

    Ok(common.self_scm())
}

/// `Axis_group_interface::calc_common`
pub fn calc_common(me: &'static Grob, axis: Axis) -> R<Value> {
    let elts = extract_grob_set(Some(me), sym!("elements"))?;
    let Some(common) = common_refpoint_of_array(&elts, Some(me), axis) else {
        me.programming_error("No common parent found in calc_common axis.");
        return Ok(Value::NIL);
    };

    Ok(common.self_scm())
}

/// `Axis_group_interface::calc_x_common`, the Scheme callback `ly:axis-group-interface::calc-x-common`.
pub fn calc_x_common(grob: Value) -> R {
    // Upstream does not check the argument, and dereferences a null pointer.
    let me = assert_smob::<Grob>("calc_x_common", 1, grob, "Grob")?;
    calc_common(me, Axis::X)
}

/// `Axis_group_interface::calc_y_common`, the Scheme callback `ly:axis-group-interface::calc-y-common`.
pub fn calc_y_common(grob: Value) -> R {
    // Upstream does not check the argument, and dereferences a null pointer.
    let me = assert_smob::<Grob>("calc_y_common", 1, grob, "Grob")?;
    calc_common(me, Axis::Y)
}

/// `Axis_group_interface::get_children`: `me` and, if it is an axis
/// group, its elements and theirs, in depth-first order.
pub fn get_children(me: &'static Grob, found: &mut Vec<&'static Grob>) -> R<()> {
    found.push(me);

    if !has_interface(Some(me), sym!("axis-group-interface")) {
        return Ok(());
    }

    for e in extract_grob_set(Some(me), sym!("elements"))? {
        get_children(e, found)?;
    }
    Ok(())
}

/// `avoid_outside_staff_collisions`: raises the grob `elt`, whose skylines
/// are `v_skyline`, so that it intersects with nothing in `other_v_skylines`.
#[allow(clippy::too_many_arguments)]
fn avoid_outside_staff_collisions(
    elt: &'static Grob,
    v_skyline: &mut SkylinePair,
    padding: f64,
    horizon_padding: f64,
    other_v_skylines: &[SkylinePair],
    other_padding: &[f64],
    other_horizon_padding: &[f64],
    dir: Direction,
) {
    assert_eq!(other_v_skylines.len(), other_padding.len());
    assert_eq!(other_v_skylines.len(), other_horizon_padding.len());
    let mut forbidden_intervals = Vec::with_capacity(other_v_skylines.len());
    for (j, v_other) in other_v_skylines.iter().enumerate() {
        let pad = max(padding, other_padding[j]);
        let horizon_pad = max(horizon_padding, other_horizon_padding[j]);

        // elt must be pushed up by at least this much to be above v_other.
        let up = v_skyline[DOWN].distance(&v_other[UP], horizon_pad) + pad;
        // elt must be pushed down by at least this much to be below v_other.
        let down = v_skyline[UP].distance(&v_other[DOWN], horizon_pad) + pad;

        forbidden_intervals.push(Interval::new(-down, up));
    }

    let allowed_shifts = IntervalSet::interval_union(forbidden_intervals).complement();
    let move_ = allowed_shifts.nearest_point(0.0, dir);
    v_skyline.raise(move_);
    elt.translate_axis(move_, Axis::Y);
}

/// `valid_outside_staff_placement_directive`
fn valid_outside_staff_placement_directive(me: &'static Grob) -> R<Value> {
    let directive = me.get_property(sym!("outside-staff-placement-directive"))?;

    if directive == sym!("left-to-right-greedy")
        || directive == sym!("left-to-right-polite")
        || directive == sym!("right-to-left-greedy")
        || directive == sym!("right-to-left-polite")
    {
        return Ok(directive);
    }

    me.warning(&format!("\"{}\" is not a valid outside-staff-placement-directive", directive.symbol_name().unwrap_or("")));

    Ok(sym!("left-to-right-polite"))
}

/// The skylines, paddings and horizon paddings of the outside-staff grobs
/// placed so far, below and above the staff.
struct PlacedSkylines {
    v_skylines: Drul<Vec<SkylinePair>>,
    paddings: Drul<Vec<f64>>,
    horizon_paddings: Drul<Vec<f64>>,
}

/// `add_grobs_of_one_priority`: shifts the grobs in `elements` so that
/// they (and their riders) collide neither with the staff skylines nor
/// with anything placed before, and adds their skylines to `placed`.
fn add_grobs_of_one_priority(
    me: &'static Grob,
    placed: &mut PlacedSkylines,
    mut elements: Vec<&'static Grob>,
    x_common: Option<&'static Grob>,
    y_common: Option<&'static Grob>,
    riders: &[(&'static Grob, &'static Grob)],
) -> R<()> {
    let directive = valid_outside_staff_placement_directive(me)?;

    let l2r = directive == sym!("left-to-right-greedy") || directive == sym!("left-to-right-polite");

    let polite = directive == sym!("left-to-right-polite") || directive == sym!("right-to-left-polite");

    // To avoid situations like
    //           still more text
    //      more text
    //   text
    //   -------------------
    //   staff
    //   -------------------
    // ("still more text" should be positioned under "more text"), the
    // grobs are placed in several passes.  A pass goes through the
    // unplaced grobs from left to right, keeping track of the right-most
    // horizontal position it has affected so far (one above the staff, one
    // below).  A grob that does not overlap that position is placed, and
    // the position updated; any other grob waits for the next pass.
    while !elements.is_empty() {
        let mut last_end = Drul::new(f64::NEG_INFINITY, f64::NEG_INFINITY);
        let mut skipped_elements = Vec::new();
        let order: Vec<usize> = if l2r { (0..elements.len()).collect() } else { (0..elements.len()).rev().collect() };
        for i in order {
            let elt = elements[i];
            let padding = to_real(elt.get_property(sym!("outside-staff-padding"))?, get_default_outside_staff_padding()?);
            let horizon_padding = to_real(elt.get_property(sym!("outside-staff-horizontal-padding"))?, 0.0);
            let mut x_extent = elt.extent(x_common, Axis::X)?;
            x_extent.widen(horizon_padding);

            let mut dir = get_grob_direction(elt)?;
            if dir == CENTER {
                warn::warning("an outside-staff object should have a direction, defaulting to up", "");
                dir = UP;
            }

            if x_extent.at(LEFT) <= last_end[dir] && polite {
                skipped_elements.push(elt);
                continue;
            }
            last_end[dir] = x_extent.at(RIGHT);

            let orig_skyp = elt.get_property(sym!("vertical-skylines"))?;
            if !SkylinePair::is_scm(orig_skyp) {
                continue;
            }
            let mut v_skylines = SkylinePair::from_value(orig_skyp)?;
            if v_skylines.is_empty() {
                continue;
            }
            // Find the riders associated with this grob, and merge their
            // skylines with elt's skyline.
            let mut rider_v_skylines = Vec::new();
            for (_, rider) in riders.iter().filter(|(ancestor, _)| *ancestor == elt) {
                let v_rider_scm = rider.get_property(sym!("vertical-skylines"))?;
                if SkylinePair::is_scm(v_rider_scm) {
                    let mut v_rider = SkylinePair::from_value(v_rider_scm)?;
                    v_rider.shift(rider.relative_coordinate(x_common, Axis::X)?);
                    v_rider.raise(rider.relative_coordinate(y_common, Axis::Y)?);
                    rider_v_skylines.push(v_rider);
                }
            }
            v_skylines.shift(elt.relative_coordinate(x_common, Axis::X)?);
            v_skylines.raise(elt.relative_coordinate(y_common, Axis::Y)?);
            v_skylines.merge(&SkylinePair::from_skyline_pairs(&rider_v_skylines));

            avoid_outside_staff_collisions(
                elt,
                &mut v_skylines,
                padding,
                horizon_padding,
                &placed.v_skylines[dir],
                &placed.paddings[dir],
                &placed.horizon_paddings[dir],
                dir,
            );

            elt.set_property(sym!("outside-staff-priority"), Value::FALSE)?;
            placed.v_skylines[dir].push(v_skylines);
            placed.paddings[dir].push(padding);
            placed.horizon_paddings[dir].push(horizon_padding);
        }
        elements = skipped_elements;
    }
    Ok(())
}

/// `Axis_group_interface::outside_staff_ancestor`: the closest Y ancestor
/// that has an `outside-staff-priority`.
pub fn outside_staff_ancestor(me: &'static Grob) -> R<Option<&'static Grob>> {
    let Some(parent) = me.get_y_parent() else { return Ok(None) };

    if number::is_number(parent.get_property(sym!("outside-staff-priority"))?) {
        return Ok(Some(parent));
    }

    outside_staff_ancestor(parent)
}

/// `Skyline_key`
#[derive(Clone)]
struct SkylineKey {
    grob: &'static Grob,
    priority: f64,
    left_extent: f64,
}

fn skyline_key_less(k1: &SkylineKey, k2: &SkylineKey) -> bool {
    if k1.priority != k2.priority {
        return k1.priority < k2.priority;
    }

    k1.left_extent < k2.left_extent
}

/// `Axis_group_interface::skyline_spacing`: places the outside-staff
/// elements of `me`, and returns the skylines of all its elements.
///
/// Cross-staff grobs are left out of the skylines altogether: they cannot
/// be formatted until the distance between staves is known, which in turn
/// should depend on them.  So staves may come too close for a cross-staff
/// grob, and cross-staff grobs get no skyline placement.
pub fn skyline_spacing(me: &'static Grob) -> R<SkylinePair> {
    let set_name = if GrobArray::unsmob(me.get_object(sym!("vertical-skyline-elements"))?).is_some() {
        sym!("vertical-skyline-elements")
    } else {
        sym!("elements")
    };
    let orig_elements = extract_grob_set(Some(me), set_name)?;
    let x_common = common_refpoint_of_array(&orig_elements, Some(me), Axis::X);
    let mut y_common = common_refpoint_of_array(&orig_elements, Some(me), Axis::Y);

    if y_common != Some(me) {
        me.programming_error("Some of my vertical-skyline-elements are outside my VerticalAxisGroup.");
        y_common = Some(me);
    }

    let mut elements: Vec<SkylineKey> = Vec::with_capacity(orig_elements.len());
    for g in orig_elements {
        // As a sanity check, no grob with an outside-staff priority may
        // have a Y parent that has one too: it would be moved twice.
        let mut priority = to_real(g.get_property(sym!("outside-staff-priority"))?, f64::NEG_INFINITY);
        let mut left_extent = 0.0;
        if !priority.is_infinite() {
            if outside_staff_ancestor(g)?.is_some() {
                g.warning("Cannot set outside-staff-priority for element and elements' Y parent.");
                g.set_property(sym!("outside-staff-priority"), Value::FALSE)?;
                priority = f64::NEG_INFINITY;
            } else {
                left_extent = g.extent(x_common, Axis::X)?.at(LEFT);
            }
        }
        elements.push(SkylineKey { grob: g, priority, left_extent });
    }

    cxx_sort::stable_sort_by_less(&mut elements, true, skyline_key_less);

    // A rider is a grob that is not outside-staff, but has an outside-staff
    // ancestor, with which it is moved along: (ancestor, rider).
    let mut riders: Vec<(&'static Grob, &'static Grob)> = Vec::new();

    let mut i = 0;
    let mut inside_staff_skylines: Vec<SkylinePair> = Vec::new();

    while i < elements.len() && elements[i].priority.is_infinite() {
        let elt = elements[i].grob;
        i += 1;
        if let Some(ancestor) = outside_staff_ancestor(elt)? {
            riders.push((ancestor, elt));
        } else if !elt.get_property_bool(sym!("cross-staff"))? {
            let maybe_pair = elt.get_property(sym!("vertical-skylines"))?;
            if !SkylinePair::is_scm(maybe_pair) {
                continue;
            }
            let mut skyp = SkylinePair::from_value(maybe_pair)?;
            if skyp.is_empty() {
                continue;
            }
            skyp.shift(elt.relative_coordinate(x_common, Axis::X)?);
            skyp.raise(elt.relative_coordinate(y_common, Axis::Y)?);
            inside_staff_skylines.push(skyp);
        }
    }

    let mut skylines = SkylinePair::from_skyline_pairs(&inside_staff_skylines);

    // The skylines of all outside-staff grobs that have been processed
    // already, to check the next outside-staff grob for collisions with.
    let mut placed = PlacedSkylines {
        v_skylines: Drul::new(vec![skylines.clone()], vec![skylines.clone()]),
        paddings: Drul::new(vec![0.0], vec![0.0]),
        horizon_paddings: Drul::new(vec![0.0], vec![0.0]),
    };

    while i < elements.len() {
        if elements[i].grob.get_property_bool(sym!("cross-staff"))? {
            i += 1;
            continue;
        }

        // Collect all the outside-staff grobs that have a particular priority.
        let mut current_elts = vec![elements[i].grob];
        while i + 1 < elements.len() && elements[i].priority == elements[i + 1].priority {
            if !elements[i + 1].grob.get_property_bool(sym!("cross-staff"))? {
                current_elts.push(elements[i + 1].grob);
            }
            i += 1;
        }

        add_grobs_of_one_priority(me, &mut placed, current_elts, x_common, y_common, &riders)?;
        i += 1;
    }

    // Now everything in the placed skylines has been shifted appropriately;
    // merge them all to get the complete outline.
    let mut other_skylines = SkylinePair::from_skyline_pairs(&placed.v_skylines[UP]);
    other_skylines.merge(&SkylinePair::from_skyline_pairs(&placed.v_skylines[DOWN]));
    skylines.merge(&other_skylines);

    // The skylines are relative to the common refpoint; shift them back.
    skylines.shift(-me.relative_coordinate(x_common, Axis::X)?);

    Ok(skylines)
}

/// `Axis_group_interface::calc_pure_staff_staff_spacing`, the Scheme callback `ly:axis-group-interface::calc-pure-staff-staff-spacing`.
pub fn calc_pure_staff_staff_spacing(smob: Value, start: Value, end: Value) -> R {
    // Upstream does not check the grob, and dereferences a null pointer.
    let me = assert_smob::<Grob>("calc_pure_staff_staff_spacing", 1, smob, "Grob")?;
    calc_maybe_pure_staff_staff_spacing(me, true, scm_to_vsize(start)?, scm_to_vsize(end)?)
}

/// `Axis_group_interface::calc_staff_staff_spacing`, the Scheme callback `ly:axis-group-interface::calc-staff-staff-spacing`.
pub fn calc_staff_staff_spacing(smob: Value) -> R {
    // Upstream does not check the grob, and dereferences a null pointer.
    let me = assert_smob::<Grob>("calc_staff_staff_spacing", 1, smob, "Grob")?;
    calc_maybe_pure_staff_staff_spacing(me, false, 0, INT_MAX)
}

/// `Axis_group_interface::calc_maybe_pure_staff_staff_spacing`
pub fn calc_maybe_pure_staff_staff_spacing(me: &'static Grob, pure: bool, start: usize, end: usize) -> R<Value> {
    if let Some(grouper) = Grob::unsmob(me.get_object(sym!("staff-grouper"))?) {
        let within_group = staff_grouper_interface::maybe_pure_within_group(grouper, me, pure, start, end)?;
        return if within_group {
            grouper.get_maybe_pure_property(sym!("staff-staff-spacing"), pure, start, end)
        } else {
            grouper.get_maybe_pure_property(sym!("staffgroup-staff-spacing"), pure, start, end)
        };
    }
    me.get_maybe_pure_property(sym!("default-staff-staff-spacing"), pure, start, end)
}

pub(crate) fn init() {
    prim!("ly:axis-group-interface::width", 1, 0, false, |a| width(a[0]));
    prim!("ly:axis-group-interface::calc-x-common", 1, 0, false, |a| calc_x_common(a[0]));
    prim!("ly:axis-group-interface::calc-y-common", 1, 0, false, |a| calc_y_common(a[0]));
    prim!("ly:axis-group-interface::height", 1, 0, false, |a| height(a[0]));
    prim!("ly:axis-group-interface::pure-height", 3, 0, false, |a| pure_height(a[0], a[1], a[2]));
    prim!("ly:axis-group-interface::calc-skylines", 1, 0, false, |a| calc_skylines(a[0]));
    prim!("ly:axis-group-interface::combine-skylines", 1, 0, false, |a| combine_skylines(a[0]));
    prim!("ly:axis-group-interface::adjacent-pure-heights", 1, 0, false, |a| adjacent_pure_heights(a[0]));
    prim!("ly:axis-group-interface::calc-staff-staff-spacing", 1, 0, false, |a| calc_staff_staff_spacing(a[0]));
    prim!("ly:axis-group-interface::calc-pure-staff-staff-spacing", 3, 0, false, |a| calc_pure_staff_staff_spacing(a[0], a[1], a[2]));
    prim!("ly:axis-group-interface::calc-pure-relevant-grobs", 1, 0, false, |a| calc_pure_relevant_grobs(a[0]));
    prim!("ly:axis-group-interface::calc-pure-y-common", 1, 0, false, |a| calc_pure_y_common(a[0]));

    // lily/axis-group-interface-scheme.cc
    prim!("ly:relative-group-extent", 3, 0, false, |a| {
        const SUBR: &str = "ly_relative_group_extent";
        let ga = GrobArray::unsmob(a[0]);
        if ga.is_none() && !a[0].is_list() {
            // SCM_ASSERT_TYPE with __FUNCTION__: the C++ name, as it is.
            return error::wrong_type_expecting(SUBR, 1, "list or Grob_array", a[0]);
        }
        let com = assert_smob::<Grob>(SUBR, 2, a[1], "Grob")?;
        let Some(axis) = Axis::from_value(a[2]) else { return type_error(SUBR, 3, a[2], "axis") };
        let elements = match ga {
            Some(ga) => ga.array(),
            None => GrobArray::unsmob(grob_list_to_grob_array(a[0])).map_or_else(Vec::new, GrobArray::array),
        };
        let ext = relative_group_extent(&elements, Some(com), axis)?;
        Ok(ext.to_value())
    });
    prim!("ly:generic-bound-extent", 2, 0, false, |a| {
        const SUBR: &str = "ly_generic_bound_extent";
        let g = assert_smob::<Grob>(SUBR, 1, a[0], "Grob")?;
        let com = assert_smob::<Grob>(SUBR, 2, a[1], "Grob")?;

        let ext = generic_bound_extent(g, Some(com), Axis::X)?;
        Ok(ext.to_value())
    });
    prim!("ly:axis-group-interface::add-element", 2, 0, false, |a| {
        const SUBR: &str = "ly_axis_group_interface__add_element";
        let g = assert_smob::<Grob>(SUBR, 1, a[0], "Grob")?;
        let elem = assert_smob::<Grob>(SUBR, 2, a[1], "Grob")?;
        add_element(g, elem)?;
        Ok(Value::UNSPECIFIED)
    });
}
