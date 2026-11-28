//! lily/directional-element-interface.cc
//! (lily/include/directional-element-interface.hh): the free functions
//! reading and writing a grob's `direction`.

use lilypot_scheme::{R, sym};

use crate::layout::prelude::*;

fn internal_get_grob_direction(me: &Grob, strict: bool) -> R<Direction> {
    let d = me.get_property(sym!("direction"))?;
    let dir = Direction::from_value(d);
    if strict && dir == CENTER {
        me.warning(&format!("direction of grob {} must be UP or DOWN; using UP", me.name()));
        set_grob_direction(me, UP)?;
        return Ok(UP);
    }
    Ok(dir)
}

/// `get_grob_direction`: CENTER if the grob has no direction.
pub fn get_grob_direction(me: &Grob) -> R<Direction> {
    internal_get_grob_direction(me, false)
}

/// `get_strict_grob_direction`: for callers that cannot continue with
/// CENTER; warns and makes the grob point UP instead.
pub fn get_strict_grob_direction(me: &Grob) -> R<Direction> {
    internal_get_grob_direction(me, true)
}

/// `set_grob_direction`.
pub fn set_grob_direction(me: &Grob, d: Direction) -> R<()> {
    me.set_property(sym!("direction"), d.to_value())
}
