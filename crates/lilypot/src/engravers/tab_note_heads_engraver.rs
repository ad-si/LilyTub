//! lily/tab-note-heads-engraver.cc

use std::any::Any;
use std::cell::RefCell;

use lilypot_scheme::{R, Value, apply, sym};

use crate::context::Context;
use crate::engraver::make_item;
use crate::layout::articulations::articulation_list;
use crate::prob::Prob;
use crate::translator::{Translator, TranslatorImpl, add_translator};
use crate::translator_listeners;

/// Makes (guitar-like) tablature notes.
pub struct TabNoteHeadsEngraver {
    note_events: RefCell<Vec<&'static Prob>>,
    tabstring_events: RefCell<Vec<&'static Prob>>,
    fingering_events: RefCell<Vec<&'static Prob>>,
}

impl TabNoteHeadsEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(TabNoteHeadsEngraver {
            note_events: RefCell::new(Vec::new()),
            tabstring_events: RefCell::new(Vec::new()),
            fingering_events: RefCell::new(Vec::new()),
        }))
    }

    fn listen_note(&self, _tr: &'static Translator, ev: &'static Prob) -> R<()> {
        self.note_events.borrow_mut().push(ev);
        Ok(())
    }

    fn listen_string_number(&self, _tr: &'static Translator, ev: &'static Prob) -> R<()> {
        self.tabstring_events.borrow_mut().push(ev);
        Ok(())
    }

    fn listen_fingering(&self, _tr: &'static Translator, ev: &'static Prob) -> R<()> {
        self.fingering_events.borrow_mut().push(ev);
        Ok(())
    }
}

fn listeners() -> Value {
    translator_listeners!(TabNoteHeadsEngraver, "Tab_note_heads_engraver";
        "note" => listen_note,
        "string_number" => listen_string_number,
        "fingering" => listen_fingering,
    )
}

impl TranslatorImpl for TabNoteHeadsEngraver {
    fn class_name(&self) -> &'static str {
        "Tab_note_heads_engraver"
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
        let note_events: Vec<&'static Prob> = self.note_events.borrow().clone();
        let tab_strings = articulation_list(&note_events, &self.tabstring_events.borrow(), "string-number-event");
        let defined_fingers = articulation_list(&note_events, &self.fingering_events.borrow(), "fingering-event");
        let tab_notes = Value::list(&note_events.iter().map(|ev| ev.value()).collect::<Vec<_>>());
        let proc = tr.get_property(sym!("noteToFretFunction"));
        let context = tr.context().value();
        let mut string_fret_finger = Value::NIL;
        if proc.is_procedure() {
            string_fret_finger = apply(proc, &[context, tab_notes, Value::list(&[tab_strings, defined_fingers])])?;
        }
        let fret_procedure = tr.get_property(sym!("tablatureFormat"));
        let staff_line_procedure = tr.get_property(sym!("tabStaffLineLayoutFunction"));
        // `scm_ilength` is -1 for anything but a proper list, which the
        // cast to `vsize` makes the largest count; walking the list then
        // fails where it stops being one.
        let fret_count = string_fret_finger.list_len().unwrap_or(usize::MAX);
        let length_changed = note_events.len() != fret_count;

        if !string_fret_finger.is_nil() {
            let mut rest = string_fret_finger;
            for i in 0..fret_count {
                let note_entry = rest.car()?;
                rest = rest.cdr()?;
                let string_number = note_entry.car()?;
                if string_number != Value::FALSE {
                    let fret = note_entry.cdr()?.car()?;
                    let fret_label = apply(fret_procedure, &[context, string_number, fret])?;
                    let index = if length_changed { 0 } else { i };
                    // Upstream indexes the note events unchecked.
                    let Some(note_event) = note_events.get(index) else {
                        return lilypot_scheme::error::misc(
                            "Tab_note_heads_engraver::process_music",
                            "noteToFretFunction returned frets without any note: GNU LilyPond reads past the end of a vector",
                            &[],
                        );
                    };
                    let note = make_item(tr, "TabNoteHead", note_event.value())?;
                    note.set_property(sym!("text"), fret_label)?;
                    let staff_position = apply(staff_line_procedure, &[context, string_number])?;
                    note.set_property(sym!("staff-position"), staff_position)?;
                }
            }
        }
        Ok(())
    }

    fn stop_translation_timestep(&self, _tr: &'static Translator) -> R<()> {
        self.note_events.borrow_mut().clear();
        self.tabstring_events.borrow_mut().clear();
        self.fingering_events.borrow_mut().clear();
        Ok(())
    }
}

pub(crate) fn init() {
    add_translator("Tab_note_heads_engraver", listeners(), TabNoteHeadsEngraver::create);
}
