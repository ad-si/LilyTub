//! lily/slash-repeat-engraver.cc

use std::any::Any;
use std::cell::Cell;

use lilytub_scheme::{R, Value, sym};

use crate::context::Context;
use crate::engraver::make_item;
use crate::prob::{Prob, assign_event_once};
use crate::scm::scm_to_int;
use crate::translator::{Translator, TranslatorImpl, add_translator};
use crate::translator_listeners;

/// Typesets a slash sign or a double slash sign for repeated music of
/// the "percent" style.
pub struct SlashRepeatEngraver {
    slash: Cell<Option<&'static Prob>>,
}

impl SlashRepeatEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(SlashRepeatEngraver { slash: Cell::new(None) }))
    }

    fn listen_repeat_slash(&self, _tr: &'static Translator, ev: &'static Prob) -> R<()> {
        assign_event_once(&self.slash, ev);
        Ok(())
    }
}

fn listeners() -> Value {
    translator_listeners!(SlashRepeatEngraver, "Slash_repeat_engraver";
        "repeat_slash" => listen_repeat_slash,
    )
}

impl TranslatorImpl for SlashRepeatEngraver {
    fn class_name(&self) -> &'static str {
        "Slash_repeat_engraver"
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
    fn listener_list(&self) -> Value {
        listeners()
    }

    fn process_music(&self, tr: &'static Translator) -> R<()> {
        if let Some(slash) = self.slash.get() {
            let count = slash.get_property(sym!("slash-count"));
            if scm_to_int(count)? == 0 {
                make_item(tr, "DoubleRepeatSlash", slash.value())?;
            } else {
                make_item(tr, "RepeatSlash", slash.value())?;
            }
            self.slash.set(None);
        }
        Ok(())
    }
}

pub(crate) fn init() {
    add_translator("Slash_repeat_engraver", listeners(), SlashRepeatEngraver::create);
}
