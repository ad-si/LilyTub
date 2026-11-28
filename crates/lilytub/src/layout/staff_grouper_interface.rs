//! Grobs that collect staves together (lily/staff-grouper-interface.cc,
//! lily/include/staff-grouper-interface.hh).

use lilytub_scheme::{R, sym};

use crate::grob::missing::page_layout_problem_is_spaceable;
use crate::grob::{extract_grob_set, has_interface};
use crate::layout::hara_kiri_group_spanner;
use crate::layout::prelude::*;

/// `Staff_grouper_interface::get_extremal_staff`: the furthest staff in
/// direction `dir` whose X extent (relative to `refpoint`) overlaps `iv`.
///
/// This is meant to work for a VerticalAlignment as well, though that has
/// no staff-grouper interface: both kinds of grob are made by the
/// Vertical_align_engraver and hold elements meeting the same criteria.
pub fn get_extremal_staff(me: &'static Grob, refpoint: Option<&'static Grob>, dir: Direction, iv: Interval) -> R<Option<&'static Grob>> {
    let elts = extract_grob_set(Some(me), sym!("elements"))?;
    let order: Vec<usize> = if dir == UP { (0..elts.len()).collect() } else { (0..elts.len()).rev().collect() };
    for i in order {
        if has_interface(Some(elts[i]), sym!("hara-kiri-group-spanner-interface")) {
            hara_kiri_group_spanner::consider_suicide(elts[i])?;
        }

        let mut intersection = elts[i].extent(refpoint, Axis::X)?;
        intersection.intersect(iv);
        if elts[i].is_live() && !intersection.is_empty() {
            return Ok(Some(elts[i]));
        }
    }
    Ok(None)
}

/// `Staff_grouper_interface::maybe_pure_within_group`: whether `child` is
/// in the "interior" of this staff grouper, i.e. the next spaceable,
/// living child after it belongs to the group.
pub fn maybe_pure_within_group(me: &'static Grob, child: &'static Grob, pure: bool, start: usize, end: usize) -> R<bool> {
    let elts = extract_grob_set(Some(me), sym!("elements"))?;

    let Some(i) = elts.iter().position(|elt| *elt == child) else { return Ok(false) };

    for elt in &elts[i + 1..] {
        if page_layout_problem_is_spaceable(elt)?
            && ((pure && !hara_kiri_group_spanner::request_suicide(elt, start, end)?) || (!pure && elt.is_live()))
        {
            return Ok(Some(me) == Grob::unsmob(elt.get_object(sym!("staff-grouper"))?));
        }
    }

    // Without a spaceable, living child after it, the child does not
    // count as within the group.
    Ok(false)
}

pub(crate) fn init() {}
