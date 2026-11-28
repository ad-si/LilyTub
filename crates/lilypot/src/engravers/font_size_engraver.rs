//! lily/font-size-engraver.cc

use std::any::Any;
use std::cell::Cell;

use lilypot_scheme::{R, Value, sym};

use crate::context::Context;
use crate::engraver::{GrobInfo, lookup_acknowledger};
use crate::engraver_acknowledgers;
use crate::geometry::{Direction, START};
use crate::scm::to_real;
use crate::translator::{Translator, TranslatorImpl, add_translator};

pub struct FontSizeEngraver {
    size: Cell<f64>,
}

impl FontSizeEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(FontSizeEngraver { size: Cell::new(0.0) }))
    }

    fn acknowledge_font(&self, tr: &'static Translator, gi: GrobInfo) -> R<()> {
        // A grob is to be processed only once.
        if self.size.get() == 0.0 {
            return Ok(());
        }

        if !std::ptr::eq(gi.origin_engraver().context(), tr.context()) {
            return Ok(());
        }

        let font_size = self.size.get() + gi.grob().get_property_real(sym!("font-size"), 0.0)?;
        gi.grob().set_property(sym!("font-size"), Value::real(font_size))
    }
}

impl TranslatorImpl for FontSizeEngraver {
    fn class_name(&self) -> &'static str {
        "Font_size_engraver"
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn is_engraver(&self) -> bool {
        true
    }
    fn is_midi(&self) -> bool {
        false
    }
    fn get_acknowledger(&self, sym: Value, start_end: Direction) -> Value {
        if start_end != START {
            return Value::UNDEFINED;
        }
        let table = engraver_acknowledgers!(FontSizeEngraver, "Font_size_engraver";
            "font" => acknowledge_font,
        );
        lookup_acknowledger(table, sym)
    }

    fn process_music(&self, tr: &'static Translator) -> R<()> {
        self.size.set(to_real(tr.get_property(sym!("fontSize")), 0.0));
        Ok(())
    }
}

pub(crate) fn init() {
    add_translator("Font_size_engraver", Value::NIL, FontSizeEngraver::create);
}
