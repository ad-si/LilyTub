//! lily/script-row-engraver.cc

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

/// Finds potentially colliding scripts, and puts them in a ScriptRow.
pub struct ScriptRowEngraver {
    script_row: Cell<Option<Item>>,
    scripts: RefCell<Vec<Item>>,
}

impl ScriptRowEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(ScriptRowEngraver { script_row: Cell::new(None), scripts: RefCell::new(Vec::new()) }))
    }

    fn acknowledge_side_position(&self, _tr: &'static Translator, inf: GrobInfo) -> R<()> {
        if let Some(it) = inf.item()
            && !Item::is_non_musical(it.grob())?
        {
            self.scripts.borrow_mut().push(it);
        }
        Ok(())
    }

    fn acknowledge_accidental_placement(&self, _tr: &'static Translator, inf: GrobInfo) -> R<()> {
        self.scripts.borrow_mut().push(inf.item_arg()?);
        Ok(())
    }
}

impl TranslatorImpl for ScriptRowEngraver {
    fn class_name(&self) -> &'static str {
        "Script_row_engraver"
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
        let table = engraver_acknowledgers!(ScriptRowEngraver, "Script_row_engraver";
            "accidental_placement" => acknowledge_accidental_placement,
            "side_position" => acknowledge_side_position,
        );
        lookup_acknowledger(table, sym)
    }

    fn stop_translation_timestep(&self, _tr: &'static Translator) -> R<()> {
        if let Some(script_row) = self.script_row.get() {
            let scripts: Vec<Item> = self.scripts.borrow().clone();
            for scr in scripts {
                if scr.internal_has_interface(sym!("accidental-placement-interface")) || side_position_interface::is_on_x_axis(scr.grob())?
                {
                    script_column::add_side_positioned(script_row.grob(), scr.grob())?;
                }
            }
            self.script_row.set(None);
        }

        self.scripts.borrow_mut().clear();
        Ok(())
    }

    fn process_acknowledged(&self, tr: &'static Translator) -> R<()> {
        if self.script_row.get().is_none() && self.scripts.borrow().len() > 1 {
            let cause = self.scripts.borrow()[0].self_scm();
            self.script_row.set(Some(make_item(tr, "ScriptRow", cause)?));
        }
        Ok(())
    }
}

pub(crate) fn init() {
    add_translator("Script_row_engraver", Value::NIL, ScriptRowEngraver::create);
}
