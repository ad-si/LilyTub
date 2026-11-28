//! Choosing the font for a set of properties (lily/font-select.cc).

use lilypot_scheme::{R, Value, sym, write_string};

use super::FontMetric;
use super::all_font_metrics::all_fonts_global;
use super::pango_description::{PANGO_SCALE, PangoFontDescription, tweak_pango_description};
use super::paper_def::{find_pango_font, find_scaled_font};
use crate::dimensions::POINT_CONSTANT;
use crate::general::{assoc, chain_assoc_get};
use crate::output_def::OutputDef;
use crate::scm::{to_i64, to_real};
use crate::{lily, warn};

/// The Emmentaler font and alternative music fonts come in several .otf
/// files for different design sizes.  `feta-design-size-mapping` maps
/// the rounded sizes in the file names (as in emmentaler-20.otf) to the
/// precise design sizes; this returns the pair closest to the requested
/// size.
pub fn best_rounded_design_size(requested_size: f64) -> (usize, f64) {
    let design_size_alist = lily!("feta-design-size-mapping");
    let mut min_ratio = f64::INFINITY;
    let mut best_rounded_size = 0;
    let mut best_actual_size = 0.0;
    for pair in design_size_alist.iter().filter_map(Value::as_pair) {
        let rounded_size = to_i64(pair.car()) as usize;
        let this_actual_size = to_real(pair.cdr(), 0.0);
        let this_ratio =
            if requested_size > this_actual_size { requested_size / this_actual_size } else { this_actual_size / requested_size };
        if this_ratio < min_ratio {
            min_ratio = this_ratio;
            best_rounded_size = rounded_size;
            best_actual_size = this_actual_size;
        }
    }
    (best_rounded_size, best_actual_size)
}

/// `select_font`: the font metric for the font properties in the alist
/// chain `chain`.
pub fn select_font(layout: &OutputDef, chain: Value) -> R<&'static FontMetric> {
    let fonts = chain_assoc_get(sym!("fonts"), chain, Value::NIL);
    // If font-name is given, it is a Pango description string (only used
    // for the font family, shape, etc.; the size, if any, is disregarded).
    let string_desc = chain_assoc_get(sym!("font-name"), chain, Value::FALSE);
    let mut encoding = chain_assoc_get(sym!("font-encoding"), chain, Value::FALSE);
    let (feta_music, feta_braces, feta_text, latin1) = (sym!("fetaMusic"), sym!("fetaBraces"), sym!("fetaText"), sym!("latin1"));
    if string_desc.is_string() {
        encoding = latin1;
    } else if !(encoding == feta_music || encoding == feta_braces || encoding == feta_text || encoding == latin1) {
        warn::warning(
            &format!("font-encoding is invalid, should be 'fetaMusic, 'fetaBraces, 'fetaText or 'latin1: {}", write_string(encoding)),
            "",
        );
        warn::warning("falling back to latin1", "");
        encoding = latin1;
    }
    let is_feta = encoding == feta_music || encoding == feta_braces || encoding == feta_text;

    let variable = |name: &str| layout.c_variable(name).map_or(0.0, |v| to_real(v, 0.0));
    let base_size = if is_feta { variable("staff-height") / POINT_CONSTANT } else { variable("text-font-size") * POINT_CONSTANT };

    let requested_step = to_real(chain_assoc_get(sym!("font-size"), chain, Value::FALSE), 0.0);
    let mut requested_size = base_size * 2.0_f64.powf(requested_step / 6.0);

    let family = if is_feta {
        let family = chain_assoc_get(sym!("font-family"), chain, Value::FALSE);
        // This is ugly and should be improved.  It happens with things
        // like \markup \sans { più \dynamic p }
        if family.is_false() || family == sym!("serif") || family == sym!("sans") || family == sym!("typewriter") {
            sym!("music")
        } else {
            family
        }
    } else {
        chain_assoc_get(sym!("font-family"), chain, sym!("serif"))
    };

    let mut name_scm = assoc(family, fonts).and_then(Value::as_pair).map_or(Value::FALSE, |p| p.cdr());
    if name_scm.is_false() {
        warn::warning(&format!("no entry for font family {} in fonts alist", write_string(family)), "");
        name_scm = Value::str("LilyPond Serif");
    } else if !name_scm.is_string() {
        warn::warning(&format!("expected string for value in fonts alist, found: {}", write_string(name_scm)), "");
        name_scm = Value::str("LilyPond Serif");
    }
    let mut name = name_scm.as_string().unwrap_or_default();

    let mut actual_size = 0.0;
    if is_feta {
        let (rounded_size, actual) = best_rounded_design_size(requested_size);
        actual_size = actual;
        name.push('-');
        if encoding == feta_music || encoding == feta_text {
            name.push_str(&rounded_size.to_string());
        } else {
            name.push_str("brace");
        }
    }

    if encoding == feta_music || encoding == feta_braces {
        // This font has the design size of the OTF file.
        let fm = all_fonts_global().find_otf_font(&name)?;
        // This font is the previous one scaled to the exact size wanted.
        Ok(find_scaled_font(layout, fm, requested_size / actual_size))
    } else {
        // latin1, fetaText: unlike music fonts, text fonts are scaled by
        // the text layout itself.
        let mut description;
        let is_emmentaler;
        if string_desc.is_string() {
            let desc = string_desc.as_string().unwrap_or_default();
            description = PangoFontDescription::from_string(&desc);
            is_emmentaler = desc.to_lowercase() == "emmentaler";
        } else {
            description = PangoFontDescription::new();
            description.set_family(&name);
            is_emmentaler = name_scm.as_string().unwrap_or_default().to_lowercase() == "emmentaler";
            // font-shape, etc. make no sense in fetaText
            if encoding == latin1 {
                tweak_pango_description(&mut description, chain);
            }
        }
        if encoding == feta_text {
            requested_size *= POINT_CONSTANT;
        }
        let pango_size = (requested_size * f64::from(PANGO_SCALE)).round() as i32;
        description.set_size(pango_size);
        Ok(find_pango_font(layout, &description, is_emmentaler))
    }
}
