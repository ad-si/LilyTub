//! lily/ledger-line-engraver.cc

use std::any::Any;
use std::cell::{Cell, RefCell};

use lilytub_scheme::{R, Value, sym};

use crate::context::Context;
use crate::engraver::{GrobInfo, lookup_acknowledger, make_spanner, non_null};
use crate::engraver_acknowledgers;
use crate::geometry::{Direction, LEFT, RIGHT, START};
use crate::grob::{Grob, Spanner, pointer_group_interface};
use crate::translator::{Translator, TranslatorImpl, add_translator};

pub struct LedgerLineEngraver {
    span: Cell<Option<Spanner>>,
    ledgered_grobs: RefCell<Vec<&'static Grob>>,
}

impl LedgerLineEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(LedgerLineEngraver { span: Cell::new(None), ledgered_grobs: RefCell::new(Vec::new()) }))
    }

    fn start_spanner(&self, tr: &'static Translator) -> R<()> {
        const FUNCTION: &str = "Ledger_line_engraver::start_spanner";
        // Upstream asserts this.
        if self.span.get().is_some() {
            return lilytub_scheme::error::misc(FUNCTION, "assertion `!span_' failed", &[]);
        }

        let span = make_spanner(tr, "LedgerLineSpanner", Value::NIL)?;
        self.span.set(Some(span));
        let col = Grob::unsmob(tr.get_property(sym!("currentCommandColumn")));
        span.set_bound(LEFT, non_null(col, FUNCTION, "currentCommandColumn")?)
    }

    fn stop_spanner(&self, tr: &'static Translator) -> R<()> {
        if let Some(span) = self.span.get() {
            let col = Grob::unsmob(tr.get_property(sym!("currentCommandColumn")));
            span.set_bound(RIGHT, non_null(col, "Ledger_line_engraver::stop_spanner", "currentCommandColumn")?)?;
            self.span.set(None);
        }
        Ok(())
    }

    fn acknowledge_staff_symbol(&self, tr: &'static Translator, s: GrobInfo) -> R<()> {
        let staff_symbol = s.spanner_arg()?;
        let restart = match self.span.get() {
            None => true,
            Some(span) => span.get_bound(LEFT)? != staff_symbol.get_bound(LEFT)?,
        };
        if restart {
            self.stop_spanner(tr)?;
            self.start_spanner(tr)?;
        }
        Ok(())
    }

    fn acknowledge_ledgered(&self, _tr: &'static Translator, s: GrobInfo) -> R<()> {
        self.ledgered_grobs.borrow_mut().push(s.grob());
        Ok(())
    }
}

impl TranslatorImpl for LedgerLineEngraver {
    fn class_name(&self) -> &'static str {
        "Ledger_line_engraver"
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
        let table = engraver_acknowledgers!(LedgerLineEngraver, "Ledger_line_engraver";
            "ledgered" => acknowledge_ledgered,
            "staff_symbol" => acknowledge_staff_symbol,
        );
        lookup_acknowledger(table, sym)
    }

    fn stop_translation_timestep(&self, _tr: &'static Translator) -> R<()> {
        let ledgered_grobs: Vec<&'static Grob> = std::mem::take(&mut *self.ledgered_grobs.borrow_mut());
        if let Some(span) = self.span.get() {
            for g in ledgered_grobs {
                if !g.get_property_bool(sym!("no-ledgers"))? {
                    pointer_group_interface::add_grob(span.grob(), sym!("note-heads"), g)?;
                }
            }
        }
        Ok(())
    }

    fn process_music(&self, tr: &'static Translator) -> R<()> {
        // Otherwise the first note might miss its ledgers.
        if self.span.get().is_none() {
            self.start_spanner(tr)?;
        }
        Ok(())
    }

    fn finalize(&self, tr: &'static Translator) -> R<()> {
        self.stop_spanner(tr)
    }
}

pub(crate) fn init() {
    add_translator("Ledger_line_engraver", Value::NIL, LedgerLineEngraver::create);
}
