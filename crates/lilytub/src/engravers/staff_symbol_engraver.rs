//! lily/staff-symbol-engraver.cc
//!
//! Upstream's destructor reports a spanner that `finalize` did not end;
//! translators are never destroyed here.

use std::any::Any;
use std::cell::Cell;

use lilytub_scheme::{R, Value, sym};

use crate::context::Context;
use crate::engraver::{GrobInfo, announce_end_grob, lookup_acknowledger, make_spanner, property_grob};
use crate::engraver_acknowledgers;
use crate::geometry::{Direction, LEFT, RIGHT, START};
use crate::grob::Spanner;
use crate::prob::Prob;
use crate::span_event_listener::SpanEventListener;
use crate::translator::{Translator, TranslatorImpl, add_translator};
use crate::translator_listeners;

pub struct StaffSymbolEngraver {
    staff_span_listener: SpanEventListener,
    span: Cell<Option<Spanner>>,
    finished_span: Cell<Option<Spanner>>,
    first_start: Cell<bool>,
}

impl StaffSymbolEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(StaffSymbolEngraver {
            staff_span_listener: SpanEventListener::unique(),
            span: Cell::new(None),
            finished_span: Cell::new(None),
            first_start: Cell::new(true),
        }))
    }

    fn listen_staff_span(&self, _tr: &'static Translator, ev: &'static Prob) -> R<()> {
        self.staff_span_listener.listen(ev);
        Ok(())
    }

    fn start_spanner(&self, tr: &'static Translator) -> R<()> {
        if self.span.get().is_none() {
            let span = make_spanner(tr, "StaffSymbol", Value::NIL)?;
            self.span.set(Some(span));
            let col = property_grob(tr, sym!("currentCommandColumn"))?;
            span.set_bound(LEFT, col)?;
            // A StaffSymbol's staff symbol is itself.
            span.set_object(sym!("staff-symbol"), span.self_scm());
        }
        Ok(())
    }

    fn stop_spanner(&self, tr: &'static Translator) -> R<()> {
        let Some(finished_span) = self.finished_span.get() else { return Ok(()) };

        if finished_span.get_bound(RIGHT)?.is_none() {
            let col = property_grob(tr, sym!("currentCommandColumn"))?;
            finished_span.set_bound(RIGHT, col)?;
        }

        announce_end_grob(tr, finished_span.grob(), self.staff_span_listener.get_stop().map_or(Value::NIL, Prob::value))?;

        self.finished_span.set(None);
        Ok(())
    }

    // TODO upstream: staff-symbol-referencer-interface.
    fn acknowledge_grob(&self, _tr: &'static Translator, s: GrobInfo) -> R<()> {
        if let Some(my) = self.span.get().or(self.finished_span.get()) {
            s.grob().set_object(sym!("staff-symbol"), my.self_scm());
        }
        Ok(())
    }
}

fn listeners() -> Value {
    translator_listeners!(StaffSymbolEngraver, "Staff_symbol_engraver";
        "staff_span" => listen_staff_span,
    )
}

impl TranslatorImpl for StaffSymbolEngraver {
    fn class_name(&self) -> &'static str {
        "Staff_symbol_engraver"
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
        let table = engraver_acknowledgers!(StaffSymbolEngraver, "Staff_symbol_engraver";
            "grob" => acknowledge_grob,
        );
        lookup_acknowledger(table, sym)
    }

    fn process_music(&self, tr: &'static Translator) -> R<()> {
        if self.staff_span_listener.get_stop().is_some() {
            self.finished_span.set(self.span.get());
            self.span.set(None);
            if self.first_start.get() {
                self.first_start.set(false);
            }
        }

        if self.staff_span_listener.get_start().is_some() || (self.first_start.get() && self.staff_span_listener.get_stop().is_none()) {
            self.start_spanner(tr)?;
        }
        Ok(())
    }

    fn stop_translation_timestep(&self, tr: &'static Translator) -> R<()> {
        if (self.staff_span_listener.get_start().is_some() || self.first_start.get()) && self.span.get().is_some() {
            self.first_start.set(false);
        }

        self.staff_span_listener.reset();
        self.stop_spanner(tr)
    }

    fn finalize(&self, tr: &'static Translator) -> R<()> {
        self.finished_span.set(self.span.get());
        self.span.set(None);
        self.stop_spanner(tr)
    }
}

pub(crate) fn init() {
    add_translator("Staff_symbol_engraver", listeners(), StaffSymbolEngraver::create);
}
