//! lily/instrument-switch-engraver.cc

use std::any::Any;
use std::cell::Cell;

use lilypot_scheme::{R, Value, sym};

use crate::context::Context;
use crate::engraver::make_item;
use crate::font::text_interface;
use crate::grob::Item;
use crate::translator::{Translator, TranslatorImpl, add_translator};

pub struct InstrumentSwitchEngraver {
    // Upstream resets this in `stop_translation_time_step`, a misspelt
    // name that is never called; nothing reads it either.
    text: Cell<Option<Item>>,
    cue_name: Cell<Value>,
}

impl InstrumentSwitchEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(InstrumentSwitchEngraver { text: Cell::new(None), cue_name: Cell::new(Value::NIL) }))
    }
}

impl TranslatorImpl for InstrumentSwitchEngraver {
    fn class_name(&self) -> &'static str {
        "Instrument_switch_engraver"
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

    // TODO upstream: should use an event.
    fn process_music(&self, tr: &'static Translator) -> R<()> {
        let cue_text = tr.get_property(sym!("instrumentCueName"));

        if self.cue_name.get() != cue_text {
            if text_interface::is_markup(cue_text)? {
                let text = make_item(tr, "InstrumentSwitch", Value::NIL)?;
                self.text.set(Some(text));
                text.set_property(sym!("text"), cue_text)?;
            }
            self.cue_name.set(cue_text);
        }
        Ok(())
    }
}

pub(crate) fn init() {
    add_translator("Instrument_switch_engraver", Value::NIL, InstrumentSwitchEngraver::create);
}
