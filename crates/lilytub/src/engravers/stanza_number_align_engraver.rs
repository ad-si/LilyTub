//! lily/stanza-number-align-engraver.cc

use std::any::Any;
use std::cell::RefCell;

use lilytub_scheme::{R, Value};

use crate::context::Context;
use crate::engraver::{GrobInfo, lookup_acknowledger};
use crate::engraver_acknowledgers;
use crate::geometry::{Direction, START};
use crate::grob::Grob;
use crate::layout::side_position_interface;
use crate::translator::{Translator, TranslatorImpl, add_translator};

pub struct StanzaNumberAlignEngraver {
    lyrics: RefCell<Vec<&'static Grob>>,
    stanza_numbers: RefCell<Vec<&'static Grob>>,
}

impl StanzaNumberAlignEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(StanzaNumberAlignEngraver { lyrics: RefCell::new(Vec::new()), stanza_numbers: RefCell::new(Vec::new()) }))
    }

    fn acknowledge_lyric_syllable(&self, _tr: &'static Translator, gi: GrobInfo) -> R<()> {
        self.lyrics.borrow_mut().push(gi.grob());
        Ok(())
    }

    fn acknowledge_stanza_number(&self, _tr: &'static Translator, gi: GrobInfo) -> R<()> {
        self.stanza_numbers.borrow_mut().push(gi.grob());
        Ok(())
    }
}

impl TranslatorImpl for StanzaNumberAlignEngraver {
    fn class_name(&self) -> &'static str {
        "Stanza_number_align_engraver"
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
        let table = engraver_acknowledgers!(StanzaNumberAlignEngraver, "Stanza_number_align_engraver";
            "lyric_syllable" => acknowledge_lyric_syllable,
            "stanza_number" => acknowledge_stanza_number,
        );
        lookup_acknowledger(table, sym)
    }

    fn stop_translation_timestep(&self, _tr: &'static Translator) -> R<()> {
        let lyrics = std::mem::take(&mut *self.lyrics.borrow_mut());
        let stanza_numbers = std::mem::take(&mut *self.stanza_numbers.borrow_mut());
        for lyric in lyrics.iter().rev() {
            for stanza_number in stanza_numbers.iter().rev() {
                side_position_interface::add_support(stanza_number, lyric)?;
            }
        }
        Ok(())
    }
}

pub(crate) fn init() {
    add_translator("Stanza_number_align_engraver", Value::NIL, StanzaNumberAlignEngraver::create);
}
