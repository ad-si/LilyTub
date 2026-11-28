//! lily/concurrent-hairpin-engraver.cc

use std::any::Any;
use std::cell::RefCell;

use lilytub_scheme::{R, Value, sym};

use crate::context::Context;
use crate::engraver::{GrobInfo, lookup_acknowledger};
use crate::engraver_acknowledgers;
use crate::geometry::{Direction, START};
use crate::grob::{Grob, pointer_group_interface};
use crate::translator::{Translator, TranslatorImpl, add_translator};

pub struct ConcurrentHairpinEngraver {
    arriving_hairpins: RefCell<Vec<&'static Grob>>,
    departing_hairpins: RefCell<Vec<&'static Grob>>,
    hairpins_hanging_out: RefCell<Vec<&'static Grob>>,
}

impl ConcurrentHairpinEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(ConcurrentHairpinEngraver {
            arriving_hairpins: RefCell::new(Vec::new()),
            departing_hairpins: RefCell::new(Vec::new()),
            hairpins_hanging_out: RefCell::new(Vec::new()),
        }))
    }

    fn acknowledge_hairpin(&self, _tr: &'static Translator, info: GrobInfo) -> R<()> {
        self.arriving_hairpins.borrow_mut().push(info.grob());
        Ok(())
    }

    fn acknowledge_end_hairpin(&self, _tr: &'static Translator, info: GrobInfo) -> R<()> {
        self.departing_hairpins.borrow_mut().push(info.grob());
        Ok(())
    }
}

impl TranslatorImpl for ConcurrentHairpinEngraver {
    fn class_name(&self) -> &'static str {
        "Concurrent_hairpin_engraver"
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
            engraver_acknowledgers!(ConcurrentHairpinEngraver, "Concurrent_hairpin_engraver";
                "hairpin" => acknowledge_hairpin,
            )
        } else {
            engraver_acknowledgers!(ConcurrentHairpinEngraver, "Concurrent_hairpin_engraver";
                "hairpin" => acknowledge_end_hairpin,
            )
        };
        lookup_acknowledger(table, sym)
    }

    fn stop_translation_timestep(&self, _tr: &'static Translator) -> R<()> {
        let arriving: Vec<&'static Grob> = std::mem::take(&mut *self.arriving_hairpins.borrow_mut());
        let departing: Vec<&'static Grob> = std::mem::take(&mut *self.departing_hairpins.borrow_mut());
        {
            let mut hanging_out = self.hairpins_hanging_out.borrow_mut();
            for departing_hairpin in &departing {
                if let Some(j) = hanging_out.iter().position(|h| std::ptr::eq(*h, *departing_hairpin)) {
                    hanging_out.remove(j);
                }
            }
        }
        let hanging_out: Vec<&'static Grob> = self.hairpins_hanging_out.borrow().clone();
        let concurrent_hairpins = sym!("concurrent-hairpins");
        for (i, first) in arriving.iter().enumerate() {
            for second in &arriving[i + 1..] {
                pointer_group_interface::add_grob(first, concurrent_hairpins, second)?;
                pointer_group_interface::add_grob(second, concurrent_hairpins, first)?;
            }
        }

        for arriving_hairpin in &arriving {
            for hanging in &hanging_out {
                pointer_group_interface::add_grob(arriving_hairpin, concurrent_hairpins, hanging)?;
                pointer_group_interface::add_grob(hanging, concurrent_hairpins, arriving_hairpin)?;
            }
        }
        self.hairpins_hanging_out.borrow_mut().extend(arriving);
        Ok(())
    }

    fn finalize(&self, _tr: &'static Translator) -> R<()> {
        self.hairpins_hanging_out.borrow_mut().clear();
        Ok(())
    }
}

pub(crate) fn init() {
    add_translator("Concurrent_hairpin_engraver", Value::NIL, ConcurrentHairpinEngraver::create);
}
