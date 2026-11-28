//! Context dependent stem directions (lily/melody-spanner.cc,
//! lily/include/melody-spanner.hh).

use lilypot_scheme::{R, Value, error, prim, sym};

use crate::grob::{VPOS, core_proc, extract_grob_set};
use crate::layout::prelude::*;

/// `Melody_spanner::add_stem`: `static void add_stem (Grob *, Grob *)`
pub fn add_stem(me: &'static Grob, stem: &'static Grob) -> R<()> {
    pointer_group_interface::add_grob(me, sym!("stems"), stem)?;
    stem.set_object(sym!("melody-spanner"), me.self_scm());
    stem.set_property(sym!("neutral-direction"), core_proc!("ly:melody-spanner::calc-neutral-stem-direction"))
}

/// `Melody_spanner::calc_neutral_stem_direction`, the Scheme callback
/// `ly:melody-spanner::calc-neutral-stem-direction`: interpolates the
/// directions of neutral stems from their neighbours.
pub fn calc_neutral_stem_direction(smob: Value) -> R {
    let stem = assert_smob::<Grob>("calc_neutral_stem_direction", 1, smob, "Grob")?;
    let me = match Grob::unsmob(stem.get_object(sym!("melody-spanner"))?) {
        Some(me) if me.is_live() => me,
        _ => return Ok(DOWN.to_value()),
    };

    let stems = extract_grob_set(Some(me), sym!("stems"))?;

    let mut dirs = Vec::with_capacity(stems.len());
    for s in &stems {
        dirs.push(Direction::from_value(s.get_property(sym!("default-direction"))?));
    }

    // Deviation: without stems upstream's loop below never ends.
    if dirs.is_empty() {
        return error::misc("Melody_spanner::calc_neutral_stem_direction", "melody spanner without stems", &[]);
    }

    let mut last_nonneutral = VPOS;
    let mut next_nonneutral = 0;
    while next_nonneutral != VPOS && next_nonneutral < dirs.len() && dirs[next_nonneutral] == CENTER {
        next_nonneutral += 1;
    }

    let mut retval = Value::NIL;
    while last_nonneutral == VPOS || last_nonneutral + 1 < dirs.len() {
        let mut d1 = CENTER;
        let mut d2 = CENTER;
        if last_nonneutral != VPOS {
            d1 = dirs[last_nonneutral];
        }
        if next_nonneutral < dirs.len() {
            d2 = dirs[next_nonneutral];
        }

        let total = if (d1 != CENTER && d1 == d2) || (d1 != CENTER && d2 == CENTER) {
            d1
        } else if d2 != CENTER && d1 == CENTER {
            d2
        } else {
            Direction::from_value(me.get_property(sym!("neutral-direction"))?)
        };

        // `VPOS + 1` wraps around to 0.
        for s in stems.iter().take(next_nonneutral).skip(last_nonneutral.wrapping_add(1)) {
            if *s == stem {
                retval = total.to_value();
            } else {
                s.set_property(sym!("neutral-direction"), total.to_value())?;
            }
        }

        last_nonneutral = next_nonneutral;
        while last_nonneutral < dirs.len() && dirs[last_nonneutral] != CENTER {
            last_nonneutral += 1;
        }
        next_nonneutral = last_nonneutral;
        last_nonneutral = last_nonneutral.wrapping_sub(1);

        while next_nonneutral < dirs.len() && dirs[next_nonneutral] == CENTER {
            next_nonneutral += 1;
        }
    }

    Ok(retval)
}

pub(crate) fn init() {
    prim!("ly:melody-spanner::calc-neutral-stem-direction", 1, 0, false, |a| calc_neutral_stem_direction(a[0]));
}
