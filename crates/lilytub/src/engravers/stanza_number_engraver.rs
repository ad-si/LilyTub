//! lily/stanza-number-engraver.cc

use std::any::Any;
use std::cell::Cell;

use lilytub_scheme::{R, Value, sym};

use crate::context::Context;
use crate::engraver::{GrobInfo, lookup_acknowledger, make_item};
use crate::engraver_acknowledgers;
use crate::font::text_interface;
use crate::geometry::{Direction, START};
use crate::grob::Item;
use crate::layout::side_position_interface;
use crate::translator::{Translator, TranslatorImpl, add_translator};

// TODO upstream: an engraver should collect all the stanzas on a higher
// level, and group them to the side; stanza numbers should all be aligned.
pub struct StanzaNumberEngraver {
    text: Cell<Option<Item>>,
    last_stanza: Cell<Value>,
}

impl StanzaNumberEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(StanzaNumberEngraver { text: Cell::new(None), last_stanza: Cell::new(Value::NIL) }))
    }

    fn acknowledge_lyric_syllable(&self, _tr: &'static Translator, inf: GrobInfo) -> R<()> {
        if let Some(text) = self.text.get() {
            side_position_interface::add_support(text.grob(), inf.grob())?;
        }
        Ok(())
    }
}

impl TranslatorImpl for StanzaNumberEngraver {
    fn class_name(&self) -> &'static str {
        "Stanza_number_engraver"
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
        let table = engraver_acknowledgers!(StanzaNumberEngraver, "Stanza_number_engraver";
            "lyric_syllable" => acknowledge_lyric_syllable,
        );
        lookup_acknowledger(table, sym)
    }

    fn process_music(&self, tr: &'static Translator) -> R<()> {
        let stanza = tr.get_property(sym!("stanza"));

        if text_interface::is_markup(stanza)? && stanza != self.last_stanza.get() {
            self.last_stanza.set(stanza);

            let text = make_item(tr, "StanzaNumber", Value::NIL)?;
            self.text.set(Some(text));
            text.set_property(sym!("text"), stanza)?;
        }
        Ok(())
    }

    fn stop_translation_timestep(&self, _tr: &'static Translator) -> R<()> {
        self.text.set(None);
        Ok(())
    }
}

pub(crate) fn init() {
    add_translator("Stanza_number_engraver", Value::NIL, StanzaNumberEngraver::create);
}
