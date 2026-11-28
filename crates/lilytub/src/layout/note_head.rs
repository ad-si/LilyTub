//! Port of lily/note-head.cc and lily/note-head-scheme.cc
//! (lily/include/note-head.hh).

use lilytub_scheme::{R, Value, prim, sym};

use crate::font::GLYPH_INDEX_INVALID;
use crate::layout::directional_element_interface::{get_grob_direction, get_strict_grob_direction};
use crate::layout::prelude::*;
use crate::layout::staff_symbol_referencer::{null_dereference, to_int_or};
use crate::layout::{font_interface, staff_symbol, staff_symbol_referencer};

/// `Font_interface::get_default_font`, which upstream never lets return null.
pub(crate) fn default_font(me: &'static Grob) -> R<&'static FontMetric> {
    match font_interface::get_default_font(me)? {
        Some(fm) => Ok(fm),
        None => null_dereference("Font_interface::get_default_font", "a grob without a font"),
    }
}

/// `internal_print`: the stencil of the head and, unless no glyph was
/// found, the name of its glyph (upstream's `font_char` out-parameter,
/// which stays empty otherwise).
fn internal_print(me: &'static Grob) -> R<(Stencil, String)> {
    let style_scm = me.get_property(sym!("style"))?;
    let style = style_scm.symbol_name().unwrap_or("default");

    let mut suffix = to_int_or(me.get_property(sym!("duration-log"))?, 2).min(2).to_string();
    if style != "default" {
        suffix = me.get_property_string(sym!("glyph-name"), "")?;
    }

    let fm = default_font(me)?;

    let prefix = "noteheads.";
    let idx_symmetric = format!("{prefix}s");
    let mut idx_directed = String::new();
    let mut idx_either = idx_symmetric.clone();
    let mut out = fm.find_by_name(&format!("{idx_either}{suffix}"));
    if out.is_empty() {
        let dir = get_strict_grob_direction(me)?;

        idx_directed = format!("{prefix}{}", if dir == UP { "u" } else { "d" });
        idx_either = idx_directed.clone();
        out = fm.find_by_name(&format!("{idx_either}{suffix}"));
    }

    if matches!(style, "mensural" | "neomensural" | "petrucci" | "baroque" | "kievan")
        && !staff_symbol_referencer::on_line(me, to_int_or(me.get_property(sym!("staff-position"))?, 0))?
    {
        let test = fm.find_by_name(&format!("{idx_either}r{suffix}"));
        if !test.is_empty() {
            idx_either.push('r');
            out = test;
        }
    }

    if style == "kievan" && 3 == to_int_or(me.get_property(sym!("duration-log"))?, 2) {
        let Some(stem) = Grob::unsmob(me.get_object(sym!("stem"))?) else {
            return null_dereference("Note_head::print", "a kievan note head without a stem");
        };
        let beam = Grob::unsmob(stem.get_object(sym!("beam"))?);
        if beam.is_some() {
            out = fm.find_by_name(&format!("{idx_either}2kievan"));
        }
    }

    idx_either.push_str(&suffix);
    if out.is_empty() {
        me.warning(&format!("none of note heads `{idx_symmetric}' or `{idx_directed}' found"));
        out = Stencil::new(Box::new(Interval::new(0.0, 0.0), Interval::new(0.0, 0.0)), Value::NIL);
        return Ok((out, String::new()));
    }

    Ok((out, idx_either))
}

/// `Note_head::stem_x_shift`, the Scheme callback `ly:note-head::stem-x-shift`.
pub fn stem_x_shift(smob: Value) -> R {
    let me = assert_smob::<Grob>("stem_x_shift", 1, smob, "Grob")?;
    if let Some(stem) = Grob::unsmob(me.get_object(sym!("stem"))?) {
        stem.get_property(sym!("positioning-done"))?;
    }

    Ok(Value::int(0))
}

/// `Note_head::print`, the Scheme callback `ly:note-head::print`.
pub fn print(smob: Value) -> R {
    let me = assert_smob::<Grob>("print", 1, smob, "Grob")?;
    Ok(internal_print(me)?.0.to_value())
}

/// `Note_head::include_ledger_line_height`, the Scheme callback `ly:note-head::include-ledger-line-height`.
pub fn include_ledger_line_height(smob: Value) -> R {
    let me = assert_smob::<Grob>("include_ledger_line_height", 1, smob, "Grob")?;
    if let Some(staff) = staff_symbol_referencer::get_staff_symbol(me)? {
        let ss = staff_symbol::staff_space(staff)?;
        let lines = staff_symbol::line_span(staff)? * (ss / 2.0);
        let my_pos = staff_symbol_referencer::get_position(me)? * ss / 2.0;
        let my_ext = me.extent(Some(me), Axis::Y)? + my_pos;

        // The +1 and -1: only the interval between the note and the first
        // ledger line is wanted, not all of that between note and staff.
        let iv = Interval::new(f64::min(0.0, lines.at(UP) - my_ext.at(DOWN) + 1.0), f64::max(0.0, lines.at(DOWN) - my_ext.at(UP) - 1.0));
        return Ok(iv.to_value());
    }

    Ok(Interval::new(0.0, 0.0).to_value())
}

/// `Note_head::stem_attachment_coordinate`: `static Real stem_attachment_coordinate (Grob *, Axis a)`
pub fn stem_attachment_coordinate(me: &'static Grob, a: Axis) -> R<f64> {
    let off = me.get_property_offset(sym!("stem-attachment"), Offset::new(0.0, 0.0))?;
    Ok(off[a])
}

/// `Note_head::get_balltype`: `static int get_balltype (Grob *)`.
/// Upstream declares this function but defines it nowhere.
pub fn get_balltype(me: &'static Grob) -> R<i32> {
    let _ = me;
    unported("Note_head::get_balltype")
}

/// `Note_head::get_stem_attachment`: `static Offset get_stem_attachment (Font_metric *, const std::string &, Direction)`
///
/// The stem attachment position for a stem direction.  Each component is
/// measured on a scale from -1 to 1, where -1 is the left or bottom edge
/// of the note's bounding box and 1 the right or top edge.
pub fn get_stem_attachment(fm: &'static FontMetric, key: &str, dir: Direction) -> R<Offset> {
    let mut att = Offset::default();

    // `Font_metric::find_by_name` mangles the names of breve, longa and
    // maxima heads by itself; the other methods do not.
    let mangled_key = key.replace('-', "M");
    let k = fm.name_to_index(&mangled_key);
    if k != GLYPH_INDEX_INVALID {
        let b = fm.get_indexed_char_dimensions(k);
        let (wxwy, rotate) = fm.attachment_point(&mangled_key, dir);
        for a in Axis::BOTH {
            let v = b[a];
            if !v.is_empty() {
                att[a] = 2.0 * (wxwy[a] - v.center()) / v.length();
            }
        }

        if rotate {
            att = -att;
        }
    }

    Ok(att)
}

/// `Note_head::calc_stem_attachment`, the Scheme callback `ly:note-head::calc-stem-attachment`.
pub fn calc_stem_attachment(smob: Value) -> R {
    let me = assert_smob::<Grob>("calc_stem_attachment", 1, smob, "Grob")?;
    let stem = Grob::unsmob(me.get_object(sym!("stem"))?);
    let fm = default_font(me)?;
    let (_, key) = internal_print(me)?;
    let Some(stem) = stem else {
        return null_dereference("Note_head::calc_stem_attachment", "a note head without a stem");
    };
    let mut dir = get_grob_direction(stem)?;
    if dir == CENTER {
        dir = UP;
    }
    Ok(get_stem_attachment(fm, &key, dir)?.to_value())
}

/// `Note_head::calc_tab_stem_attachment`, the Scheme callback `ly:note-head::calc-tab-stem-attachment`.
///
/// The default stem attachment for tablature note heads: hard-coded to
/// (0.0, 1.35) for upward stems and (0.0, -1.35) for downward stems.
pub fn calc_tab_stem_attachment(smob: Value) -> R {
    let me = assert_smob::<Grob>("calc_tab_stem_attachment", 1, smob, "Grob")?;
    let Some(stem) = Grob::unsmob(me.get_object(sym!("stem"))?) else {
        return null_dereference("Note_head::calc_tab_stem_attachment", "a note head without a stem");
    };
    let mut dir = get_grob_direction(stem)?;
    if dir == CENTER {
        dir = UP;
    }
    Ok(Offset::new(0.0, dir.sign() * 1.35).to_value())
}

pub(crate) fn init() {
    prim!("ly:note-head::print", 1, 0, false, |a| print(a[0]));
    prim!("ly:note-head::stem-x-shift", 1, 0, false, |a| stem_x_shift(a[0]));
    prim!("ly:note-head::calc-stem-attachment", 1, 0, false, |a| calc_stem_attachment(a[0]));
    prim!("ly:note-head::calc-tab-stem-attachment", 1, 0, false, |a| calc_tab_stem_attachment(a[0]));
    prim!("ly:note-head::include-ledger-line-height", 1, 0, false, |a| include_ledger_line_height(a[0]));

    // lily/note-head-scheme.cc
    prim!("ly:note-head::stem-attachment", 2, 1, false, |a| {
        const SUBR: &str = "ly_note_head__stem_attachment";
        let fm = assert_smob::<FontMetric>(SUBR, 1, a[0], "Font_metric")?;
        assert_type(a[1].is_string(), SUBR, 2, a[1], "string")?;
        let direction = match a.get(2).copied().filter(|v| !v.is_undefined()) {
            None => UP,
            Some(d) => {
                assert_type(Direction::is_scm(d), SUBR, 3, d, "direction")?;
                Direction::from_value(d)
            }
        };
        let glyph_name = a[1].as_string().unwrap_or_default();
        Ok(get_stem_attachment(fm, &glyph_name, direction)?.to_value())
    });
}
