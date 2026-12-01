//! Items that compute widths to generate spacing rods: note columns and
//! paper columns (lily/separation-item.cc, lily/include/separation-item.hh).
//!
//! `Separation_item::print` and `Separation_item::extremal_break_aligned_grob`
//! are declared in the header, but defined nowhere upstream.

use lilytub_scheme::{R, Value, prim, sym};

use crate::grob::{common_refpoint_of_array, extract_grob_set, has_interface};
use crate::layout::accidental_placement;
use crate::layout::prelude::*;
use crate::layout::rod::Rod;
use crate::layout::spacing_interface::null_dereference;

/// `Separation_item::add_item`.
pub fn add_item(s: &'static Grob, i: Item) -> R<()> {
    pointer_group_interface::add_grob(s, sym!("elements"), i.grob())
}

/// `Separation_item::add_conditional_item`.
pub fn add_conditional_item(me: &'static Grob, e: &'static Grob) -> R<()> {
    pointer_group_interface::add_grob(me, sym!("conditional-elements"), e)
}

/// `Separation_item::set_distance`: adds the rod that keeps the skylines
/// of `l` and `r` apart by `padding`, and returns its length (0 if none
/// is needed).
pub fn set_distance(l: Item, r: Item, padding: f64) -> R<f64> {
    // C++ leaves the order of these two property reads open.
    let left_lines = SkylinePair::from_value(l.get_property(sym!("horizontal-skylines"))?)?;
    let right_lines = SkylinePair::from_value(r.get_property(sym!("horizontal-skylines"))?)?;
    let mut right = conditional_skyline(r.grob(), l.grob())?;
    right.merge(&right_lines[LEFT]);

    let dist = padding + left_lines[RIGHT].distance(&right, 0.0);
    if dist > 0.0 {
        let mut rod = Rod::new();

        rod.item_drul = Drul::new(Some(l), Some(r));

        rod.distance = dist;
        rod.add_to_cols()?;
    }

    Ok(crate::spring::max(dist, 0.0))
}

/// `Separation_item::is_empty`.
pub fn is_empty(me: &'static Grob) -> R<bool> {
    let sky = SkylinePair::from_value(me.get_property(sym!("horizontal-skylines"))?)?;
    Ok(sky.is_empty())
}

/// `Separation_item::conditional_skyline`: the left skyline of the
/// conditional elements of `me`, given that `left` is the object on its
/// left.
pub fn conditional_skyline(me: &'static Grob, left: &'static Grob) -> R<Skyline> {
    let bs = boxes(me, Some(left))?;
    Ok(Skyline::from_boxes(&bs, Axis::Y, LEFT))
}

/// `Separation_item::calc_skylines`, the Scheme callback `ly:separation-item::calc-skylines`.
pub fn calc_skylines(smob: Value) -> R {
    // Upstream uses the item unchecked.
    let Some(me) = Item::unsmob(smob) else { return type_error("calc_skylines", 1, smob, "Item") };
    let bs = boxes(me.grob(), None)?;
    let mut sp = SkylinePair::from_boxes(&bs, Axis::Y);
    // The padding is made part of the skyline here, unlike for vertical
    // skylines, where it is only added in distance calculations.
    let vp = me.get_property_real(sym!("skyline-vertical-padding"), 0.0)?;
    sp[LEFT] = sp[LEFT].padded(vp);
    sp[RIGHT] = sp[RIGHT].padded(vp);
    Ok(sp.to_value())
}

/// `Separation_item::boxes`: the boxes of the `elements` of `me`.  With
/// `left`, those of the `conditional-elements` instead, given that `left`
/// is the object on the left: these are arpeggios and accidental
/// placements, and which accidentals are printed depends on `left`.
pub fn boxes(me: &'static Grob, left: Option<&'static Grob>) -> R<Vec<Box>> {
    const FUNCTION: &str = "Separation_item::boxes";
    let Some(item) = me.as_item() else { return null_dereference(FUNCTION, "a separation item that is not an item") };

    let very_large = i32::MAX as usize;
    let pc = item.get_column();
    let mut out = Vec::new();
    let read_only_elts = extract_grob_set(Some(me), if left.is_some() { sym!("conditional-elements") } else { sym!("elements") })?;

    let elts = match left {
        Some(left) => {
            let mut accidental_elts = Vec::new();
            // For now only arpeggios.
            let mut other_elts = Vec::new();
            for elt in read_only_elts {
                if has_interface(Some(elt), sym!("accidental-placement-interface")) {
                    accidental_elts.push(elt);
                } else {
                    other_elts.push(elt);
                }
            }
            let mut elts = accidental_placement::get_relevant_accidentals(&accidental_elts, left)?;
            elts.extend(other_elts);
            elts
        }
        None => read_only_elts.into_vec(),
    };

    let ycommon = common_refpoint_of_array(&elts, Some(me), Axis::Y);

    for elt in elts {
        let Some(il) = elt.as_item() else { return null_dereference(FUNCTION, "an element that is not an item") };
        if pc != il.get_column() {
            continue;
        }

        // Groups of grobs are left out, so that a box for each grob in
        // them goes into the skyline, not one box around all of them.
        if has_interface(Some(il.grob()), sym!("axis-group-interface")) {
            continue;
        }

        let mut y = il.pure_y_extent(ycommon, 0, very_large)?;
        let mut x = il.extent(pc.map(PaperColumn::grob), Axis::X)?;

        let extra_width = elt.get_property_interval(sym!("extra-spacing-width"), Interval::new(-0.1, 0.1))?;
        let extra_height = elt.get_property_interval(sym!("extra-spacing-height"), Interval::new(0.0, 0.0))?;

        // The conventional empty extent is (+inf.0 . -inf.0), but
        // (-inf.0 . +inf.0) is used as extra-spacing-height on items that
        // must not overlap other note columns.  Where these two uses of
        // infinity meet, the extent stays empty.
        if !x.at(LEFT).is_infinite() {
            *x.at_mut(LEFT) += extra_width.at(LEFT);
        }
        if !x.at(RIGHT).is_infinite() {
            *x.at_mut(RIGHT) += extra_width.at(RIGHT);
        }
        if !y.at(DOWN).is_infinite() {
            *y.at_mut(DOWN) += extra_height.at(DOWN);
        }
        if !y.at(UP).is_infinite() {
            *y.at_mut(UP) += extra_height.at(UP);
        }

        if !x.is_empty() && !y.is_empty() {
            out.push(Box::new(x, y));
        }
    }

    Ok(out)
}

pub(crate) fn init() {
    prim!("ly:separation-item::calc-skylines", 1, 0, false, |a| calc_skylines(a[0]));
}
