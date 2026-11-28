//! Turns note events into audio notes (lily/note-performer.cc).

use std::any::Any;
use std::cell::{Cell, RefCell};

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

pub struct NotePerformer {
    note_evs: RefCell<Vec<&'static Prob>>,
    script_evs: RefCell<Vec<&'static Prob>>,
    notes: RefCell<Vec<&'static AudioNote>>,
    last_notes: RefCell<Vec<&'static AudioNote>>,
    last_start: Cell<Moment>,
}

impl NotePerformer {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(NotePerformer {
            note_evs: RefCell::new(Vec::new()),
            script_evs: RefCell::new(Vec::new()),
            notes: RefCell::new(Vec::new()),
            last_notes: RefCell::new(Vec::new()),
            last_start: Cell::new(Moment::ZERO),
        }))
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

    fn listen_breathing(&self, tr: &'static Translator, ev: &'static Prob) -> R<()> {
        // Shorten previous note if needed.
        let f = ev.get_property(sym!("midi-length"));
        if !f.is_procedure() {
            return Ok(());
        }
        let last_notes = self.last_notes.borrow().clone();
        for last_note in last_notes {
            // Pass midi-length the available time since the last note
            // started, including any intervening rests.  It returns how
            // much is left for the note.
            let Some(column) = last_note.item.get_column() else { continue };
            let start = column.when();
            let available = tr.now_mom() - start;
            let mut len = Moment::from_value(apply(f, &[available.to_value(), tr.context().value()])?, available);
            // Take time from the first note of the tie, since it has all
            // the length.
            let tie_head = last_note.tie_head();
            let Some(head_column) = tie_head.item.get_column() else { continue };
            len += start - head_column.when();
            if len < tie_head.length_mom.get() {
                tie_head.length_mom.set(len);
            }
        }
        Ok(())
    }
}

impl TranslatorImpl for NotePerformer {
    fn class_name(&self) -> &'static str {
        "Note_performer"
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
        if self.note_evs.borrow().is_empty() {
            return Ok(());
        }

        let transposing = tr.get_property(sym!("instrumentTransposition")).downcast::<Pitch>().copied().unwrap_or_default();

        let note_evs = self.note_evs.borrow().clone();
        let script_evs = self.script_evs.borrow().clone();
        for n in note_evs {
            let Some(pitp) = n.get_property(sym!("pitch")).downcast::<Pitch>() else { continue };
            let mut articulations = n.get_property(sym!("articulations"));
            let mut tie_event = false;
            let mut len = get_event_length_at(n, tr.now_mom());
            let mut velocity = 0;

            for script in script_evs.iter().rev() {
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

            let note = announce(tr, Some(n), AudioNote::new(*pitp, len, tie_event, transposing, velocity));
            self.notes.borrow_mut().push(note);

            // Grace notes shorten the previous non-grace note.  If it was
            // part of a tie, shorten the first note in the tie.
            let now = tr.now_mom();
            if !now.grace_part.is_zero() && self.last_start.get().grace_part.is_zero() {
                for last_note in self.last_notes.borrow().iter() {
                    let tie_head = last_note.tie_head();
                    let Some(column) = tie_head.item.get_column() else { continue };
                    let start = column.when();
                    // Shorten the note if it would overlap.  It might not
                    // if there's a rest in between.
                    if start + tie_head.length_mom.get() > now {
                        tie_head.length_mom.set(now - start);
                    }
                }
            }
        }
        Ok(())
    }

    fn stop_translation_timestep(&self, tr: &'static Translator) -> R<()> {
        if !self.note_evs.borrow().is_empty() {
            *self.last_notes.borrow_mut() = self.notes.borrow().clone();
            self.last_start.set(tr.now_mom());
        }

        self.notes.borrow_mut().clear();
        self.note_evs.borrow_mut().clear();
        self.script_evs.borrow_mut().clear();
        Ok(())
    }
}

fn listeners() -> Value {
    translator_listeners!(NotePerformer, "Note_performer";
        "note" => listen_note,
        "breathing" => listen_breathing,
        "tie" => listen_tie,
        "articulation" => listen_articulation,
    )
}

pub(crate) fn init() {
    add_translator("Note_performer", listeners(), NotePerformer::create);
}
