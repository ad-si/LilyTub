//! Axis groups that remove themselves when they are empty
//! (lily/hara-kiri-group-spanner.cc, lily/include/hara-kiri-group-spanner.hh).

use lilytub_scheme::value::Vector;
use lilytub_scheme::{R, Value, prim, sym};

use crate::grob::{extract_grob_set, scm_to_vsize, vsize_to_scm};
use crate::layout::axis_group_interface::{self, INT_MAX, null_dereference, vsize_or};
use crate::layout::prelude::*;

/// `Hara_kiri_group_spanner::y_extent`, the Scheme callback `ly:hara-kiri-group-spanner::y-extent`.
pub fn y_extent(smob: Value) -> R {
    let me = assert_smob::<Grob>("y_extent", 1, smob, "Grob")?;
    consider_suicide(me)?;
    axis_group_interface::generic_group_extent(me, Axis::Y)
}

/// `Hara_kiri_group_spanner::calc_skylines`, the Scheme callback `ly:hara-kiri-group-spanner::calc-skylines`.
pub fn calc_skylines(smob: Value) -> R {
    let me = assert_smob::<Grob>("calc_skylines", 1, smob, "Grob")?;
    consider_suicide(me)?;
    axis_group_interface::calc_skylines(smob)
}

/// `Hara_kiri_group_spanner::pure_height`, the Scheme callback `ly:hara-kiri-group-spanner::pure-height`.
pub fn pure_height(smob: Value, start_scm: Value, end_scm: Value) -> R {
    let me = assert_smob::<Grob>("pure_height", 1, smob, "Grob")?;
    let start = vsize_or(start_scm, 0);
    let end = vsize_or(end_scm, INT_MAX);

    if request_suicide(me, start, end)? {
        return Ok(Interval::EMPTY.to_value());
    }

    Ok(axis_group_interface::pure_group_height(me, start, end)?.to_value())
}

/// `find_in_range`: whether the ascending `vector` of ranks has an
/// element from `min` to `max` among those with index `low` up to `hi`.
fn find_in_range(vector: &Vector, low: usize, hi: usize, min: usize, max: usize) -> R<bool> {
    if low >= hi {
        return Ok(false);
    }

    let mid = low + (hi - low) / 2;
    let val = scm_to_vsize(vector.get(mid))?;
    if val >= min && val <= max {
        return Ok(true);
    } else if val < min {
        return find_in_range(vector, mid + 1, hi, min, max);
    }
    find_in_range(vector, low, mid, min, max)
}

/// `Hara_kiri_group_spanner::request_suicide`: whether the group would be
/// removed from a line running from column rank `start` to `end`.
pub fn request_suicide(me: &'static Grob, start: usize, end: usize) -> R<bool> {
    let foes = extract_grob_set(Some(me), sym!("make-dead-when"))?;
    for foe in foes {
        if foe.is_live() && !request_suicide_alone(foe, start, end)? {
            return Ok(true);
        }
    }

    if !request_suicide_alone(me, start, end)? {
        return Ok(false);
    }

    let friends = extract_grob_set(Some(me), sym!("keep-alive-with"))?;
    for friend in friends {
        if friend.is_live() && !request_suicide_alone(friend, start, end)? {
            return Ok(false);
        }
    }

    Ok(true)
}

/// `Hara_kiri_group_spanner::request_suicide_alone`
pub fn request_suicide_alone(me: &'static Grob, start: usize, end: usize) -> R<bool> {
    if !me.get_property_bool(sym!("remove-empty"))? {
        return Ok(false);
    }

    let remove_first = me.get_property_bool(sym!("remove-first"))?;
    if !remove_first && start == 0 {
        return Ok(false);
    }

    let important = me.get_property(sym!("important-column-ranks"))?;
    if let Some(vector) = important.get::<Vector>() {
        let len = vector.len();
        // The interval is too small to find any relevant columns.  The
        // difference wraps around for `start > end`, as upstream's does.
        if end < 2 || end.wrapping_sub(start) < 2 {
            return Ok(true);
        }
        if find_in_range(vector, 0, len, start.wrapping_add(1), end - 1)? {
            return Ok(false);
        }
    } else {
        // Build the cache of important columns.
        let worth = extract_grob_set(Some(me), sym!("items-worth-living"))?;
        let mut ranks: Vec<usize> = Vec::new();

        for w in worth {
            let iv = w.spanned_column_rank_interval()?;
            let mut j = iv.at(LEFT);
            while j <= iv.at(RIGHT) {
                ranks.push(j);
                // Upstream would not terminate here.
                let Some(next) = j.checked_add(1) else { break };
                j = next;
            }
        }
        ranks.sort_unstable();
        ranks.dedup();

        let scm_vec = Value::vector(ranks.iter().map(|r| vsize_to_scm(*r)).collect());
        me.set_property(sym!("important-column-ranks"), scm_vec)?;

        return request_suicide(me, start, end);
    }

    Ok(true)
}

/// `Hara_kiri_group_spanner::unpure_request_suicide`: whether the group
/// is to be removed from its line, after line breaking.
pub fn unpure_request_suicide(me: &'static Grob) -> R<bool> {
    let foes = extract_grob_set(Some(me), sym!("make-dead-when"))?;
    for foe in foes {
        if foe.is_live() && !unpure_request_suicide_alone(foe)? {
            return Ok(true);
        }
    }

    if !unpure_request_suicide_alone(me)? {
        return Ok(false);
    }

    let friends = extract_grob_set(Some(me), sym!("keep-alive-with"))?;
    for friend in friends {
        if friend.is_live() && !unpure_request_suicide_alone(friend)? {
            return Ok(false);
        }
    }

    Ok(true)
}

/// `Hara_kiri_group_spanner::unpure_request_suicide_alone`
pub fn unpure_request_suicide_alone(me: &'static Grob) -> R<bool> {
    if !me.get_property_bool(sym!("remove-empty"))? {
        return Ok(false);
    }

    let remove_first = me.get_property_bool(sym!("remove-first"))?;
    if !remove_first {
        let Some(sp) = me.as_spanner() else {
            return null_dereference("Hara_kiri_group_spanner::unpure_request_suicide_alone", "a hara-kiri group that is no spanner");
        };
        let mut left = 0;
        if let Some(l) = sp.get_bound(LEFT)? {
            let Some(col) = l.get_column() else {
                return null_dereference("Hara_kiri_group_spanner::unpure_request_suicide_alone", "the column of the left bound");
            };
            left = col.get_rank();
        }
        if left == 0 {
            return Ok(false);
        }
    }

    let worth = extract_grob_set(Some(me), sym!("items-worth-living"))?;
    for worth_item in worth {
        if worth_item.is_live() {
            return Ok(false);
        }
    }

    Ok(true)
}

/// `Hara_kiri_group_spanner::consider_suicide`: kills the group and all
/// its children if it is to be removed.
pub fn consider_suicide(me: &'static Grob) -> R<()> {
    if !unpure_request_suicide(me)? {
        return Ok(());
    }

    let mut childs = Vec::new();
    axis_group_interface::get_children(me, &mut childs)?;
    for child in childs {
        child.suicide();
    }

    // Very appropriate name here :-)
    me.suicide();
    Ok(())
}

/// `Hara_kiri_group_spanner::force_hara_kiri_callback`, the Scheme callback `ly:hara-kiri-group-spanner::force-hara-kiri-callback`.
///
/// Offsets and dimensions of elements in a hara-kiri group cannot be
/// relied on; this callback makes sure that hara-kiri has been done before
/// they are asked for.
pub fn force_hara_kiri_callback(smob: Value) -> R {
    let me = assert_smob::<Grob>("force_hara_kiri_callback", 1, smob, "Grob")?;
    consider_suicide(me)?;
    Ok(Value::real(0.0))
}

/// `Hara_kiri_group_spanner::force_hara_kiri_in_y_parent_callback`, the Scheme callback `ly:hara-kiri-group-spanner::force-hara-kiri-in-y-parent-callback`.
pub fn force_hara_kiri_in_y_parent_callback(smob: Value) -> R {
    let daughter = assert_smob::<Grob>("force_hara_kiri_in_y_parent_callback", 1, smob, "Grob")?;
    let Some(parent) = daughter.get_y_parent() else {
        return null_dereference("Hara_kiri_group_spanner::force_hara_kiri_in_y_parent_callback", "the Y parent of a grob");
    };
    force_hara_kiri_callback(parent.self_scm())?;
    Ok(Value::real(0.0))
}

/// `Hara_kiri_group_spanner::add_interesting_item`
pub fn add_interesting_item(me: &'static Grob, n: &'static Grob) -> R<()> {
    pointer_group_interface::add_unordered_grob(me, sym!("items-worth-living"), n)
}

pub(crate) fn init() {
    prim!("ly:hara-kiri-group-spanner::force-hara-kiri-callback", 1, 0, false, |a| force_hara_kiri_callback(a[0]));
    prim!("ly:hara-kiri-group-spanner::y-extent", 1, 0, false, |a| y_extent(a[0]));
    prim!("ly:hara-kiri-group-spanner::calc-skylines", 1, 0, false, |a| calc_skylines(a[0]));
    prim!("ly:hara-kiri-group-spanner::pure-height", 3, 0, false, |a| pure_height(a[0], a[1], a[2]));
    prim!("ly:hara-kiri-group-spanner::force-hara-kiri-in-y-parent-callback", 1, 0, false, |a| force_hara_kiri_in_y_parent_callback(a[0]));
}
