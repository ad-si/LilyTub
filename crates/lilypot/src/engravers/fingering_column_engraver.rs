//! lily/fingering-column-engraver.cc
//!
//! Finds potentially colliding scripts and puts them in a
//! `FingeringColumn`, which fixes the collisions.

use std::any::Any;
use std::cell::{Cell, RefCell};

use lilypot_scheme::{R, Value, sym};

use crate::context::Context;
use crate::engraver::{GrobInfo, lookup_acknowledger, make_item};
use crate::engraver_acknowledgers;
use crate::geometry::{CENTER, Direction, LEFT, RIGHT, START};
use crate::grob::{Grob, Item};
use crate::layout::{fingering_column, side_position_interface};
use crate::translator::{Translator, TranslatorImpl, add_translator};

pub struct FingeringColumnEngraver {
    /// By direction: left, right.
    fingering_columns: [Cell<Option<&'static Grob>>; 2],
    scripts: [RefCell<Vec<&'static Grob>>; 2],
    possibles: RefCell<Vec<&'static Grob>>,
}

fn index(d: Direction) -> usize {
    usize::from(d == RIGHT)
}

impl FingeringColumnEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(FingeringColumnEngraver {
            fingering_columns: [Cell::new(None), Cell::new(None)],
            scripts: [RefCell::new(Vec::new()), RefCell::new(Vec::new())],
            possibles: RefCell::new(Vec::new()),
        }))
    }

    fn acknowledge_finger(&self, _tr: &'static Translator, info: GrobInfo) -> R<()> {
        self.possibles.borrow_mut().push(info.item_arg()?.grob());
        Ok(())
    }
}

impl TranslatorImpl for FingeringColumnEngraver {
    fn class_name(&self) -> &'static str {
        "Fingering_column_engraver"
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
    fn get_acknowledger(&self, sym: Value, start_end: Direction) -> Value {
        if start_end != START {
            return Value::UNDEFINED;
        }
        let table = engraver_acknowledgers!(FingeringColumnEngraver, "Fingering_column_engraver";
            "finger" => acknowledge_finger,
        );
        lookup_acknowledger(table, sym)
    }

    fn stop_translation_timestep(&self, _tr: &'static Translator) -> R<()> {
        let possibles: Vec<&'static Grob> = self.possibles.borrow().clone();
        for item in possibles {
            if !Item::is_non_musical(item)? && side_position_interface::is_on_x_axis(item)? {
                let d = item.get_property_direction(sym!("direction"), CENTER)?;
                if d != CENTER {
                    self.scripts[index(d)].borrow_mut().push(item);
                } else {
                    item.warning("Cannot add a fingering without a direction.");
                }
            }
        }

        for d in [LEFT, RIGHT] {
            let column = &self.fingering_columns[index(d)];
            let scripts: Vec<&'static Grob> = std::mem::take(&mut *self.scripts[index(d)].borrow_mut());
            if scripts.len() < 2
                && let Some(fc) = column.get()
            {
                fc.suicide();
                column.set(None);
            }
            if let Some(fc) = column.get() {
                for &script in &scripts {
                    fingering_column::add_fingering(fc, script)?;
                }
            }
            column.set(None);
        }
        self.possibles.borrow_mut().clear();
        Ok(())
    }

    fn process_acknowledged(&self, tr: &'static Translator) -> R<()> {
        for d in [LEFT, RIGHT] {
            if self.possibles.borrow().len() > 1 && self.fingering_columns[index(d)].get().is_none() {
                let column = make_item(tr, "FingeringColumn", Value::NIL)?;
                self.fingering_columns[index(d)].set(Some(column.grob()));
            }
        }
        Ok(())
    }
}

pub(crate) fn init() {
    add_translator("Fingering_column_engraver", Value::NIL, FingeringColumnEngraver::create);
}
