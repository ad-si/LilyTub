//! Fonts of an output definition (lily/paper-def.cc and the font
//! procedures of lily/output-def-scheme.cc).

use lilytub_scheme::hashtable::{self, Mode};
use lilytub_scheme::{R, Value, equal, intern, prim};

use super::all_font_metrics::all_fonts_global;
use super::font_select::select_font;
use super::modified_font_metric::ModifiedFontMetric;
use super::pango_description::PangoFontDescription;
use super::{FontMetric, Kind};
use crate::output_def::OutputDef;
use crate::scm::{assert_smob, to_real};

/// `output_scale`.
pub fn output_scale(od: &OutputDef) -> f64 {
    od.c_variable("output-scale").map_or(0.0, |v| to_real(v, 0.0))
}

fn get_font_table(def: &OutputDef) -> Value {
    match def.c_variable("scaled-fonts").filter(|t| hashtable::as_table(*t).is_some()) {
        Some(table) => table,
        None => {
            let table = hashtable::make_table();
            def.set_variable(intern("scaled-fonts"), table);
            table
        }
    }
}

/// `find_scaled_font`: font `f` magnified by `m`, cached in the
/// top-level output definition.
pub fn find_scaled_font(def: &OutputDef, f: &'static FontMetric, m: f64) -> &'static FontMetric {
    if let Some(parent) = def.parent() {
        return find_scaled_font(parent, f, m);
    }
    let lookup_mag = m / output_scale(def);
    let font_table = get_font_table(def);
    let sizes = hashtable::table_ref(font_table, f.value(), Mode::Eq).unwrap_or(Value::NIL);
    let key = Value::real(lookup_mag);
    let cached = sizes.iter().filter_map(Value::as_pair).find(|entry| equal(entry.car(), key));
    if let Some(found) = cached.and_then(|entry| entry.cdr().downcast::<FontMetric>()) {
        return found;
    }
    let val = ModifiedFontMetric::make_scaled_font_metric(f, lookup_mag);
    let sizes = Value::cons(Value::cons(key, val.value()), sizes);
    hashtable::table_set(font_table, f.value(), sizes, Mode::Eq);
    val
}

/// `find_pango_font`: the text font for a description, recorded in the
/// top-level output definition.
pub fn find_pango_font(layout: &OutputDef, description: &PangoFontDescription, is_emmentaler: bool) -> &'static FontMetric {
    if let Some(parent) = layout.parent() {
        return find_pango_font(parent, description, is_emmentaler);
    }
    let fm = all_fonts_global().find_pango_font(description, is_emmentaler, output_scale(layout));
    // All_font_metrics caches the fonts, so a plain list suffices here.
    let pango_fonts = layout.c_variable("pango-fonts").unwrap_or(Value::NIL);
    layout.set_variable(intern("pango-fonts"), Value::cons(fm.value(), pango_fonts));
    fm
}

fn def_arg(subr: &str, v: Value) -> R<&'static OutputDef> {
    assert_smob::<OutputDef>(subr, 1, v, "Output_def")
}

pub(crate) fn init() {
    prim!("ly:paper-outputscale", 1, 0, false, |a| Ok(Value::real(output_scale(def_arg("ly_paper_outputscale", a[0])?))));
    prim!("ly:paper-get-font", 2, 0, false, |a| {
        let paper = def_arg("ly_paper_get_font", a[0])?;
        Ok(select_font(paper, a[1])?.value())
    });
    prim!("ly:paper-fonts", 1, 0, false, |a| {
        let b = def_arg("ly_paper_fonts", a[0])?;
        let mut font_list: Vec<Value> = Vec::new();
        if let Some(table) = b.c_variable("scaled-fonts").and_then(hashtable::as_table) {
            // The scaled versions of each music font, most recently
            // loaded font first as in ly_hash2alist.
            for (_, sizes) in table.entries().into_iter().rev() {
                font_list.extend(sizes.iter().filter_map(Value::as_pair).map(|entry| entry.cdr()));
            }
        }
        font_list.extend(b.c_variable("pango-fonts").unwrap_or(Value::NIL).iter());
        let mut ret = Value::NIL;
        for font in font_list {
            if let Some(fm) = font.downcast::<FontMetric>()
                && matches!(fm.kind(), Kind::Modified(_) | Kind::Pango(_))
            {
                ret = Value::cons(font, ret);
            }
        }
        Ok(ret)
    });
}
