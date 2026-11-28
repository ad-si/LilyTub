//! Columns as participants in the spacing problem: the rods and springs
//! attached to them (lily/spaceable-grob.cc, lily/include/spaceable-grob.hh).

use lilypot_scheme::{R, Value, apply, sym};

use crate::grob::core_proc;
use crate::layout::prelude::*;

/// `Spaceable_grob::get_minimum_distances`: an alist from columns to the
/// right of `me` to distances.
pub fn get_minimum_distances(me: &'static Grob) -> R<Value> {
    me.get_object(sym!("minimum-distances"))
}

/// `Spaceable_grob::add_rod`: keeps `p` at least `d` to the right of `me`.
pub fn add_rod(me: PaperColumn, p: PaperColumn, d: f64) -> R<()> {
    if d < 0.0 {
        return Ok(());
    }

    if d.is_infinite() {
        warn::programming_error("infinite rod", "");
    }

    let mut mins = get_minimum_distances(me.grob())?;
    let newdist = Value::real(d);
    let mut s = mins;
    while let Some(cell) = s.as_pair() {
        let dist = cell.car();
        if dist.car()? == p.self_scm() {
            let larger = apply(core_proc!("max"), &[dist.cdr()?, newdist])?;
            if let Some(entry) = dist.as_pair() {
                entry.set_cdr(larger);
            }
            return Ok(());
        }
        s = cell.cdr();
    }

    if p.get_rank() < me.get_rank() {
        warn::programming_error("Adding reverse rod", "");
    }

    mins = Value::cons(Value::cons(p.self_scm(), newdist), mins);
    me.set_object(sym!("minimum-distances"), mins);
    Ok(())
}

/// `Spaceable_grob::add_spring`: the spring from `me` to `other`.
pub fn add_spring(me: &'static Grob, other: &'static Grob, sp: Spring) -> R<()> {
    let mut ideal = me.get_object(sym!("ideal-distances"))?;

    ideal = Value::cons(Value::cons(sp.to_value(), other.self_scm()), ideal);
    me.set_object(sym!("ideal-distances"), ideal);
    Ok(())
}

/// `Spaceable_grob::get_spring`: the spring from `this_col` to `next_col`.
pub fn get_spring(this_col: PaperColumn, next_col: &'static Grob) -> R<Spring> {
    let mut s = this_col.get_object(sym!("ideal-distances"))?;
    while let Some(cell) = s.as_pair() {
        if let Some(entry) = cell.car().as_pair()
            && Grob::unsmob(entry.cdr()) == Some(next_col)
            && let Some(spring) = Spring::from_value(entry.car())
        {
            return Ok(spring);
        }
        s = cell.cdr();
    }

    warn::programming_error(&format!("No spring between column {} and next one", this_col.get_rank()), "");
    Ok(Spring::default())
}

/// `Spaceable_grob::get_ideal_distances` is declared upstream, but has no
/// definition; the property is read directly where it is needed.
pub fn get_ideal_distances(me: &'static Grob) -> R<Value> {
    me.get_object(sym!("ideal-distances"))
}

pub(crate) fn init() {}
