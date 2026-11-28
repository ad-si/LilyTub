//! Fonts of grobs (lily/font-interface.cc, lily/include/font-interface.hh),
//! and `ly:grob-default-font` of lily/grob-scheme.cc.

use lilytub_scheme::{R, Value, error, prim, sym};

use crate::font::as_font_metric;
use crate::font::font_select::select_font;
use crate::layout::prelude::*;

/// `Font_interface::text_font_alist_chain`: `static SCM text_font_alist_chain (Grob *)`
pub fn text_font_alist_chain(me: &'static Grob) -> R<Value> {
    Ok(me.get_property_alist_chain(Value::list(&[Value::cons(sym!("font-encoding"), sym!("latin1"))])))
}

/// `Font_interface::music_font_alist_chain`: `static SCM music_font_alist_chain (Grob *)`
pub fn music_font_alist_chain(me: &'static Grob) -> R<Value> {
    Ok(me.get_property_alist_chain(Value::list(&[
        Value::cons(sym!("font-family"), sym!("music")),
        Value::cons(sym!("font-encoding"), sym!("fetaMusic")),
    ])))
}

/// `Font_interface::get_default_font`: `static Font_metric *get_default_font (Grob *)`
///
/// The font is never missing: the `Option` is that of the generated
/// signature.
pub fn get_default_font(me: &'static Grob) -> R<Option<&'static FontMetric>> {
    if let Some(fm) = as_font_metric(me.get_property(sym!("font"))?) {
        return Ok(Some(fm));
    }

    let chain = music_font_alist_chain(me)?;

    // Upstream dereferences the layout without a check.
    let Some(layout) = me.layout() else {
        return error::misc(
            "Font_interface::get_default_font",
            "grob ~a has no layout (it was not typeset in a system)",
            &[Value::string(me.name())],
        );
    };
    let fm = select_font(layout, chain)?;
    me.set_property(sym!("font"), fm.value())?;

    Ok(Some(fm))
}

pub(crate) fn init() {
    prim!("ly:grob-default-font", 1, 0, false, |a| {
        let gr = assert_smob::<Grob>("ly_grob_default_font", 1, a[0], "Grob")?;
        Ok(get_default_font(gr)?.expect("font").value())
    });
}
