//! lily/tab-staff-symbol-engraver.cc

use std::any::Any;

use lilytub_scheme::{R, Value, sym};

use crate::context::Context;
use crate::engraver::{GrobInfo, lookup_acknowledger};
use crate::engraver_acknowledgers;
use crate::geometry::{Direction, START};
use crate::translator::{Translator, TranslatorImpl, add_translator};

pub struct TabStaffSymbolEngraver;

impl TabStaffSymbolEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(TabStaffSymbolEngraver))
    }

    fn acknowledge_staff_symbol(&self, tr: &'static Translator, gi: GrobInfo) -> R<()> {
        let staff_symbol = gi.spanner_arg()?;
        // `scm_ilength`: only a proper list has a length.
        if let Some(k) = tr.get_property(sym!("stringTunings")).list_len() {
            staff_symbol.set_property(sym!("line-count"), Value::int(k as i64))?;
        }
        Ok(())
    }
}

impl TranslatorImpl for TabStaffSymbolEngraver {
    fn class_name(&self) -> &'static str {
        "Tab_staff_symbol_engraver"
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
        let table = engraver_acknowledgers!(TabStaffSymbolEngraver, "Tab_staff_symbol_engraver";
            "staff_symbol" => acknowledge_staff_symbol,
        );
        lookup_acknowledger(table, sym)
    }
}

pub(crate) fn init() {
    add_translator("Tab_staff_symbol_engraver", Value::NIL, TabStaffSymbolEngraver::create);
}
