//! Port of lily/note-column.cc and lily/note-column-scheme.cc
//! (lily/include/note-column.hh): stem and note heads combined.

use lilytub_scheme::{R, Value, number, prim, sym};

use crate::grob::{extract_grob_set, has_interface};
use crate::layout::directional_element_interface::get_strict_grob_direction;
use crate::layout::prelude::*;
use crate::layout::staff_symbol_referencer::scm_to_int;
use crate::layout::{axis_group_interface, staff_symbol_referencer, stem};

/// `Note_column::has_rests`: `static bool has_rests (Grob *me)`
pub fn has_rests(me: &'static Grob) -> R<bool> {
    Ok(Grob::unsmob(me.get_object(sym!("rest"))?).is_some())
}

/// `Note_column::shift_less`: `static bool shift_less (Grob *const &, Grob *const &)`
pub fn shift_less(p1: &'static Grob, p2: &'static Grob) -> R<bool> {
    let s1 = p1.get_property(sym!("horizontal-shift"))?;
    let s2 = p2.get_property(sym!("horizontal-shift"))?;

    let h1 = if number::is_number(s1) { scm_to_int(s1)? } else { 0 };
    let h2 = if number::is_number(s2) { scm_to_int(s2)? } else { 0 };
    Ok(h1 < h2)
}

/// `Note_column::get_stem`: `static Item *get_stem (Grob *)`
pub fn get_stem(me: &'static Grob) -> R<Option<Item>> {
    Ok(Item::unsmob(me.get_object(sym!("stem"))?))
}

/// `Note_column::get_flag`: `static Item *get_flag (Grob *)`
pub fn get_flag(me: &'static Grob) -> R<Option<Item>> {
    if let Some(stem) = get_stem(me)? {
        return Ok(Item::unsmob(stem.get_object(sym!("flag"))?));
    }
    Ok(None)
}

/// `Note_column::head_positions_interval`: `static Slice head_positions_interval (Grob *me)`
pub fn head_positions_interval(me: &'static Grob) -> R<Slice> {
    let mut iv = Slice::empty();

    let heads = extract_grob_set(Some(me), sym!("note-heads"))?;
    for se in heads {
        let j = staff_symbol_referencer::get_rounded_position(se)?;
        iv.unite(Slice::new(j, j));
    }
    Ok(iv)
}

/// `Note_column::dir`: `static Direction dir (Grob *me)`
pub fn dir(me: &'static Grob) -> R<Direction> {
    let stem = Grob::unsmob(me.get_object(sym!("stem"))?);
    if let Some(stem) = stem
        && has_interface(Some(stem), sym!("stem-interface"))
    {
        return get_strict_grob_direction(stem);
    }

    let heads = extract_grob_set(Some(me), sym!("note-heads"))?;
    if !heads.is_empty() {
        let iv = head_positions_interval(me)?;
        // `Interval_t<int>::center`.
        let center = (iv.at(LEFT) + iv.at(RIGHT)) / 2;
        return Ok(Direction(center.signum()));
    }

    if has_interface(Some(me), sym!("note-column-interface")) {
        warn::programming_error("Note_column without heads and stem", "");
    } else {
        warn::programming_error("dir() given grob without Note_column interface", "");
    }
    Ok(CENTER)
}

/// `Note_column::set_stem`: `static void set_stem (Grob *me, Grob *)`
pub fn set_stem(me: &'static Grob, stem: &'static Grob) -> R<()> {
    me.set_object(sym!("stem"), stem.self_scm());
    axis_group_interface::add_element(me, stem)
}

/// `Note_column::get_rest`: `static Grob *get_rest (Grob *me)`
pub fn get_rest(me: &'static Grob) -> R<Option<&'static Grob>> {
    Ok(Grob::unsmob(me.get_object(sym!("rest"))?))
}

/// `Note_column::add_head`: `static void add_head (Grob *me, Grob *)`
pub fn add_head(me: &'static Grob, h: &'static Grob) -> R<()> {
    let mut both = false;
    if has_interface(Some(h), sym!("rest-interface")) {
        let heads = extract_grob_set(Some(me), sym!("note-heads"))?;
        if !heads.is_empty() {
            both = true;
        } else {
            me.set_object(sym!("rest"), h.self_scm());
        }
    } else if has_interface(Some(h), sym!("note-head-interface")) {
        if Grob::unsmob(me.get_object(sym!("rest"))?).is_some() {
            both = true;
        }
        pointer_group_interface::add_grob(me, sym!("note-heads"), h)?;
    }

    if both {
        me.warning("cannot have note heads and rests together on a stem");
    } else {
        axis_group_interface::add_element(me, h)?;
    }
    Ok(())
}

/// `Note_column::first_head`: `static Grob *first_head (Grob *me)`
pub fn first_head(me: &'static Grob) -> R<Option<&'static Grob>> {
    match get_stem(me)? {
        Some(st) => stem::first_head(st.grob()),
        None => Ok(None),
    }
}

/// `Note_column::extremal_heads`: `static Drul_array<Grob *> extremal_heads (Grob *me)`
pub fn extremal_heads(me: &'static Grob) -> R<Drul<Option<&'static Grob>>> {
    // This looks weird because it is weird: the stem code reads the
    // `note-heads` of whatever grob it is given.
    stem::extremal_heads(me)
}

/// `Note_column::support_head`: `static Grob *support_head (Grob *me)`
pub fn support_head(me: &'static Grob) -> R<Option<&'static Grob>> {
    match get_stem(me)? {
        Some(st) => stem::support_head(st.grob()),
        None => Ok(None),
    }
}

/// `Note_column::calc_main_extent`, the Scheme callback `ly:note-column::calc-main-extent`.
///
/// The extent of the note heads in the "main column" (i.e. excluding any
/// suspended note heads), or the extent of the rest (if there are no
/// heads).
pub fn calc_main_extent(smob: Value) -> R {
    // Upstream does not check the argument.
    let me = assert_smob::<Grob>("calc_main_extent", 1, smob, "Grob")?;
    let mut main_head = None;
    if get_stem(me)?.is_some() {
        main_head = first_head(me)?;
    } else {
        // No stems, hence no suspended note heads.
        let heads = extract_grob_set(Some(me), sym!("note-heads"))?;
        if let Some(&head) = heads.first() {
            main_head = Some(head);
        }
    }
    let main_item = match main_head {
        Some(head) => Some(head),
        None => Grob::unsmob(me.get_object(sym!("rest"))?),
    };
    let extent = match main_item {
        Some(item) => item.extent(Some(me), Axis::X)?,
        None => Interval::new(0.0, 0.0),
    };
    Ok(extent.to_value())
}

/// `Note_column::accidentals`: `static Grob *accidentals (Grob *me)`
///
/// The first AccidentalPlacement grob found in a note head.
pub fn accidentals(me: &'static Grob) -> R<Option<&'static Grob>> {
    let heads = extract_grob_set(Some(me), sym!("note-heads"))?;
    let mut acc = None;
    for h in heads {
        acc = Grob::unsmob(h.get_object(sym!("accidental-grob"))?);
        if acc.is_some() {
            break;
        }
    }

    let Some(acc) = acc else { return Ok(None) };

    if let Some(parent) = acc.get_x_parent()
        && has_interface(Some(parent), sym!("accidental-placement-interface"))
    {
        return Ok(Some(parent));
    }

    // Compatibility.
    Ok(Some(acc))
}

/// `Note_column::dot_column`: `static Grob *dot_column (Grob *me)`
pub fn dot_column(me: &'static Grob) -> R<Option<&'static Grob>> {
    let heads = extract_grob_set(Some(me), sym!("note-heads"))?;
    for head in heads {
        if let Some(dots) = Grob::unsmob(head.get_object(sym!("dot"))?) {
            return Ok(dots.get_x_parent());
        }
    }

    Ok(None)
}

/// `Note_column::cross_staff_extent`: `static Interval cross_staff_extent (Grob *me, Grob *refp)`
///
/// If a note column contains a cross-staff stem, its Y extent does not
/// consider the extent of the stem.  This function includes it, for
/// callers that are safe from cross-staff issues.
pub fn cross_staff_extent(me: &'static Grob, refp: &'static Grob) -> R<Interval> {
    let mut iv = me.extent(Some(refp), Axis::Y)?;
    if let Some(s) = get_stem(me)? {
        iv.unite(s.extent(Some(refp), Axis::Y)?);
    }

    Ok(iv)
}

pub(crate) fn init() {
    prim!("ly:note-column::calc-main-extent", 1, 0, false, |a| calc_main_extent(a[0]));

    // lily/note-column-scheme.cc
    prim!("ly:note-column-accidentals", 1, 0, false, |a| {
        let grob = assert_smob::<Grob>("ly_note_column_accidentals", 1, a[0], "Grob")?;
        Ok(accidentals(grob)?.map_or(Value::NIL, Grob::self_scm))
    });
    prim!("ly:note-column-dot-column", 1, 0, false, |a| {
        let grob = assert_smob::<Grob>("ly_note_column_dot_column", 1, a[0], "Grob")?;
        Ok(dot_column(grob)?.map_or(Value::NIL, Grob::self_scm))
    });
}
