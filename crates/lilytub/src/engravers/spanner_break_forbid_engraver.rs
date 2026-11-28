//! lily/spanner-break-forbid-engraver.cc

use std::any::Any;
use std::cell::RefCell;

use lilytub_scheme::{R, Value, sym};

use crate::context::Context;
use crate::engraver::{GrobInfo, lookup_acknowledger};
use crate::engraver_acknowledgers;
use crate::geometry::{Direction, START};
use crate::grob::Spanner;
use crate::translator::{Translator, TranslatorImpl, add_translator};

pub struct SpannerBreakForbidEngraver {
    running_spanners: RefCell<Vec<Spanner>>,
}

impl SpannerBreakForbidEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(SpannerBreakForbidEngraver { running_spanners: RefCell::new(Vec::new()) }))
    }

    fn acknowledge_end_unbreakable_spanner(&self, _tr: &'static Translator, gi: GrobInfo) -> R<()> {
        let spanner = gi.spanner_arg()?;
        let mut running = self.running_spanners.borrow_mut();
        if let Some(i) = running.iter().position(|s| *s == spanner) {
            running.remove(i);
        }
        Ok(())
    }

    fn acknowledge_unbreakable_spanner(&self, _tr: &'static Translator, gi: GrobInfo) -> R<()> {
        let spanner = gi.spanner_arg()?;
        if !spanner.get_property_bool(sym!("breakable"))? {
            self.running_spanners.borrow_mut().push(spanner);
        }
        Ok(())
    }
}

impl TranslatorImpl for SpannerBreakForbidEngraver {
    fn class_name(&self) -> &'static str {
        "Spanner_break_forbid_engraver"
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
            engraver_acknowledgers!(SpannerBreakForbidEngraver, "Spanner_break_forbid_engraver";
                "unbreakable_spanner" => acknowledge_unbreakable_spanner,
            )
        } else {
            engraver_acknowledgers!(SpannerBreakForbidEngraver, "Spanner_break_forbid_engraver";
                "unbreakable_spanner" => acknowledge_end_unbreakable_spanner,
            )
        };
        lookup_acknowledger(table, sym)
    }

    fn pre_process_music(&self, tr: &'static Translator) -> R<()> {
        if !self.running_spanners.borrow().is_empty() {
            tr.find_score_context()?.set_property(sym!("forbidBreak"), Value::TRUE)?;
        }
        Ok(())
    }
}

pub(crate) fn init() {
    add_translator("Spanner_break_forbid_engraver", Value::NIL, SpannerBreakForbidEngraver::create);
}
