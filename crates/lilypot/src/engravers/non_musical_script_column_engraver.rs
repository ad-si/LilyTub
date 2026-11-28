//! lily/non-musical-script-column-engraver.cc

use std::any::Any;
use std::cell::{Cell, RefCell};

use lilypot_scheme::{R, Value, sym};

use crate::context::Context;
use crate::engraver::{GrobInfo, lookup_acknowledger, make_item};
use crate::engraver_acknowledgers;
use crate::geometry::{Direction, START};
use crate::grob::Item;
use crate::layout::{script_column, side_position_interface};
use crate::translator::{Translator, TranslatorImpl, add_translator};

/// Finds potentially colliding scripts, and puts them in a ScriptColumn
/// that will fix the collisions.
pub struct NonMusicalScriptColumnEngraver {
    script_column: Cell<Option<Item>>,
    scripts: RefCell<Vec<Item>>,
}

impl NonMusicalScriptColumnEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(NonMusicalScriptColumnEngraver { script_column: Cell::new(None), scripts: RefCell::new(Vec::new()) }))
    }

    fn acknowledge_script(&self, _tr: &'static Translator, inf: GrobInfo) -> R<()> {
        if let Some(it) = inf.item()
            && Item::is_non_musical(it.grob())?
        {
            self.scripts.borrow_mut().push(it);
        }
        Ok(())
    }
}

impl TranslatorImpl for NonMusicalScriptColumnEngraver {
    fn class_name(&self) -> &'static str {
        "Non_musical_script_column_engraver"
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
        let table = engraver_acknowledgers!(NonMusicalScriptColumnEngraver, "Non_musical_script_column_engraver";
            "script" => acknowledge_script,
        );
        lookup_acknowledger(table, sym)
    }

    fn stop_translation_timestep(&self, _tr: &'static Translator) -> R<()> {
        if let Some(script_column) = self.script_column.get() {
            let scripts: Vec<Item> = self.scripts.borrow().clone();
            for scr in scripts {
                if scr.is_live() && side_position_interface::is_on_y_axis(scr.grob())? {
                    script_column::add_side_positioned(script_column.grob(), scr.grob())?;
                }
            }
            self.script_column.set(None);
        }
        self.scripts.borrow_mut().clear();
        Ok(())
    }

    fn process_acknowledged(&self, tr: &'static Translator) -> R<()> {
        if self.script_column.get().is_none() && self.scripts.borrow().len() > 1 {
            let cause = self.scripts.borrow()[0].self_scm();
            let script_column = make_item(tr, "ScriptColumn", cause)?;
            self.script_column.set(Some(script_column));
            script_column.set_property(sym!("non-musical"), Value::TRUE)?;
        }
        Ok(())
    }
}

pub(crate) fn init() {
    add_translator("Non_musical_script_column_engraver", Value::NIL, NonMusicalScriptColumnEngraver::create);
}
