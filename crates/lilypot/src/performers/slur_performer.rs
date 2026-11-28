//! Tells the lyrics about slurs: a slur is a melisma
//! (lily/slur-performer.cc).

use std::any::Any;

use lilypot_scheme::{R, Value, sym};

use crate::context::Context;
use crate::prob::Prob;
use crate::span_event_listener::SpanEventListener;
use crate::translator::{Translator, TranslatorImpl, add_translator};
use crate::translator_listeners;

pub struct SlurPerformer {
    slur_listener: SpanEventListener,
}

impl SlurPerformer {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(SlurPerformer { slur_listener: SpanEventListener::last() }))
    }

    fn set_melisma(&self, tr: &'static Translator, ml: bool) -> R<()> {
        tr.context().set_property(sym!("slurMelismaBusy"), Value::bool(ml))
    }

    fn listen_slur(&self, _tr: &'static Translator, ev: &'static Prob) -> R<()> {
        self.slur_listener.listen(ev);
        Ok(())
    }
}

impl TranslatorImpl for SlurPerformer {
    fn class_name(&self) -> &'static str {
        "Slur_performer"
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn is_layout(&self) -> bool {
        false
    }
    fn is_performer(&self) -> bool {
        true
    }
    fn listener_list(&self) -> Value {
        listeners()
    }

    fn process_music(&self, tr: &'static Translator) -> R<()> {
        if self.slur_listener.get_start().is_some() {
            self.set_melisma(tr, true)
        } else if self.slur_listener.get_stop().is_some() {
            self.set_melisma(tr, false)
        } else {
            Ok(())
        }
    }

    fn start_translation_timestep(&self, _tr: &'static Translator) -> R<()> {
        self.slur_listener.reset();
        Ok(())
    }
}

fn listeners() -> Value {
    translator_listeners!(SlurPerformer, "Slur_performer";
        "slur" => listen_slur,
    )
}

pub(crate) fn init() {
    add_translator("Slur_performer", listeners(), SlurPerformer::create);
}
