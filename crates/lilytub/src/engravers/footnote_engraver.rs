//! lily/footnote-engraver.cc

use std::any::Any;

use lilytub_scheme::{R, Value, sym};

use crate::context::Context;
use crate::engraver::{GrobInfo, lookup_acknowledger, make_sticky};
use crate::engraver_acknowledgers;
use crate::geometry::{Direction, START};
use crate::prob::as_music;
use crate::translator::{Translator, TranslatorImpl, add_translator};

pub struct FootnoteEngraver;

impl FootnoteEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(FootnoteEngraver))
    }

    fn acknowledge_grob(&self, _tr: &'static Translator, info: GrobInfo) -> R<()> {
        if let Some(mus) = as_music(info.grob().get_property(sym!("footnote-music"))?) {
            if !mus.is_mus_type("footnote-event") {
                mus.programming_error("Must be footnote-event.");
                return Ok(());
            }

            // The footnote is made in the name of the engraver of its host.
            let eng = info.origin_engraver();
            make_sticky(eng, "Footnote", info.grob(), mus.to_event()?.value())?;
            // This grob has exhausted its footnote.
            info.grob().set_property(sym!("footnote-music"), Value::NIL)?;
        }
        Ok(())
    }
}

impl TranslatorImpl for FootnoteEngraver {
    fn class_name(&self) -> &'static str {
        "Footnote_engraver"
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
        let table = engraver_acknowledgers!(FootnoteEngraver, "Footnote_engraver";
            "grob" => acknowledge_grob,
        );
        lookup_acknowledger(table, sym)
    }
}

pub(crate) fn init() {
    add_translator("Footnote_engraver", Value::NIL, FootnoteEngraver::create);
}
