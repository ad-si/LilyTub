//! Port of lily/rhythmic-head.cc (lily/include/rhythmic-head.hh): note
//! heads and rests.

use lilytub_scheme::{R, Value, number, sym};

use crate::layout::prelude::*;
use crate::layout::staff_symbol_referencer::{scm_to_int, to_int_or};

/// `Rhythmic_head::get_dots`: `static Item *get_dots (Grob *)`
pub fn get_dots(me: &'static Grob) -> R<Option<Item>> {
    Ok(Item::unsmob(me.get_object(sym!("dot"))?))
}

/// `Rhythmic_head::get_stem`: `static Item *get_stem (Grob *)`
pub fn get_stem(me: &'static Grob) -> R<Option<Item>> {
    Ok(Item::unsmob(me.get_object(sym!("stem"))?))
}

/// `Rhythmic_head::dot_count`: `static int dot_count (Grob *)`
pub fn dot_count(me: &'static Grob) -> R<i32> {
    // Upstream reads the `dot` object twice.
    if get_dots(me)?.is_none() {
        return Ok(0);
    }
    match get_dots(me)? {
        Some(dots) => Ok(to_int_or(dots.get_property(sym!("dot-count"))?, 0)),
        None => Ok(0),
    }
}

/// `Rhythmic_head::set_dots`: `static void set_dots (Grob *, Item *)`
pub fn set_dots(me: &'static Grob, dot: Item) -> R<()> {
    me.set_object(sym!("dot"), dot.self_scm());
    Ok(())
}

/// `Rhythmic_head::duration_log`: `static int duration_log (Grob *)`
pub fn duration_log(me: &'static Grob) -> R<i32> {
    let s = me.get_property(sym!("duration-log"))?;
    if number::is_number(s) { scm_to_int(s) } else { Ok(0) }
}

/// `Rhythmic_head::after_line_breaking`: declared in the header as a
/// Scheme callback, but upstream defines it nowhere.
pub fn after_line_breaking(arg1: Value) -> R {
    let _ = arg1;
    unported("Rhythmic_head::after_line_breaking")
}

pub(crate) fn init() {}
