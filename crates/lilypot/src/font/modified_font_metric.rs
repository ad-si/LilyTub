//! A font metric scaled by a magnification (lily/modified-font-metric.cc).
//!
//! The scaled versions of the other virtual functions live with the
//! dispatch in [`FontMetric`].

use lilypot_scheme::{R, Value};

use super::{FontMetric, Kind, base_text_stencil};
use crate::output_def::OutputDef;
use crate::scm::to_real;
use crate::stencil::Stencil;

/// `Modified_font_metric`.
pub struct ModifiedFontMetric {
    orig: &'static FontMetric,
    magnification: f64,
}

impl ModifiedFontMetric {
    /// `Modified_font_metric::make_scaled_font_metric`.
    pub fn make_scaled_font_metric(fm: &'static FontMetric, scaling: f64) -> &'static FontMetric {
        let desc = fm.description();
        let (name, magnification) = desc.as_pair().map_or((Value::FALSE, Value::FALSE), |p| (p.car(), p.cdr()));
        let total_mag = scaling * to_real(magnification, 0.0);
        assert!(total_mag != 0.0, "font magnification must not be zero");
        let sfm = FontMetric::new(Kind::Modified(ModifiedFontMetric { orig: fm, magnification: scaling }));
        sfm.set_description(Value::cons(name, Value::real(total_mag)));
        sfm
    }

    pub fn get_magnification(&self) -> f64 {
        self.magnification
    }

    pub fn original_font(&self) -> &'static FontMetric {
        self.orig
    }

    pub fn text_stencil(&self, state: &OutputDef, text: &str, feta: bool, features_str: &str) -> R<Stencil> {
        if self.orig.as_pango().is_some() {
            let stc = self.orig.text_stencil(state, text, feta, features_str)?;
            let mut b = stc.extent_box();
            b.scale(self.magnification);
            return Ok(Stencil::new(b, stc.expr()));
        }
        Ok(base_text_stencil())
    }
}
