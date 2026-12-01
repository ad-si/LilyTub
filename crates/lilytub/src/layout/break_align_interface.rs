//! Break alignment: the spacing of clefs, key signatures, bar lines etc.
//! within a non-musical column, and the objects aligned on them
//! (lily/break-alignment-interface.cc, lily/include/break-align-interface.hh).
//!
//! Three classes share the file: `Break_alignment_interface` (the
//! BreakAlignment), `Break_aligned_interface` (the items and groups in it)
//! and `Break_alignable_interface` (what is aligned on one of them).

use lilytub_scheme::value::Vector;
use lilytub_scheme::{R, Value, error, prim, sym};

use crate::grob::{VPOS, extract_grob_set, has_interface};
use crate::layout::align_interface;
use crate::layout::prelude::*;
use crate::spring::{max, to_double};

/// `scm_assq`: unlike the sloppy variant, it refuses a list with an
/// element that is not a pair.
fn strict_assq(key: Value, alist: Value) -> R<Option<Value>> {
    let mut s = alist;
    while let Some(cell) = s.as_pair() {
        let Some(entry) = cell.car().as_pair() else { return error::wrong_type_expecting("assq", 2, "association list", alist) };
        if entry.car() == key {
            return Ok(Some(cell.car()));
        }
        s = cell.cdr();
    }
    if !s.is_nil() {
        return error::wrong_type_expecting("assq", 2, "association list", alist);
    }
    Ok(None)
}

/// `Break_alignment_interface::break_align_order`: the order of the
/// break-align symbols for the break status of `me`, or `#f`.
pub fn break_align_order(me: Item) -> R<Value> {
    let order_vec = me.get_property(sym!("break-align-orders"))?;
    let Some(orders) = order_vec.get::<Vector>() else { return Ok(Value::FALSE) };
    if orders.len() < 3 {
        return Ok(Value::FALSE);
    }

    Ok(orders.get((me.break_status_dir().0 + 1) as usize))
}

/// `Break_alignment_interface::ordered_elements`: the elements in the
/// order of `break-align-orders`.  The `elements` themselves cannot be
/// reordered, since callers are iterating over them.
pub fn ordered_elements(me: Item) -> R<Vec<&'static Grob>> {
    let elts = extract_grob_set(Some(me.grob()), sym!("elements"))?;

    let mut order = break_align_order(me)?;

    if order.is_false() {
        return Ok(elts.into_vec());
    }

    let mut writable_elts = elts;
    // Copy in the order given.  Elements whose symbol is not listed are dropped.
    let mut new_elts = Vec::new();
    while let Some(cell) = order.as_pair() {
        let sym = cell.car();

        let mut i = writable_elts.len();
        while i > 0 {
            i -= 1;
            let g = writable_elts[i];
            if sym == g.get_property(sym!("break-align-symbol"))? {
                new_elts.push(g);
                writable_elts.remove(i);
            }
        }
        order = cell.cdr();
    }

    Ok(new_elts)
}

/// `Break_alignment_interface::add_element`.
pub fn add_element(me: Item, toadd: Item) -> R<()> {
    align_interface::add_element(me.grob(), toadd.grob())
}

/// `Break_alignment_interface::find_nonempty_break_align_group`: the
/// BreakAlignGroup with the given break-align symbol, unless its extent
/// is empty, as it is when it holds only omitted items.
pub fn find_nonempty_break_align_group(me: Item, break_align_sym: Value) -> R<Option<&'static Grob>> {
    let property_sym = sym!("break-align-symbol");
    let elts = extract_grob_set(Some(me.grob()), sym!("elements"))?;
    for group in elts {
        if group.get_property(property_sym)? == break_align_sym {
            return Ok(if !group.extent(Some(group), Axis::X)?.is_empty() { Some(group) } else { None });
        }
    }
    Ok(None)
}

/// `Break_alignment_interface::find_nonempty_break_align_group`, the Scheme callback `ly:break-alignment-interface::find-nonempty-break-align-group`.
pub fn find_nonempty_break_align_group_callback(grob: Value, break_align_sym: Value) -> R {
    let Some(me) = Item::unsmob(grob) else { return type_error("find_nonempty_break_align_group", 1, grob, "Item") };
    let result = find_nonempty_break_align_group(me, break_align_sym)?;
    Ok(result.map_or(Value::FALSE, Grob::self_scm))
}

/// `Break_alignment_interface::calc_positioning_done`, the Scheme callback
/// `ly:break-alignment-interface::calc-positioning-done`: spaces the
/// breakable items of one column according to their `space-alist`s.
pub fn calc_positioning_done(smob: Value) -> R {
    // Upstream uses the item unchecked.
    let Some(me) = Item::unsmob(smob) else { return type_error("calc_positioning_done", 1, smob, "Item") };

    me.set_property(sym!("positioning-done"), Value::TRUE)?;

    let elems = ordered_elements(me)?;

    let mut extents = Vec::with_capacity(elems.len());
    for g in &elems {
        extents.push(g.extent(Some(g), Axis::X)?);
    }

    let mut idx = 0;
    while idx < extents.len() && extents[idx].is_empty() {
        idx += 1;
    }

    let mut offsets = vec![0.0; elems.len()];

    let mut extra_right_space = 0.0;
    let mut edge_idx = VPOS;
    while idx < elems.len() {
        let mut next_idx = idx + 1;
        while next_idx < elems.len() && extents[next_idx].is_empty() {
            next_idx += 1;
        }

        let l = elems[idx];
        let r = if next_idx < elems.len() { Some(elems[next_idx]) } else { None };

        let mut alist = Value::NIL;

        // Find the first grob with a space-alist entry.
        let elts = extract_grob_set(Some(l), sym!("elements"))?;

        for elt in elts.iter().rev() {
            if edge_idx == VPOS && elt.get_property(sym!("break-align-symbol"))? == sym!("left-edge") {
                edge_idx = idx;
            }

            let l = elt.get_property(sym!("space-alist"))?;
            if l.is_pair() {
                alist = l;
                break;
            }
        }

        let mut rsym = if r.is_some() { Value::NIL } else { sym!("right-edge") };

        // The symbol used to be found through the cause, which gets icky
        // when that grob has been killed.
        if let Some(r) = r {
            let elts = extract_grob_set(Some(r), sym!("elements"))?;
            let mut i = elts.len();
            while !rsym.is_symbol() && i > 0 {
                i -= 1;
                rsym = elts[i].get_property(sym!("break-align-symbol"))?;
            }
        }

        if rsym == sym!("left-edge") {
            edge_idx = next_idx;
        }

        let mut entry = None;
        if rsym.is_symbol() {
            entry = strict_assq(rsym, alist)?;
        }

        if entry.is_none() {
            let sym_string = rsym.symbol_name().unwrap_or("");

            let mut orig_string = String::new();
            if Grob::unsmob(l.get_property(sym!("cause"))?).is_some()
                && let Some(cause) = Grob::unsmob(l.get_property(sym!("cause"))?)
            {
                orig_string = cause.name();
            }

            warn::programming_error(&format!("No spacing entry from {orig_string} to `{sym_string}'"), "");
        }

        let mut distance = 1.0;
        let mut type_ = sym!("extra-space");

        if let Some(entry) = entry {
            let entry = entry.cdr()?;

            distance = to_double(entry.cdr()?)?;
            type_ = entry.car()?;
        }

        if r.is_some() {
            if type_ == sym!("extra-space") {
                offsets[next_idx] = extents[idx].at(RIGHT) + distance - extents[next_idx].at(LEFT);
            }
            // Upstream: "should probably junk minimum-space".
            else if type_ == sym!("minimum-space") {
                offsets[next_idx] = max(extents[idx].at(RIGHT), distance);
            }
        } else {
            extra_right_space = distance;
            if idx + 1 < offsets.len() {
                offsets[idx + 1] = extents[idx].at(RIGHT) + distance;
            }
        }

        idx = next_idx;
    }

    let mut here = 0.0;
    let mut total_extent = Interval::EMPTY;

    let mut alignment_off = 0.0;
    for (i, offset) in offsets.iter().enumerate() {
        here += offset;
        if i == edge_idx {
            alignment_off = -here;
        }
        total_extent.unite(extents[i] + here);
    }

    if total_extent.is_empty() {
        return Ok(Value::TRUE);
    }

    if me.break_status_dir() == LEFT {
        alignment_off = -total_extent.at(RIGHT) - extra_right_space;
    } else if edge_idx == VPOS {
        alignment_off = -total_extent.at(LEFT);
    }

    here = alignment_off;
    for (i, offset) in offsets.iter().enumerate() {
        here += offset;
        elems[i].translate_axis(here, Axis::X);
    }

    Ok(Value::TRUE)
}

/// `Break_alignable_interface::find_parent`, the Scheme callback `ly:break-alignable-interface::find-parent`.
pub fn find_parent_callback(grob: Value) -> R {
    let me = assert_smob::<Grob>("find_parent", 1, grob, "Grob")?;
    let alignment_parent = find_parent(me)?;
    Ok(alignment_parent.map_or(Value::FALSE, |p| p.self_scm()))
}

/// `Break_alignable_interface::find_parent`: the break-aligned grob that
/// `me` is aligned on: the first one named in `break-align-symbols` that
/// is visible and not empty, else the first one named that exists.
pub fn find_parent(me: &'static Grob) -> R<Option<Item>> {
    let alignment = me.get_x_parent().and_then(Grob::as_item);
    let Some(alignment) = alignment else { return Ok(None) };
    if !has_interface(Some(alignment.grob()), sym!("break-alignment-interface")) {
        return Ok(None);
    }

    let elements = ordered_elements(alignment)?;
    if elements.is_empty() {
        return Ok(None);
    }

    let mut break_aligned_grob = None;
    let symbol_list = me.get_property(sym!("break-align-symbols"))?;
    for sym in symbol_list.iter() {
        for g in &elements {
            if sym == g.get_property(sym!("break-align-symbol"))? {
                // Someone would have to do something unusual in Scheme to
                // get a spanner here.
                if let Some(it) = g.as_item() {
                    if it.break_visible()? && !it.extent(Some(it.grob()), Axis::X)?.is_empty() {
                        return Ok(Some(it));
                    } else if break_aligned_grob.is_none() {
                        break_aligned_grob = Some(it);
                    }
                }
            }
        }
    }

    Ok(break_aligned_grob)
}

/// `Break_alignable_interface::self_align_callback`, the Scheme callback `ly:break-alignable-interface::self-align-callback`.
pub fn self_align_callback(grob: Value) -> R {
    let me = assert_smob::<Grob>("self_align_callback", 1, grob, "Grob")?;
    let Some(alignment_parent) = find_parent(me)? else { return Ok(Value::fixnum(0)) };

    let common = me.common_refpoint(Some(alignment_parent.grob()), Axis::X);
    let anchor = alignment_parent.get_property_real(sym!("break-align-anchor"), 0.0)?;

    // C++ leaves the order of the two coordinate computations open.
    let parent_x = alignment_parent.relative_coordinate(common, Axis::X)?;
    let my_x = me.relative_coordinate(common, Axis::X)?;
    Ok(Value::real(parent_x - my_x + anchor))
}

/// `Break_aligned_interface::calc_average_anchor`, the Scheme callback `ly:break-aligned-interface::calc-average-anchor`.
pub fn calc_average_anchor_callback(grob: Value) -> R {
    let me = assert_smob::<Grob>("calc_average_anchor", 1, grob, "Grob")?;
    Ok(Value::real(calc_average_anchor(me)?))
}

/// `Break_aligned_interface::calc_average_anchor`: an anchor for a group
/// from the anchors of its members.
pub fn calc_average_anchor(me: &'static Grob) -> R<f64> {
    // The range of anchor points requested by group members.
    let mut absolute_range = Interval::EMPTY;

    // The same, normalized to the extent of each member: -1 at left, 1 at
    // right.  Zero-width elements are ignored.
    let mut normalized_range = Interval::EMPTY;

    let elts = extract_grob_set(Some(me), sym!("elements"))?;
    for g in elts {
        let anchor = g.get_property_real(sym!("break-align-anchor"), f64::NAN)?;
        if !anchor.is_nan() {
            absolute_range.add_point(anchor);

            let extent = g.extent(Some(g), Axis::X)?;
            let normalized_anchor = extent.inverse_linear_combination(anchor);
            if normalized_anchor.is_finite() {
                normalized_range.add_point(normalized_anchor);
            }
        }
    }

    if !normalized_range.is_empty() {
        // Map the average normalized anchor point back to the extent of
        // the group, so that unanimous agreement (after normalization) on
        // LEFT, CENTER, RIGHT or any other value gives that value.
        let extent = me.extent(Some(me), Axis::X)?;
        let anchor = extent.linear_combination(normalized_range.center());

        // Without unanimous agreement the computed point may lie outside
        // the range of anchor points of the members, making everyone
        // unhappy; so it is clamped.
        Ok(absolute_range.clamp(anchor))
    } else if !absolute_range.is_empty() {
        Ok(absolute_range.center())
    } else {
        Ok(0.0)
    }
}

/// `Break_aligned_interface::calc_joint_anchor_alignment`, the Scheme callback `ly:break-aligned-interface::calc-joint-anchor-alignment`.
pub fn calc_joint_anchor_alignment_callback(grob: Value) -> R {
    let me = assert_smob::<Grob>("calc_joint_anchor_alignment", 1, grob, "Grob")?;
    Ok(calc_joint_anchor_alignment(me)?.to_value())
}

/// `Break_aligned_interface::calc_joint_anchor_alignment`: the direction
/// all elements with a non-zero alignment agree on, else the centre.
pub fn calc_joint_anchor_alignment(me: &'static Grob) -> R<Direction> {
    let mut direction = CENTER;

    let elts = extract_grob_set(Some(me), sym!("elements"))?;
    for elt in elts {
        let s = elt.get_property(sym!("break-align-anchor-alignment"))?;
        let alignment = to_real(s, 0.0);
        if alignment < 0.0 {
            if direction > CENTER {
                return Ok(CENTER);
            }
            direction = LEFT;
        } else if alignment > 0.0 {
            if direction < CENTER {
                return Ok(CENTER);
            }
            direction = RIGHT;
        }
    }

    Ok(direction)
}

/// `Break_aligned_interface::calc_extent_aligned_anchor`, the Scheme callback `ly:break-aligned-interface::calc-extent-aligned-anchor`.
pub fn calc_extent_aligned_anchor(smob: Value) -> R {
    let me = assert_smob::<Grob>("calc_extent_aligned_anchor", 1, smob, "Grob")?;
    let alignment = me.get_property_real(sym!("break-align-anchor-alignment"), 0.0)?;
    let iv = me.extent(Some(me), Axis::X)?;

    // Avoid NaN.
    if iv.at(LEFT).is_infinite() && iv.at(RIGHT).is_infinite() {
        return Ok(Value::real(0.0));
    }

    Ok(Value::real(iv.linear_combination(alignment)))
}

/// `Break_aligned_interface::calc_break_visibility`, the Scheme callback
/// `ly:break-aligned-interface::calc-break-visibility`: a BreakAlignGroup
/// is visible where one of its elements is.
pub fn calc_break_visibility(smob: Value) -> R {
    let me = assert_smob::<Grob>("calc_break_visibility", 1, smob, "Grob")?;
    let mut ret = [Value::NIL; 3];
    let elts = extract_grob_set(Some(me), sym!("elements"))?;
    for (dir, slot) in ret.iter_mut().enumerate() {
        let mut visible = false;
        for elt in &elts {
            let vis = elt.get_property(sym!("break-visibility"))?;
            if let Some(vector) = vis.get::<Vector>() {
                if dir >= vector.len() {
                    return error::out_of_range("vector-ref", 2, Value::int(dir as i64));
                }
                if to_bool(vector.get(dir)) {
                    visible = true;
                }
            }
        }
        *slot = Value::bool(visible);
    }
    Ok(Value::vector(ret.to_vec()))
}

pub(crate) fn init() {
    prim!("ly:break-alignment-interface::calc-positioning-done", 1, 0, false, |a| calc_positioning_done(a[0]));
    prim!("ly:break-alignment-interface::find-nonempty-break-align-group", 2, 0, false, |a| find_nonempty_break_align_group_callback(
        a[0], a[1]
    ));
    prim!("ly:break-aligned-interface::calc-average-anchor", 1, 0, false, |a| calc_average_anchor_callback(a[0]));
    prim!("ly:break-aligned-interface::calc-extent-aligned-anchor", 1, 0, false, |a| calc_extent_aligned_anchor(a[0]));
    prim!("ly:break-aligned-interface::calc-break-visibility", 1, 0, false, |a| calc_break_visibility(a[0]));
    prim!("ly:break-aligned-interface::calc-joint-anchor-alignment", 1, 0, false, |a| calc_joint_anchor_alignment_callback(a[0]));
    prim!("ly:break-alignable-interface::find-parent", 1, 0, false, |a| find_parent_callback(a[0]));
    prim!("ly:break-alignable-interface::self-align-callback", 1, 0, false, |a| self_align_callback(a[0]));
}
