//! lily/rest-engraver.cc

use std::any::Any;
use std::cell::Cell;

use lilypot_scheme::{R, Value, number, sym};

use crate::context::Context;
use crate::engraver::make_item;
use crate::grob::Grob;
use crate::pitch::Pitch;
use crate::prob::{Prob, assign_event_once};
use crate::scm::to_i32;
use crate::translator::{Translator, TranslatorImpl, add_translator};
use crate::translator_listeners;

/// Upstream: "Should merge with Note_head_engraver".
pub struct RestEngraver {
    rest_event: Cell<Option<&'static Prob>>,
    rest: Cell<Option<&'static Grob>>,
}

impl RestEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(RestEngraver { rest_event: Cell::new(None), rest: Cell::new(None) }))
    }

    fn listen_rest(&self, _tr: &'static Translator, ev: &'static Prob) -> R<()> {
        assign_event_once(&self.rest_event, ev);
        Ok(())
    }
}

fn listeners() -> Value {
    translator_listeners!(RestEngraver, "Rest_engraver";
        "rest" => listen_rest,
    )
}

impl TranslatorImpl for RestEngraver {
    fn class_name(&self) -> &'static str {
        "Rest_engraver"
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

    fn start_translation_timestep(&self, _tr: &'static Translator) -> R<()> {
        self.rest_event.set(None);
        self.rest.set(None);
        Ok(())
    }

    fn process_music(&self, tr: &'static Translator) -> R<()> {
        if let Some(rest_event) = self.rest_event.get()
            && self.rest.get().is_none()
        {
            let rest = make_item(tr, "Rest", rest_event.value())?.grob();
            self.rest.set(Some(rest));
            if let Some(p) = rest_event.get_property(sym!("pitch")).downcast::<Pitch>() {
                let mut pos = p.steps();
                let c0 = tr.get_property(sym!("middleCPosition"));
                if number::is_number(c0) {
                    pos += to_i32(c0);
                }

                rest.set_property(sym!("staff-position"), Value::int(pos as i64))?;
            }
        }
        Ok(())
    }
}

pub(crate) fn init() {
    add_translator("Rest_engraver", listeners(), RestEngraver::create);
}
