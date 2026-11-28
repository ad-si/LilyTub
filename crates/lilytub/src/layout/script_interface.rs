//! Scripts: objects put above or below a note (lily/script-interface.cc,
//! lily/include/script-interface.hh).

use lilytub_scheme::{R, Value, error, prim, sym};

use crate::layout::axis_group_interface::null_dereference;
use crate::layout::prelude::*;
use crate::layout::{note_column, stem};

/// `Script_interface::calc_positioning_done`, the Scheme callback `ly:script-interface::calc-positioning-done`.
pub fn calc_positioning_done(smob: Value) -> R {
    let me = assert_smob::<Grob>("calc_positioning_done", 1, smob, "Grob")?;
    if let Some(par) = me.get_x_parent() {
        let stem = note_column::get_stem(par)?;
        if let Some(stem) = stem
            && stem::first_head(stem.grob())?.is_some()
        {
            me.set_x_parent(stem::first_head(stem.grob())?);
        }
    }
    Ok(Value::TRUE)
}

/// `Script_interface::calc_cross_staff`, the Scheme callback `ly:script-interface::calc-cross-staff`.
pub fn calc_cross_staff(smob: Value) -> R {
    let me = assert_smob::<Grob>("calc_cross_staff", 1, smob, "Grob")?;
    let Some(par) = me.get_x_parent() else {
        return null_dereference("Script_interface::calc_cross_staff", "the X parent of a script");
    };
    let stem = note_column::get_stem(par)?;

    if let Some(stem) = stem
        && stem.get_property_bool(sym!("cross-staff"))?
    {
        return Ok(Value::TRUE);
    }

    let slur = Grob::unsmob(me.get_object(sym!("slur"))?);
    let avoid_slur = me.get_property(sym!("avoid-slur"))?;
    if let Some(slur) = slur
        && slur.get_property_bool(sym!("cross-staff"))?
        && (avoid_slur == sym!("outside") || avoid_slur == sym!("around"))
    {
        return Ok(Value::TRUE);
    }

    Ok(Value::FALSE)
}

/// `from_scm<int>` without fallback (`scm_to_int`): an exact integer that
/// fits; anything else is an error.
fn scm_to_int(v: Value) -> R<i32> {
    if !number::is_exact_integer(v) {
        return error::scm_error(
            sym!("wrong-type-arg"),
            "",
            "Wrong type (expecting ~A): ~S",
            Value::list(&[Value::str("exact integer"), v]),
            Value::list(&[v]),
        );
    }
    match v.as_fixnum().and_then(|n| i32::try_from(n).ok()) {
        Some(n) => Ok(n),
        None => error::scm_error(
            sym!("out-of-range"),
            "",
            "Value out of range ~S to< ~S: ~S",
            Value::list(&[Value::int(i64::from(i32::MIN)), Value::int(i64::from(i32::MAX)), v]),
            Value::list(&[v]),
        ),
    }
}

/// `Script_interface::script_priority_less`
pub fn script_priority_less(g1: &'static Grob, g2: &'static Grob) -> R<bool> {
    let p1 = g1.get_property(sym!("script-priority"))?;
    let p2 = g2.get_property(sym!("script-priority"))?;
    // C++ leaves the order of the two conversions open.
    Ok(scm_to_int(p1)? < scm_to_int(p2)?)
}

pub(crate) fn init() {
    prim!("ly:script-interface::calc-positioning-done", 1, 0, false, |a| calc_positioning_done(a[0]));
    prim!("ly:script-interface::calc-cross-staff", 1, 0, false, |a| calc_cross_staff(a[0]));
}
