//! The number above or below a clef sign that shows its transposition
//! (lily/clef-modifier.cc).

use lilypot_scheme::{R, Value, error, intern, prim, sym};

use crate::general::assq;
use crate::layout::prelude::*;

/// `replace_all (std::string *, std::string const &, std::string const &)`.
/// The search resumes right after each replacement, so an occurrence
/// that a removal forms is found if it starts at the place of the removal.
fn replace_all(str: &mut String, find: &str, replace: &str) {
    let mut from = 0;
    while let Some(i) = str[from..].find(find).map(|i| i + from) {
        str.replace_range(i..i + find.len(), replace);
        from = i + replace.len();
    }
}

/// `Clef_modifier::calc_parent_alignment`, the Scheme callback `ly:clef-modifier::calc-parent-alignment`:
/// where the modifier is placed horizontally relative to its clef, which
/// depends on the shape of the clef.
pub fn calc_parent_alignment(smob: Value) -> R {
    let me = assert_smob::<Grob>("calc_parent_alignment", 1, smob, "Grob")?;
    // Upstream dereferences the parent unchecked.
    let Some(clef) = me.get_x_parent() else {
        return error::misc("Clef_modifier::calc_parent_alignment", "clef modifier ~a has no X parent", &[Value::string(me.name())]);
    };
    let glyph = clef.get_property(sym!("glyph"))?;
    // `from_scm<std::string>` asserts that it is given a string.
    let Some(mut clef_name) = glyph.as_string() else {
        return error::wrong_type("from_scm<std::string>", 1, glyph);
    };
    replace_all(&mut clef_name, "clefs.", "");

    // The entry of the clef in clef-alignments.
    let alist_entry = assq(intern(&clef_name), me.get_property(sym!("clef-alignments"))?);

    if let Some(entry) = alist_entry.and_then(Value::as_pair) {
        let entry_value = entry.cdr();
        // The value should be a pair of numbers: the alignment for
        // modifiers below the clef, and the one for those above.
        if let Some(pair) = entry_value.as_pair() {
            if me.get_property_direction(sym!("direction"), DOWN)? == DOWN { Ok(pair.car()) } else { Ok(pair.cdr()) }
        } else {
            // The default alignment: centred.
            Ok(Value::int(0))
        }
    } else {
        // The default alignment: centred.
        Ok(Value::int(0))
    }
}

pub(crate) fn init() {
    prim!("ly:clef-modifier::calc-parent-alignment", 1, 0, false, |a| calc_parent_alignment(a[0]));
}

#[cfg(test)]
mod tests {
    use super::replace_all;

    #[test]
    fn replace_all_resumes_after_the_replacement() {
        let cases = [
            ("clefs.G", "G"),
            ("clefs.clefs.F", "F"),
            ("cleclefs.fs.G", "clefs.G"),
            ("clefs.mensural.c", "mensural.c"),
            ("xclefs.yclefs.", "xy"),
            ("", ""),
        ];
        for (input, expected) in cases {
            let mut s = input.to_owned();
            replace_all(&mut s, "clefs.", "");
            assert_eq!(s, expected, "{input}");
        }
        let mut s = "aaa".to_owned();
        replace_all(&mut s, "a", "aa");
        assert_eq!(s, "aaaaaa");
    }
}
