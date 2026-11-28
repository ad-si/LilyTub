//! Plays drum notes (lily/drum-note-performer.cc).

use std::any::Any;
use std::cell::RefCell;

use lilytub_scheme::hashtable::{self, Mode};
use lilytub_scheme::{R, Value, apply, sym};

use crate::context::Context;
use crate::midi::audio::AudioNote;
use crate::moment::Moment;
use crate::performer::announce;
use crate::pitch::Pitch;
use crate::prob::{Prob, as_stream_event};
use crate::translator::{Translator, TranslatorImpl, add_translator, get_event_length_at};
use crate::translator_listeners;

use super::int_or;

pub struct DrumNotePerformer {
    note_evs: RefCell<Vec<&'static Prob>>,
    script_evs: RefCell<Vec<&'static Prob>>,
}

impl DrumNotePerformer {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(DrumNotePerformer { note_evs: RefCell::new(Vec::new()), script_evs: RefCell::new(Vec::new()) }))
    }

    fn listen_note(&self, _tr: &'static Translator, ev: &'static Prob) -> R<()> {
        self.note_evs.borrow_mut().push(ev);
        Ok(())
    }

    fn listen_tie(&self, _tr: &'static Translator, ev: &'static Prob) -> R<()> {
        self.script_evs.borrow_mut().push(ev);
        Ok(())
    }

    fn listen_articulation(&self, _tr: &'static Translator, ev: &'static Prob) -> R<()> {
        self.script_evs.borrow_mut().push(ev);
        Ok(())
    }
}

impl TranslatorImpl for DrumNotePerformer {
    fn class_name(&self) -> &'static str {
        "Drum_note_performer"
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
        let tab = tr.get_property(sym!("drumPitchTable"));

        // Quirk: unlike Note_performer, this takes the notes from the
        // back, so the notes of a chord are announced in reverse order.
        loop {
            let Some(n) = self.note_evs.borrow_mut().pop() else { break };
            let drum_type = n.get_property(sym!("drum-type"));
            let mut defn = Value::NIL;
            if drum_type.is_symbol() && hashtable::as_table(tab).is_some() {
                defn = hashtable::table_ref(tab, drum_type, Mode::Eq).unwrap_or(Value::NIL);
            }

            if let Some(pit) = defn.downcast::<Pitch>() {
                let mut articulations = n.get_property(sym!("articulations"));
                let mut tie_event = false;
                let mut len = get_event_length_at(n, tr.now_mom());
                let mut velocity = 0;

                for script in self.script_evs.borrow().iter().rev() {
                    articulations = Value::cons(script.value(), articulations);
                }

                for s in articulations.iter() {
                    let Some(ev) = as_stream_event(s) else { continue };
                    if ev.in_event_class(sym!("tie-event")) {
                        tie_event = true;
                    }
                    let f = ev.get_property(sym!("midi-length"));
                    if f.is_procedure() {
                        len = Moment::from_value(apply(f, &[len.to_value(), tr.context().value()])?, len);
                    }
                    velocity += int_or(ev.get_property(sym!("midi-extra-velocity")), 0);
                }

                announce(tr, Some(n), AudioNote::new(*pit, len, tie_event, Pitch::new(0, 0, crate::rational::Rational::ZERO), velocity));
            }
        }
        Ok(())
    }

    fn stop_translation_timestep(&self, _tr: &'static Translator) -> R<()> {
        self.note_evs.borrow_mut().clear();
        self.script_evs.borrow_mut().clear();
        Ok(())
    }
}

fn listeners() -> Value {
    translator_listeners!(DrumNotePerformer, "Drum_note_performer";
        "note" => listen_note,
        "tie" => listen_tie,
        "articulation" => listen_articulation,
    )
}

pub(crate) fn init() {
    add_translator("Drum_note_performer", listeners(), DrumNotePerformer::create);
}
