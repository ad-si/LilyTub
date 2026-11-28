//! Stacking grobs along an axis (lily/align-interface.cc,
//! lily/include/align-interface.hh).

use lilypot_scheme::{R, Value, prim, sym};

use crate::general::assoc;
use crate::grob::{axis_offset_symbol, axis_parent_positioning, common_refpoint_of_array, extract_grob_set, has_interface, vsize_to_scm};
use crate::layout::axis_group_interface::{self, INT_MAX, max};
use crate::layout::hara_kiri_group_spanner;
use crate::layout::prelude::*;
use crate::misc::contract;

/// Seams to `Page_layout_problem` (lily/page-layout-problem.cc), which has
/// no module of its own yet.  Each function stands for the upstream
/// function of the same name.
mod page_layout_problem {
    use lilypot_scheme::{R, Value};

    use crate::layout::page_layout_problem as plp;
    use crate::layout::prelude::*;

    pub fn get_spacing_spec(before: &'static Grob, after: &'static Grob, pure: bool, start: usize, end: usize) -> R<Value> {
        plp::get_spacing_spec(Some(before), Some(after), pure, start, end)
    }

    /// The number `sym` stands for in the spacing spec, if any.
    pub fn read_spacing_spec(spec: Value, sym: Value) -> R<Option<f64>> {
        let mut x = 0.0;
        Ok(plp::read_spacing_spec(spec, &mut x, sym).then_some(x))
    }

    pub fn is_spaceable(g: &'static Grob) -> R<bool> {
        plp::is_spaceable(g)
    }

    pub fn get_fixed_spacing(
        before: &'static Grob,
        after: &'static Grob,
        spaceable_index: i32,
        pure: bool,
        start: usize,
        end: usize,
    ) -> R<f64> {
        plp::get_fixed_spacing(before, after, spaceable_index, pure, start, end)
    }

    /// `Page_layout_problem layout (NULL, SCM_EOL, ly_list (sys->self_scm ()));
    /// layout.solution (true);`
    pub fn solve_single_system(sys: System) -> R<()> {
        plp::PageLayoutProblem::new(None, Value::NIL, Value::list(&[sys.grob().self_scm()]))?.solution(true)?;
        Ok(())
    }
}

/// `Align_interface::align_to_minimum_distances`, the Scheme callback `ly:align-interface::align-to-minimum-distances`.
pub fn align_to_minimum_distances(smob: Value) -> R {
    let me = assert_smob::<Grob>("align_to_minimum_distances", 1, smob, "Grob")?;

    me.set_property(sym!("positioning-done"), Value::TRUE)?;

    align_elements_to_minimum_distances(me, axis(me)?)?;

    Ok(Value::TRUE)
}

/// `Align_interface::align_to_ideal_distances`, the Scheme callback `ly:align-interface::align-to-ideal-distances`.
pub fn align_to_ideal_distances(smob: Value) -> R {
    let me = assert_smob::<Grob>("align_to_ideal_distances", 1, smob, "Grob")?;

    me.set_property(sym!("positioning-done"), Value::TRUE)?;

    align_elements_to_ideal_distances(me)?;

    Ok(Value::TRUE)
}

/// `get_skylines`: the skylines of the VerticalAxisGroup `g`.  When pure,
/// they are flat skylines made from the pure extents.
fn get_skylines(g: &'static Grob, a: Axis, other_common: Option<&'static Grob>, pure: bool, start: usize, end: usize) -> R<SkylinePair> {
    if !pure {
        let sym = if a == Axis::Y { sym!("vertical-skylines") } else { sym!("horizontal-skylines") };
        let skyp_scm = g.get_property(sym)?;
        let mut skylines = SkylinePair::new();
        if SkylinePair::is_scm(skyp_scm) {
            skylines = SkylinePair::from_value(skyp_scm)?;
            // The skyline is relative to g.  To compare it to skylines of
            // other grobs, it is shifted to the common reference.
            let offset = g.relative_coordinate(other_common, a.other())?;
            skylines.shift(offset);
        }

        return Ok(skylines);
    }

    if hara_kiri_group_spanner::request_suicide(g, start, end)? {
        return Ok(SkylinePair::new());
    }

    assert!(a == Axis::Y, "pure skylines exist for the Y axis only");
    let mut extent = g.pure_y_extent(Some(g), start, end)?;
    let mut boxes = Vec::new();

    // A hack for better accuracy of the pure height of VerticalAlignment.
    // Often a treble clef is the highest element of one system and a low
    // note (or lyrics) the lowest of another.  The two never collide, but
    // bounding boxes do not know, which overestimates the pure height,
    // especially of systems with many staves.  So the skyline has two
    // parts: one for most of the grobs, and one for the breakable grobs
    // at the beginning of the system, so that tall clefs are compared
    // with the clefs of the other staff only.
    if has_interface(Some(g), sym!("axis-group-interface")) {
        extent = axis_group_interface::rest_of_line_pure_height(g, start, end)?;
        let begin_of_line_extent = axis_group_interface::begin_of_line_pure_height(g, start)?;
        if !begin_of_line_extent.is_empty() {
            boxes.push(Box::new(Interval::new(f64::NEG_INFINITY, -1.0), begin_of_line_extent));
        }
    }

    if !extent.is_empty() {
        boxes.push(Box::new(Interval::new(0.0, f64::INFINITY), extent));
    }

    Ok(SkylinePair::from_boxes(&boxes, Axis::X))
}

/// `Align_interface::get_minimum_translations`
pub fn get_minimum_translations(me: &'static Grob, all_grobs: &[&'static Grob], a: Axis) -> R<Vec<f64>> {
    internal_get_minimum_translations(me, all_grobs, a, true, false, 0, 0)
}

/// `Align_interface::get_pure_minimum_translations`
pub fn get_pure_minimum_translations(me: &'static Grob, all_grobs: &[&'static Grob], a: Axis, start: usize, end: usize) -> R<Vec<f64>> {
    internal_get_minimum_translations(me, all_grobs, a, true, true, start, end)
}

/// `Align_interface::get_minimum_translations_without_min_dist`
pub fn get_minimum_translations_without_min_dist(me: &'static Grob, all_grobs: &[&'static Grob], a: Axis) -> R<Vec<f64>> {
    internal_get_minimum_translations(me, all_grobs, a, false, false, 0, 0)
}

/// `Align_interface::internal_get_minimum_translations`: the offset of
/// each of `elems` when they are stacked as closely as possible.
///
/// Without `include_fixed_spacing`, only collisions (plus padding) and the
/// spacing spec between adjacent staves constrain the result.  With it,
/// constraints from line-break-system-details, basic-distance with
/// stretchability 0, and staff-staff-spacing of spaceable staves with loose
/// lines in between count as well: that is for the minimum height of a
/// system, not for laying out the page (centred dynamics would break when
/// there is a fixed alignment).
pub fn internal_get_minimum_translations(
    me: &'static Grob,
    elems: &[&'static Grob],
    a: Axis,
    mut include_fixed_spacing: bool,
    pure: bool,
    start: usize,
    end: usize,
) -> R<Vec<f64>> {
    if !pure && a == Axis::Y && me.as_spanner().is_some() && me.get_system()?.is_none() {
        me.programming_error("vertical alignment called before line-breaking");
    }

    // Check the cache.
    if pure {
        let key = Value::cons(vsize_to_scm(start), vsize_to_scm(end));
        let alist = me.get_property(sym!("minimum-translations-alist"))?;
        let fv = assoc(key, alist).and_then(|h| h.as_pair()).map_or(Value::NIL, |p| p.cdr());
        if !fv.is_nil() {
            return Ok(fv.iter().map(|x| to_real(x, 0.0)).collect());
        }
    }

    // Things like system-system-spacing and alignment-distances only make
    // sense for the toplevel VerticalAlignment, not for something like a
    // BassFigureAlignment.
    if me.get_y_parent().and_then(|p| p.as_system()).is_none() {
        include_fixed_spacing = false;
    }

    let stacking_dir = me.get_property_direction(sym!("stacking-dir"), DOWN)?;

    let other_common = common_refpoint_of_array(elems, Some(me), a.other());

    let mut where_ = 0.0;
    let default_padding = me.get_property_real(sym!("padding"), 0.0)?;
    let mut translates: Vec<f64> = Vec::new();
    let mut down_skyline = Skyline::new(stacking_dir);
    let mut last_nonempty_element: Option<&'static Grob> = None;
    let mut last_spaceable_element_pos = 0.0;
    let mut last_spaceable_element: Option<&'static Grob> = None;
    let mut last_spaceable_skyline = Skyline::new(stacking_dir);
    let mut spaceable_count = 0;
    for (j, elem) in elems.iter().copied().enumerate() {
        let mut dy;
        let mut padding = default_padding;

        let skyline = get_skylines(elem, a, other_common, pure, start, end)?;

        if skyline.is_empty() {
            translates.push(where_);
            continue;
        }

        match last_nonempty_element {
            None => {
                dy = skyline[-stacking_dir].max_height() + padding;
                for translate in translates.iter_mut().take(j) {
                    *translate = stacking_dir.sign() * dy;
                }
            }
            Some(last_nonempty) => {
                let mut spec = page_layout_problem::get_spacing_spec(last_nonempty, elem, pure, start, end)?;
                if let Some(x) = page_layout_problem::read_spacing_spec(spec, sym!("padding"))? {
                    padding = x;
                }

                dy = down_skyline.distance(&skyline[-stacking_dir], 0.0) + padding;

                if let Some(spec_distance) = page_layout_problem::read_spacing_spec(spec, sym!("minimum-distance"))? {
                    dy = max(dy, spec_distance);
                }
                // Consider the likely final spacing when estimating the
                // distance between staves of the full score.
                if INT_MAX == end
                    && 0 == start
                    && let Some(spec_distance) = page_layout_problem::read_spacing_spec(spec, sym!("basic-distance"))?
                {
                    dy = max(dy, spec_distance);
                }

                if include_fixed_spacing
                    && page_layout_problem::is_spaceable(elem)?
                    && let Some(last_spaceable) = last_spaceable_element
                {
                    // Spaceable staves may have constraints coming from
                    // the previous spaceable staff as well as from the
                    // previous staff.
                    spec = page_layout_problem::get_spacing_spec(last_spaceable, elem, pure, start, end)?;
                    let spaceable_padding = page_layout_problem::read_spacing_spec(spec, sym!("padding"))?.unwrap_or(0.0);
                    dy = max(
                        dy,
                        contract(
                            stacking_dir.sign(),
                            last_spaceable_element_pos - where_,
                            last_spaceable_skyline.distance(&skyline[-stacking_dir], 0.0),
                        ) + spaceable_padding,
                    );

                    if let Some(spaceable_min_distance) = page_layout_problem::read_spacing_spec(spec, sym!("minimum-distance"))? {
                        dy = max(dy, contract(stacking_dir.sign(), last_spaceable_element_pos - where_, spaceable_min_distance));
                    }

                    dy = max(dy, page_layout_problem::get_fixed_spacing(last_spaceable, elem, spaceable_count, pure, start, end)?);
                }
            }
        }

        dy = max(0.0, dy);
        down_skyline.raise((-stacking_dir).sign() * dy);
        down_skyline.merge(&skyline[stacking_dir]);
        where_ = contract(stacking_dir.sign(), dy, where_);
        translates.push(where_);

        if page_layout_problem::is_spaceable(elem)? {
            spaceable_count += 1;
            last_spaceable_element = Some(elem);
            last_spaceable_element_pos = where_;
            last_spaceable_skyline = down_skyline.clone();
        }
        last_nonempty_element = Some(elem);
    }

    if pure {
        let mut mta = me.get_property(sym!("minimum-translations-alist"))?;
        let key = Value::cons(vsize_to_scm(start), vsize_to_scm(end));
        let values: Vec<Value> = translates.iter().map(|t| Value::real(*t)).collect();
        mta = Value::cons(Value::cons(key, Value::list(&values)), mta);
        me.set_property(sym!("minimum-translations-alist"), mta)?;
    }
    Ok(translates)
}

/// `Align_interface::align_elements_to_ideal_distances`
pub fn align_elements_to_ideal_distances(me: &'static Grob) -> R<()> {
    match me.get_system()? {
        Some(sys) => page_layout_problem::solve_single_system(sys),
        None => {
            warn::programming_error("vertical alignment called before line breaking", "");
            Ok(())
        }
    }
}

/// `Align_interface::align_elements_to_minimum_distances`
pub fn align_elements_to_minimum_distances(me: &'static Grob, a: Axis) -> R<()> {
    let all_grobs = extract_grob_set(Some(me), sym!("elements"))?;

    let translates = get_minimum_translations(me, &all_grobs, a)?;
    if !translates.is_empty() {
        for (j, g) in all_grobs.iter().enumerate() {
            g.translate_axis(translates[j], a);
        }
    }
    Ok(())
}

/// `Align_interface::get_pure_child_y_translation`
pub fn get_pure_child_y_translation(me: &'static Grob, ch: &'static Grob, start: usize, end: usize) -> R<f64> {
    let all_grobs = extract_grob_set(Some(me), sym!("elements"))?;
    let translates = get_pure_minimum_translations(me, &all_grobs, Axis::Y, start, end)?;

    if translates.is_empty() {
        return Ok(0.0);
    }
    for (i, g) in all_grobs.iter().enumerate() {
        if *g == ch {
            return Ok(translates[i]);
        }
    }

    warn::programming_error("tried to get a translation for something that is no child of mine", "");
    Ok(0.0)
}

/// `Align_interface::axis`: the first of the `axes`.
pub fn axis(me: &'static Grob) -> R<Axis> {
    Ok(Axis::from_value(me.get_property(sym!("axes"))?.car()?).unwrap_or(Axis::X))
}

/// `Align_interface::add_element`
pub fn add_element(me: &'static Grob, element: &'static Grob) -> R<()> {
    let a = axis(me)?;
    let sym = axis_offset_symbol(a);
    let proc = axis_parent_positioning(a);

    element.set_property(sym, proc)?;
    axis_group_interface::add_element(me, element)
}

pub(crate) fn init() {
    prim!("ly:align-interface::align-to-minimum-distances", 1, 0, false, |a| align_to_minimum_distances(a[0]));
    prim!("ly:align-interface::align-to-ideal-distances", 1, 0, false, |a| align_to_ideal_distances(a[0]));
}
