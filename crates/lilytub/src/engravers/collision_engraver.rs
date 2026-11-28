//! lily/collision-engraver.cc

use std::any::Any;
use std::cell::{Cell, RefCell};

use lilytub_scheme::{R, Value, sym};

use crate::context::Context;
use crate::engraver::{GrobInfo, lookup_acknowledger, make_item};
use crate::engraver_acknowledgers;
use crate::geometry::{Direction, START};
use crate::grob::Item;
use crate::layout::{note_collision, note_column};
use crate::translator::{Translator, TranslatorImpl, add_translator};

pub struct CollisionEngraver {
    col: Cell<Option<Item>>,
    note_columns: RefCell<Vec<Item>>,
}

impl CollisionEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(CollisionEngraver { col: Cell::new(None), note_columns: RefCell::new(Vec::new()) }))
    }

    fn acknowledge_note_column(&self, _tr: &'static Translator, info: GrobInfo) -> R<()> {
        let item = info.item_arg()?;

        // Upstream wonders whether the Y axis should be checked too.
        if note_column::has_rests(item.grob())? || item.get_x_parent().is_some() {
            return Ok(());
        }

        if item.get_property_bool(sym!("ignore-collision"))? {
            return Ok(());
        }

        self.note_columns.borrow_mut().push(item);
        Ok(())
    }
}

impl TranslatorImpl for CollisionEngraver {
    fn class_name(&self) -> &'static str {
        "Collision_engraver"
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
        let table = engraver_acknowledgers!(CollisionEngraver, "Collision_engraver";
            "note_column" => acknowledge_note_column,
        );
        lookup_acknowledger(table, sym)
    }

    fn process_acknowledged(&self, tr: &'static Translator) -> R<()> {
        if self.col.get().is_some() || self.note_columns.borrow().len() < 2 {
            return Ok(());
        }
        let col = make_item(tr, "NoteCollision", Value::NIL)?;
        self.col.set(Some(col));

        let note_columns: Vec<Item> = self.note_columns.borrow().clone();
        for note_column in note_columns {
            note_collision::add_column(col.grob(), note_column.grob())?;
        }
        Ok(())
    }

    fn stop_translation_timestep(&self, _tr: &'static Translator) -> R<()> {
        self.col.set(None);
        self.note_columns.borrow_mut().clear();
        Ok(())
    }
}

pub(crate) fn init() {
    add_translator("Collision_engraver", Value::NIL, CollisionEngraver::create);
}
