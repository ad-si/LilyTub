//! lily/staff-collecting-engraver.cc

use std::any::Any;

use lilypot_scheme::{R, Value, sym};

use crate::context::Context;
use crate::engraver::{GrobInfo, lookup_acknowledger};
use crate::engraver_acknowledgers;
use crate::geometry::{Direction, START};
use crate::translator::{Translator, TranslatorImpl, add_translator};

pub struct StaffCollectingEngraver;

impl StaffCollectingEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(StaffCollectingEngraver))
    }

    fn acknowledge_staff_symbol(&self, tr: &'static Translator, gi: GrobInfo) -> R<()> {
        let mut staffs = tr.get_property(sym!("stavesFound"));
        staffs = Value::cons(gi.spanner_arg()?.self_scm(), staffs);

        tr.context().set_property(sym!("stavesFound"), staffs)
    }

    fn acknowledge_end_staff_symbol(&self, tr: &'static Translator, gi: GrobInfo) -> R<()> {
        let staffs = tr.get_property(sym!("stavesFound"));
        // `scm_delq`: a copy without the staff symbol.
        let staff = gi.spanner_arg()?.self_scm();
        let rest: Vec<Value> = staffs.iter().filter(|s| *s != staff).collect();

        tr.context().set_property(sym!("stavesFound"), Value::list(&rest))
    }
}

impl TranslatorImpl for StaffCollectingEngraver {
    fn class_name(&self) -> &'static str {
        "Staff_collecting_engraver"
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
        let table = if start_end == START {
            engraver_acknowledgers!(StaffCollectingEngraver, "Staff_collecting_engraver";
                "staff_symbol" => acknowledge_staff_symbol,
            )
        } else {
            engraver_acknowledgers!(StaffCollectingEngraver, "Staff_collecting_engraver";
                "staff_symbol" => acknowledge_end_staff_symbol,
            )
        };
        lookup_acknowledger(table, sym)
    }
}

pub(crate) fn init() {
    add_translator("Staff_collecting_engraver", Value::NIL, StaffCollectingEngraver::create);
}
