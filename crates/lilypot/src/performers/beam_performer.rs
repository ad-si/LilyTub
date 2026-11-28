//! Tells the lyrics about beams: a manual beam is a melisma
//! (lily/beam-performer.cc).

use std::any::Any;

use lilypot_scheme::{R, Value, sym};

use crate::context::Context;
use crate::prob::Prob;
use crate::scm::to_bool;
use crate::span_event_listener::SpanEventListener;
use crate::translator::{Translator, TranslatorImpl, add_translator};
use crate::translator_listeners;

pub struct BeamPerformer {
    beam_listener: SpanEventListener,
}

impl BeamPerformer {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(BeamPerformer { beam_listener: SpanEventListener::last() }))
    }

    fn set_melisma(&self, tr: &'static Translator, ml: bool) -> R<()> {
        if !to_bool(tr.get_property(sym!("autoBeaming"))) {
            tr.context().set_property(sym!("beamMelismaBusy"), Value::bool(ml))?;
        }
        Ok(())
    }

    fn listen_beam(&self, _tr: &'static Translator, ev: &'static Prob) -> R<()> {
        self.beam_listener.listen(ev);
        Ok(())
    }
}

impl TranslatorImpl for BeamPerformer {
    fn class_name(&self) -> &'static str {
        "Beam_performer"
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
        if self.beam_listener.get_start().is_some() {
            self.set_melisma(tr, true)
        } else if self.beam_listener.get_stop().is_some() {
            self.set_melisma(tr, false)
        } else {
            Ok(())
        }
    }

    fn start_translation_timestep(&self, _tr: &'static Translator) -> R<()> {
        self.beam_listener.reset();
        Ok(())
    }
}

fn listeners() -> Value {
    translator_listeners!(BeamPerformer, "Beam_performer";
        "beam" => listen_beam,
    )
}

pub(crate) fn init() {
    add_translator("Beam_performer", listeners(), BeamPerformer::create);
}
