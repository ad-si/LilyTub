//! The sustain pedal sign made of single glyphs (lily/sustain-pedal.cc):
//! the class `Sustain_pedal`.

use lilytub_scheme::{R, Value, prim, sym};

use crate::layout::font_interface;
use crate::layout::prelude::*;

/// `Sustain_pedal::print`, the Scheme callback `ly:sustain-pedal::print`.
pub fn print(smob: Value) -> R {
    let e = assert_smob::<Grob>("print", 1, smob, "Grob")?;

    let mut mol = Stencil::default();
    let glyph = e.get_property(sym!("text"))?;
    let Some(text) = glyph.as_string() else { return Ok(mol.to_value()) };

    // Like upstream, this goes through the string byte by byte.
    let text = text.as_bytes();
    let mut i = 0;
    while i < text.len() {
        let mut idx = String::from("pedal.");
        if text[i..].starts_with(b"Ped") {
            idx.push_str("Ped");
            i += 2;
        } else {
            idx.push_str(&String::from_utf8_lossy(&text[i..=i]));
        }
        let m = font_interface::get_default_font(e)?.expect("font").find_by_name(&idx);
        if !m.is_empty() {
            mol.add_at_edge(Axis::X, RIGHT, &m, 0.0)?;
        }
        i += 1;
    }

    Ok(mol.to_value())
}

pub(crate) fn init() {
    prim!("ly:sustain-pedal::print", 1, 0, false, |a| print(a[0]));
}
