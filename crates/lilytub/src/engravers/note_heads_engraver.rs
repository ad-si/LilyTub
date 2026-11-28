//! lily/note-heads-engraver.cc

use std::any::Any;
use std::cell::RefCell;

use lilytub_scheme::value::Vector;
use lilytub_scheme::{R, Value, apply, number, sym};

use crate::context::Context;
use crate::engraver::make_item;
use crate::pitch::Pitch;
use crate::prob::Prob;
use crate::scm::{to_bool, to_i32};
use crate::translator::{Translator, TranslatorImpl, add_translator};
use crate::translator_listeners;

pub struct NoteHeadsEngraver {
    note_evs: RefCell<Vec<&'static Prob>>,
}

impl NoteHeadsEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(NoteHeadsEngraver { note_evs: RefCell::new(Vec::new()) }))
    }

    fn listen_note(&self, _tr: &'static Translator, ev: &'static Prob) -> R<()> {
        self.note_evs.borrow_mut().push(ev);
        Ok(())
    }
}

fn listeners() -> Value {
    translator_listeners!(NoteHeadsEngraver, "Note_heads_engraver";
        "note" => listen_note,
    )
}

impl TranslatorImpl for NoteHeadsEngraver {
    fn class_name(&self) -> &'static str {
        "Note_heads_engraver"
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
        let c0 = tr.get_property(sym!("middleCPosition"));
        let layout_proc = tr.get_property(sym!("staffLineLayoutFunction"));
        let note_evs: Vec<&'static Prob> = self.note_evs.borrow().clone();
        for ev in note_evs {
            let pitch_approximate = to_bool(ev.get_property(sym!("pitch-approximate")));
            let note = make_item(tr, if pitch_approximate { "ApproximatePitchNoteHead" } else { "NoteHead" }, ev.value())?;

            let pitch = ev.get_property(sym!("pitch"));
            let pit = pitch.downcast::<Pitch>();
            let mut pos = match pit {
                None => 0,
                Some(_) if layout_proc.is_procedure() => to_i32(apply(layout_proc, &[pitch])?),
                Some(pit) => pit.steps(),
            };
            if number::is_number(c0) {
                pos += to_i32(c0);
            }
            note.set_property(sym!("staff-position"), Value::int(pos as i64))?;

            // Shape note heads change on the step of the scale.
            let shape_vector = tr.get_property(sym!("shapeNoteStyles"));
            if let Some(shapes) = shape_vector.get::<Vector>() {
                let tonic = tr.get_property(sym!("tonic")).downcast::<Pitch>().copied().unwrap_or_default();
                // Upstream dereferences the pitch here without checking.
                let Some(pit) = pit else {
                    return lilytub_scheme::error::misc("Note_heads_engraver", "shape note head for a note without pitch", &[]);
                };
                let delta = (pit.notename() - tonic.notename() + 7).rem_euclid(7) as usize;
                if shapes.len() > delta && shapes.get(delta).is_symbol() {
                    note.set_property(sym!("style"), shapes.get(delta))?;
                }
            }
        }
        Ok(())
    }

    fn stop_translation_timestep(&self, _tr: &'static Translator) -> R<()> {
        self.note_evs.borrow_mut().clear();
        Ok(())
    }
}

pub(crate) fn init() {
    add_translator("Note_heads_engraver", listeners(), NoteHeadsEngraver::create);
}
