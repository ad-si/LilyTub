//! lily/pitch-squash-engraver.cc

use std::any::Any;

use lilypot_scheme::{R, Value, number, sym};

use crate::context::Context;
use crate::engraver::{GrobInfo, lookup_acknowledger};
use crate::engraver_acknowledgers;
use crate::geometry::{Direction, START};
use crate::translator::{Translator, TranslatorImpl, add_translator};

pub struct PitchSquashEngraver;

impl PitchSquashEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(PitchSquashEngraver))
    }

    fn acknowledge_note_head(&self, tr: &'static Translator, i: GrobInfo) -> R<()> {
        let newpos = tr.get_property(sym!("squashedPosition"));
        if number::is_number(newpos) {
            i.grob().set_property(sym!("staff-position"), newpos)?;
        }
        Ok(())
    }
}

impl TranslatorImpl for PitchSquashEngraver {
    fn class_name(&self) -> &'static str {
        "Pitch_squash_engraver"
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
        let table = engraver_acknowledgers!(PitchSquashEngraver, "Pitch_squash_engraver";
            "note_head" => acknowledge_note_head,
        );
        lookup_acknowledger(table, sym)
    }
}

pub(crate) fn init() {
    add_translator("Pitch_squash_engraver", Value::NIL, PitchSquashEngraver::create);
}
