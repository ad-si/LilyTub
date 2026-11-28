//! Turns changes of tempoWholesPerMinute into MIDI tempo changes
//! (lily/tempo-performer.cc).

use std::any::Any;
use std::cell::Cell;

use lilypot_scheme::{R, Value, sym};

use crate::context::Context;
use crate::midi::audio::AudioTempo;
use crate::performer::announce;
use crate::prob::{Prob, assign_event_once};
use crate::rational::Rational;
use crate::scm::{is_rational, to_rational};
use crate::translator::{Translator, TranslatorImpl, add_translator};
use crate::translator_listeners;

pub struct TempoPerformer {
    tempo_ev: Cell<Option<&'static Prob>>,
    wpm: Cell<Rational>,
}

impl TempoPerformer {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(TempoPerformer { tempo_ev: Cell::new(None), wpm: Cell::new(-Rational::INFINITY) }))
    }

    fn listen_tempo_change(&self, _tr: &'static Translator, ev: &'static Prob) -> R<()> {
        assign_event_once(&self.tempo_ev, ev);
        Ok(())
    }
}

impl TranslatorImpl for TempoPerformer {
    fn class_name(&self) -> &'static str {
        "Tempo_performer"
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
        let property = tr.get_property(sym!("tempoWholesPerMinute"));
        let wpm = if is_rational(property) { to_rational(property) } else { self.wpm.get() };
        if wpm != self.wpm.get() {
            announce(tr, self.tempo_ev.get(), AudioTempo::new(wpm));
            self.wpm.set(wpm);
        }
        Ok(())
    }

    fn stop_translation_timestep(&self, _tr: &'static Translator) -> R<()> {
        self.tempo_ev.set(None);
        Ok(())
    }
}

fn listeners() -> Value {
    translator_listeners!(TempoPerformer, "Tempo_performer";
        "tempo_change" => listen_tempo_change,
    )
}

pub(crate) fn init() {
    add_translator("Tempo_performer", listeners(), TempoPerformer::create);
}
