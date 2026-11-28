//! What NoteSpacing and StaffSpacing grobs share: the items on their left
//! and right, and the skylines of these (lily/spacing-interface.cc,
//! lily/include/spacing-interface.hh).

use lilypot_scheme::{R, Value, error, sym};

use crate::grob::{common_refpoint_of_array, extract_grob_set, has_interface, ly_scm2link_array};
use crate::layout::prelude::*;
use crate::layout::separation_item;

/// The error for a situation in which upstream dereferences a null pointer
/// (and crashes): `function` is the upstream function, `what` describes
/// the object that is missing.
pub(crate) fn null_dereference<T>(function: &str, what: &str) -> R<T> {
    error::misc(function, "~a: GNU LilyPond dereferences a null pointer for ~a", &[Value::str(function), Value::str(what)])
}

/// `Spacing_interface::skylines`: the right-pointing skyline of the left
/// items and the left-pointing skyline of the right items, the former
/// under `LEFT`.
pub fn skylines(me: &'static Grob, right_col: &'static Grob) -> R<Drul<Skyline>> {
    const FUNCTION: &str = "Spacing_interface::skylines";
    // A NoteSpacing or StaffSpacing does not copy its left-items when it
    // is cloned, so the separation items are found through the original
    // spacing grob; from them we get back to the broken pieces.
    let orig = me.original().unwrap_or(me);
    let Some(me_item) = me.as_item() else { return null_dereference(FUNCTION, "a spacing grob that is not an item") };
    let Some(right_item) = right_col.as_item() else { return null_dereference(FUNCTION, "a right column that is not an item") };
    let break_dirs = Drul::new(me_item.break_status_dir(), right_item.break_status_dir());
    let mut skylines = Drul::new(Skyline::new(RIGHT), Skyline::new(LEFT));
    // C++ leaves the order of these two property reads open.
    let left_items = ly_scm2link_array(orig.get_object(sym!("left-items"))?);
    let right_items = ly_scm2link_array(orig.get_object(sym!("right-items"))?);
    let items = Drul::new(left_items, right_items);

    let system = me.get_system()?;
    let left_col = me_item.get_column().map(PaperColumn::grob);

    let columns = Drul::new(left_col, Some(right_col));

    for d in [LEFT, RIGHT] {
        for &item in &items[d] {
            let mut g = item.as_item();
            if let Some(it) = g
                && let Some(piece) = it.find_prebroken_piece(break_dirs[d])
            {
                g = Some(piece);
            }

            let Some(g) = g else { continue };
            if has_interface(Some(g.grob()), sym!("separation-item-interface")) && g.get_column().map(PaperColumn::grob) == columns[d] {
                let skyp_scm = g.get_property(sym!("horizontal-skylines"))?;
                if !SkylinePair::is_scm(skyp_scm) {
                    warn::programming_error("separation item has no skyline", "");
                }
                let skyp = SkylinePair::from_value(skyp_scm)?;

                let elts = extract_grob_set(Some(g.grob()), sym!("elements"))?;
                let Some(ycommon) = common_refpoint_of_array(&elts, Some(g.grob()), Axis::Y) else {
                    return null_dereference(FUNCTION, "elements of a separation item without a common Y parent");
                };
                let shift = ycommon.pure_relative_y_coordinate(system.map(|s| s.grob()), 0, i32::MAX as usize)?;

                skylines[d].shift(-shift);

                skylines[d].merge(&skyp[-d]);

                // Upstream passes the item as it is listed, not its
                // broken piece.
                if d == RIGHT && !items[LEFT].is_empty() {
                    skylines[d].merge(&separation_item::conditional_skyline(item, items[LEFT][0])?);
                }

                skylines[d].shift(shift);
            }
        }
    }

    Ok(skylines)
}

/// `Spacing_interface::minimum_distance`.
pub fn minimum_distance(me: &'static Grob, right: &'static Grob) -> R<f64> {
    let skylines = skylines(me, right)?;

    Ok(crate::spring::max(0.0, skylines[LEFT].distance(&skylines[RIGHT], 0.0)))
}

/// `Spacing_interface::right_column`: the left-most column of the right items.
pub fn right_column(me: &'static Grob) -> R<Option<PaperColumn>> {
    if !me.is_live() {
        return Ok(None);
    }

    let mut mincol = None;
    if let Some(a) = GrobArray::unsmob(me.get_object(sym!("right-items"))?) {
        let mut min_rank = i32::MAX as usize;
        for i in 0..a.size() {
            if let Some(ri) = a.grob(i).as_item()
                && let Some(col) = ri.get_column()
            {
                let rank = col.get_rank();
                if rank < min_rank {
                    min_rank = rank;
                    mincol = Some(col);
                }
            }
        }
    }

    Ok(mincol)
}

/// `Spacing_interface::left_column`.
pub fn left_column(me_as_grob: &'static Grob) -> R<Option<PaperColumn>> {
    match me_as_grob.as_item() {
        Some(me) if me.is_live() => Ok(me.get_column()),
        _ => Ok(None),
    }
}

fn get_note_columns(elts: &[&'static Grob]) -> R<Vec<Item>> {
    let mut ret = Vec::new();

    for &elt in elts {
        if has_interface(Some(elt), sym!("note-column-interface")) {
            // Upstream stores the null pointer and fails where it is used.
            let Some(item) = elt.as_item() else {
                return null_dereference("Spacing_interface::get_note_columns", "a note column that is not an item");
            };
            ret.push(item);
        } else if has_interface(Some(elt), sym!("separation-item-interface")) {
            let more_elts = extract_grob_set(Some(elt), sym!("elements"))?;
            let ncs = get_note_columns(&more_elts)?;

            ret.extend(ncs);
        }
    }

    Ok(ret)
}

/// `Spacing_interface::right_note_columns`.
pub fn right_note_columns(me: &'static Grob) -> R<Vec<Item>> {
    let elts = extract_grob_set(Some(me), sym!("right-items"))?;
    get_note_columns(&elts)
}

/// `Spacing_interface::left_note_columns`.
pub fn left_note_columns(me: &'static Grob) -> R<Vec<Item>> {
    let elts = extract_grob_set(Some(me), sym!("left-items"))?;
    get_note_columns(&elts)
}

/// `Spacing_interface::extremal_break_aligned_grob`: the break-aligned
/// grob that belongs on the `d` side of `me` and sticks out furthest in
/// direction `-d`, with its horizontal extent (upstream's `last_ext`),
/// which is empty if there is none.
pub fn extremal_break_aligned_grob(me: &'static Grob, d: Direction, break_dir: Direction) -> R<(Option<&'static Grob>, Interval)> {
    const FUNCTION: &str = "Spacing_interface::extremal_break_aligned_grob";
    let mut col: Option<PaperColumn> = None;
    let mut last_ext = Interval::EMPTY;
    let mut last_grob: Option<Item> = None;

    let elts = extract_grob_set(Some(me), if d == LEFT { sym!("left-break-aligned") } else { sym!("right-break-aligned") })?;

    for elt in elts.iter().rev() {
        let Some(mut break_item) = elt.as_item() else { return null_dereference(FUNCTION, "a break-aligned grob that is not an item") };

        if break_item.break_status_dir() != break_dir {
            match break_item.find_prebroken_piece(break_dir) {
                Some(piece) => break_item = piece,
                None => continue,
            }
        }

        if !break_item.get_property(sym!("space-alist"))?.is_pair() {
            continue;
        }

        if col.is_none() {
            let Some(first_col) = elts[0].as_item().and_then(Item::get_column) else {
                return null_dereference(FUNCTION, "a break-aligned grob that is in no column");
            };
            col = first_col.find_prebroken_piece(break_dir);
        }

        let ext = break_item.extent(col.map(PaperColumn::grob), Axis::X)?;

        if ext.is_empty() {
            continue;
        }

        if last_grob.is_none() || d.sign() * (ext.at(-d) - last_ext.at(-d)) < 0.0 {
            last_ext = ext;
            last_grob = Some(break_item);
        }
    }

    Ok((last_grob.map(Item::grob), last_ext))
}

pub(crate) fn init() {}
