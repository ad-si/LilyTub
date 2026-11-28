//! lily/drum-note-engraver.cc

use std::any::Any;
use std::cell::RefCell;

use lilypot_scheme::hashtable::{Mode, as_table, table_ref};
use lilypot_scheme::{R, Value, sym, write_string};

use crate::context::Context;
use crate::engraver::{GrobInfo, lookup_acknowledger, make_item};
use crate::engraver_acknowledgers;
use crate::engravers::script_engraver::make_script_from_event;
use crate::general::assoc;
use crate::geometry::{CENTER, Direction, START};
use crate::grob::Item;
use crate::layout::side_position_interface;
use crate::prob::Prob;
use crate::scm::is_integer;
use crate::translator::{Translator, TranslatorImpl, add_translator};
use crate::translator_listeners;

pub struct DrumNotesEngraver {
    scripts: RefCell<Vec<Item>>,
    events: RefCell<Vec<&'static Prob>>,
}

impl DrumNotesEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(DrumNotesEngraver { scripts: RefCell::new(Vec::new()), events: RefCell::new(Vec::new()) }))
    }

    fn listen_note(&self, _tr: &'static Translator, ev: &'static Prob) -> R<()> {
        self.events.borrow_mut().push(ev);
        Ok(())
    }

    fn acknowledge_stem(&self, _tr: &'static Translator, inf: GrobInfo) -> R<()> {
        let scripts: Vec<Item> = self.scripts.borrow().clone();
        for e in scripts {
            if e.get_property_direction(sym!("side-relative-direction"), CENTER)? != CENTER {
                e.set_object(sym!("direction-source"), inf.grob().self_scm());
            }

            side_position_interface::add_support(e.grob(), inf.grob())?;
        }
        Ok(())
    }

    fn acknowledge_note_column(&self, _tr: &'static Translator, inf: GrobInfo) -> R<()> {
        inf.item_arg()?;
        let scripts: Vec<Item> = self.scripts.borrow().clone();
        for e in scripts {
            if e.get_x_parent().is_none() && side_position_interface::is_on_y_axis(e.grob())? {
                e.set_x_parent(Some(inf.grob()));
            }

            side_position_interface::add_support(e.grob(), inf.grob())?;
        }
        Ok(())
    }
}

fn listeners() -> Value {
    translator_listeners!(DrumNotesEngraver, "Drum_notes_engraver";
        "note" => listen_note,
    )
}

impl TranslatorImpl for DrumNotesEngraver {
    fn class_name(&self) -> &'static str {
        "Drum_notes_engraver"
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
    fn get_acknowledger(&self, sym: Value, start_end: Direction) -> Value {
        if start_end != START {
            return Value::UNDEFINED;
        }
        let table = engraver_acknowledgers!(DrumNotesEngraver, "Drum_notes_engraver";
            "stem" => acknowledge_stem,
            "note_column" => acknowledge_note_column,
        );
        lookup_acknowledger(table, sym)
    }

    fn process_music(&self, tr: &'static Translator) -> R<()> {
        if self.events.borrow().is_empty() {
            return Ok(());
        }

        let tab = tr.get_property(sym!("drumStyleTable"));
        let events: Vec<&'static Prob> = self.events.borrow().clone();
        for ev in events {
            let note = make_item(tr, "NoteHead", ev.value())?;

            let drum_type = ev.get_property(sym!("drum-type"));

            let mut defn = Value::NIL;

            if as_table(tab).is_some() {
                defn = table_ref(tab, drum_type, Mode::Eq).unwrap_or(Value::NIL);
            }

            if defn.is_pair() {
                let pos = defn.cdr()?.cdr()?.car()?;
                let style = defn.car()?;
                let mut script = defn.cdr()?.car()?;

                if is_integer(pos) {
                    note.set_property(sym!("staff-position"), pos)?;
                }
                if style.is_symbol() {
                    note.set_property(sym!("style"), style)?;
                }

                let mut dir = Value::NIL;
                if let Some(pair) = script.as_pair() {
                    dir = pair.cdr();
                    script = pair.car();
                }

                if script.is_true() {
                    // Error out if the script doesn't exist.
                    if assoc(script, tr.context().get_property(sym!("scriptDefinitions"))).is_none() {
                        ev.origin().error(&format!("unrecognised percussion sign: \"{}\"", write_string(script)));
                    }

                    let p = make_item(tr, "Script", ev.value())?;
                    make_script_from_event(p.grob(), tr.context(), script, 0)?;
                    if Direction::is_scm(dir) {
                        p.set_property(sym!("direction"), dir)?;
                    }
                    p.set_y_parent(Some(note.grob()));
                    side_position_interface::add_support(p.grob(), note.grob())?;
                    self.scripts.borrow_mut().push(p);
                }
            }
        }
        Ok(())
    }

    fn stop_translation_timestep(&self, _tr: &'static Translator) -> R<()> {
        self.scripts.borrow_mut().clear();
        self.events.borrow_mut().clear();
        Ok(())
    }
}

pub(crate) fn init() {
    add_translator("Drum_notes_engraver", listeners(), DrumNotesEngraver::create);
}
