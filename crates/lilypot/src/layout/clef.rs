//! Clef signs (lily/clef.cc, lily/include/clef.hh).

use lilypot_scheme::{R, Value, error, prim, sym};

use crate::layout::font_interface;
use crate::layout::prelude::*;

/// `Clef::calc_glyph_name`, the Scheme callback `ly:clef::calc-glyph-name`:
/// the glyph of the clef, in its small variant for a clef change within
/// a line.
pub fn calc_glyph_name(smob: Value) -> R {
    // Upstream does not check the argument.
    let Some(s) = Item::unsmob(smob) else {
        return error::misc(
            "Clef::calc_glyph_name",
            "GNU LilyPond dereferences a null pointer for an argument that is not an item: ~a",
            &[smob],
        );
    };
    let glyph = s.get_property(sym!("glyph"))?;

    if let Some(mut str) = glyph.as_string() {
        if s.get_property_bool(sym!("non-default"))? && s.break_status_dir() != RIGHT && !s.get_property_bool(sym!("full-size-change"))? {
            str.push_str("_change");
        }

        return Ok(Value::string(str));
    }

    s.suicide();
    Ok(Value::UNSPECIFIED)
}

/// `Clef::print`, the Scheme callback `ly:clef::print`.
pub fn print(smob: Value) -> R {
    let me = assert_smob::<Grob>("print", 1, smob, "Grob")?;
    let glyph_scm = me.get_property(sym!("glyph-name"))?;
    let Some(glyph) = glyph_scm.as_string() else {
        return Ok(Value::NIL);
    };

    let fm = font_interface::get_default_font(me)?.expect("font");
    let out = fm.find_by_name(&glyph);
    if out.is_empty() {
        me.warning(&format!("clef `{glyph}' not found"));
    }

    Ok(out.to_value())
}

pub(crate) fn init() {
    prim!("ly:clef::calc-glyph-name", 1, 0, false, |a| calc_glyph_name(a[0]));
    prim!("ly:clef::print", 1, 0, false, |a| print(a[0]));
}
