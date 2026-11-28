//! Key signatures: groups of accidentals (lily/key-signature-interface.cc).

use lilypot_scheme::{R, Value, apply, error, prim, sym};

use crate::general::assoc;
use crate::layout::gregorian_ligature::scm_to_int;
use crate::layout::prelude::*;
use crate::layout::{font_interface, staff_symbol_referencer};

/// `Key_signature_interface::print`, the Scheme callback `ly:key-signature-interface::print`.
pub fn print(smob: Value) -> R {
    // Upstream does not check the argument.
    let Some(me) = Item::unsmob(smob) else {
        return error::misc(
            "Key_signature_interface::print",
            "GNU LilyPond dereferences a null pointer for an argument that is not an item: ~a",
            &[smob],
        );
    };
    let me = me.grob();

    let inter = staff_symbol_referencer::staff_space(me)? / 2.0;

    let mut mol = Stencil::default();

    let c0s = me.get_property(sym!("c0-position"))?;

    let is_cancellation = me.internal_has_interface(sym!("key-cancellation-interface"));

    // Lists are stacks, so the work goes from right to left, ending with
    // the cancellation signature.

    // The height intervals for the kerning of natural glyphs.
    let mut ht_right = Slice::empty();
    let mut last_ht_left = Slice::empty();
    let mut last_glyph_name = Value::FALSE;
    let padding_pairs = me.get_property(sym!("padding-pairs"))?;

    let fm = font_interface::get_default_font(me)?.expect("font");
    let alist = me.get_property(sym!("alteration-glyph-name-alist"))?;
    let mut s = me.get_property(sym!("alteration-alist"))?;
    while let Some(cell) = s.as_pair() {
        s = cell.cdr();
        let alt = if is_cancellation { Value::int(0) } else { cell.car().cdr()? };

        let glyph_name_scm = assoc(alt, alist).and_then(Value::as_pair).map_or(Value::FALSE, |p| p.cdr());
        let Some(glyph_name) = glyph_name_scm.as_string() else {
            me.warning(&format!("No glyph found for alteration: {}", to_rational(alt)));
            continue;
        };

        let acc = fm.find_by_name(&glyph_name);

        if acc.is_empty() {
            me.warning("alteration not found");
        } else {
            ht_right.set_empty();
            let mut column = Stencil::default();
            let mut pos_list = apply(lily!("key-signature-interface::alteration-positions"), &[cell.car(), c0s, smob])?;
            while let Some(pos_cell) = pos_list.as_pair() {
                let p = scm_to_int(pos_cell.car())?;
                // The descender, and the upper right corner.
                ht_right.add_point(2 * p - 6);
                ht_right.add_point(2 * p + 3);
                column.add_stencil(&acc.translated(Offset::new(0.0, f64::from(p) * inter))?);
                pos_list = pos_cell.cdr();
            }
            // The natural sign, unlike flat and sharp, has vertical edges
            // on both sides.  A little padding prevents collisions.
            let mut padding = me.get_property_real(sym!("padding"), 0.0)?;
            let handle = assoc(Value::cons(glyph_name_scm, last_glyph_name), padding_pairs);
            if let Some(handle) = handle.and_then(Value::as_pair) {
                padding = to_real(handle.cdr(), 0.0);
            } else if glyph_name == "accidentals.natural" {
                let mut overlap = ht_right;
                overlap.intersect(last_ht_left);
                if !overlap.is_empty() {
                    // The edges overlap, or just touch at the corners.
                    padding += if overlap.right != overlap.left { 0.3 } else { 0.15 };
                }
            }

            mol.add_at_edge(Axis::X, LEFT, &column, padding)?;

            // Shifted up: what was the right side becomes the left side.
            // Quirk: an empty interval (no positions) overflows upstream;
            // the usual wrap-around is kept.
            last_ht_left = Slice::new(ht_right.left.wrapping_add(3), ht_right.right.wrapping_add(3));
            last_glyph_name = glyph_name_scm;
        }
    }

    mol.align_to(Axis::X, LEFT.sign())?;

    Ok(mol.to_value())
}

pub(crate) fn init() {
    prim!("ly:key-signature-interface::print", 1, 0, false, |a| print(a[0]));
}
