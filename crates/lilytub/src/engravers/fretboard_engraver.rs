//! lily/fretboard-engraver.cc

use std::any::Any;
use std::cell::{Cell, RefCell};

use lilytub_scheme::{R, Value, apply, equal, sym};

use crate::context::Context;
use crate::engraver::make_item;
use crate::grob::Item;
use crate::layout::articulations::articulation_list;
use crate::prob::Prob;
use crate::scm::to_bool;
use crate::translator::{Translator, TranslatorImpl, add_translator};
use crate::translator_listeners;

/// Makes a fret diagram from the notes of a time step.
pub struct FretboardEngraver {
    fret_board: Cell<Option<Item>>,

    note_events: RefCell<Vec<&'static Prob>>,
    tabstring_events: RefCell<Vec<&'static Prob>>,
    fingering_events: RefCell<Vec<&'static Prob>>,

    last_placements: Cell<Value>,
}

impl FretboardEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(FretboardEngraver {
            fret_board: Cell::new(None),
            note_events: RefCell::new(Vec::new()),
            tabstring_events: RefCell::new(Vec::new()),
            fingering_events: RefCell::new(Vec::new()),
            last_placements: Cell::new(Value::FALSE),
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
    translator_listeners!(FretboardEngraver, "Fretboard_engraver";
        "note" => listen_note,
        "string_number" => listen_string_number,
        "fingering" => listen_fingering,
    )
}

impl TranslatorImpl for FretboardEngraver {
    fn class_name(&self) -> &'static str {
        "Fretboard_engraver"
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
        if note_events.is_empty() {
            return Ok(());
        }

        let tab_strings = articulation_list(&note_events, &self.tabstring_events.borrow(), "string-number-event");
        let fingers = articulation_list(&note_events, &self.fingering_events.borrow(), "fingering-event");
        let fret_board = make_item(tr, "FretBoard", note_events[0].value())?;
        self.fret_board.set(Some(fret_board));
        let fret_notes = Value::list_from_iter(note_events.iter().map(|ev| ev.value()));
        let proc = tr.get_property(sym!("noteToFretFunction"));
        if proc.is_procedure() {
            apply(proc, &[tr.context().value(), fret_notes, Value::list(&[tab_strings, fingers]), fret_board.self_scm()])?;
        }
        let changes = tr.get_property(sym!("chordChanges"));
        let placements = fret_board.get_property(sym!("dot-placement-list"))?;
        if to_bool(changes) && equal(self.last_placements.get(), placements) {
            fret_board.set_property(sym!("begin-of-line-visible"), Value::TRUE)?;
        }

        self.last_placements.set(placements);
        Ok(())
    }

    fn stop_translation_timestep(&self, _tr: &'static Translator) -> R<()> {
        self.fret_board.set(None);
        self.note_events.borrow_mut().clear();
        self.tabstring_events.borrow_mut().clear();
        self.fingering_events.borrow_mut().clear();
        Ok(())
    }
}

pub(crate) fn init() {
    add_translator("Fretboard_engraver", listeners(), FretboardEngraver::create);
}
