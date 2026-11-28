//! lily/episema-engraver.cc

use std::any::Any;
use std::cell::{Cell, RefCell};

use lilypot_scheme::{R, Value, sym};

use crate::context::Context;
use crate::engraver::{GrobInfo, announce_end_grob, lookup_acknowledger, make_spanner, non_null};
use crate::engraver_acknowledgers;
use crate::geometry::{Direction, LEFT, RIGHT, START};
use crate::grob::{Item, Spanner, add_bound_item};
use crate::layout::side_position_interface;
use crate::prob::Prob;
use crate::span_event_listener::SpanEventListener;
use crate::translator::{Translator, TranslatorImpl, add_translator};
use crate::translator_listeners;

pub struct EpisemaEngraver {
    // Not a unique listener: an episema can be typeset over a single
    // neume, with its start and its stop in the same time step.
    episema_listener: SpanEventListener,
    span: Cell<Option<Spanner>>,
    finished: Cell<Option<Spanner>>,
    note_columns: RefCell<Vec<Item>>,
}

impl EpisemaEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(EpisemaEngraver {
            episema_listener: SpanEventListener::last(),
            span: Cell::new(None),
            finished: Cell::new(None),
            note_columns: RefCell::new(Vec::new()),
        }))
    }

    fn listen_episema(&self, _tr: &'static Translator, ev: &'static Prob) -> R<()> {
        self.episema_listener.listen(ev);
        Ok(())
    }

    fn typeset_all(&self, tr: &'static Translator) -> R<()> {
        if let Some(finished) = self.finished.get() {
            if finished.get_bound(RIGHT)?.is_none() {
                let col = match self.note_columns.borrow().last() {
                    Some(&col) => Some(col),
                    None => Item::unsmob(tr.get_property(sym!("currentMusicalColumn"))),
                };
                finished.set_bound(RIGHT, non_null(col, "Episema_engraver::typeset_all", "currentMusicalColumn")?.grob())?;
            }
            self.finished.set(None);
        }
        Ok(())
    }

    fn acknowledge_note_column(&self, _tr: &'static Translator, info: GrobInfo) -> R<()> {
        self.note_columns.borrow_mut().push(info.item_arg()?);
        Ok(())
    }

    fn acknowledge_note_head(&self, _tr: &'static Translator, info: GrobInfo) -> R<()> {
        if let Some(span) = self.span.get() {
            side_position_interface::add_support(span.grob(), info.grob())?;
            add_bound_item(span, info.grob())?;
        } else if let Some(finished) = self.finished.get() {
            side_position_interface::add_support(finished.grob(), info.grob())?;
            add_bound_item(finished, info.grob())?;
        }
        Ok(())
    }
}

fn listeners() -> Value {
    translator_listeners!(EpisemaEngraver, "Episema_engraver";
        "episema" => listen_episema,
    )
}

impl TranslatorImpl for EpisemaEngraver {
    fn class_name(&self) -> &'static str {
        "Episema_engraver"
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
        let table = engraver_acknowledgers!(EpisemaEngraver, "Episema_engraver";
            "note_column" => acknowledge_note_column,
            "note_head" => acknowledge_note_head,
        );
        lookup_acknowledger(table, sym)
    }

    fn process_music(&self, tr: &'static Translator) -> R<()> {
        if let Some(starter) = self.episema_listener.get_start() {
            if let Some(span) = self.span.get() {
                starter.warning("already have an episema");
                span.warning("episema was started here");
            } else {
                self.span.set(Some(make_spanner(tr, "Episema", starter.value())?));
            }
        }

        if let Some(ender) = self.episema_listener.get_stop() {
            match self.span.get() {
                None => ender.warning("cannot find start of episema"),
                Some(span) => {
                    self.finished.set(Some(span));
                    announce_end_grob(tr, span.grob(), Value::NIL)?;
                    self.span.set(None);
                    self.note_columns.borrow_mut().clear();
                }
            }
        }
        Ok(())
    }

    fn stop_translation_timestep(&self, tr: &'static Translator) -> R<()> {
        if let Some(span) = self.span.get()
            && span.get_bound(LEFT)?.is_none()
        {
            let col = match self.note_columns.borrow().first() {
                Some(&col) => Some(col),
                None => Item::unsmob(tr.get_property(sym!("currentMusicalColumn"))),
            };
            span.set_bound(LEFT, non_null(col, "Episema_engraver::stop_translation_timestep", "currentMusicalColumn")?.grob())?;
        }

        self.typeset_all(tr)?;
        self.episema_listener.reset();
        Ok(())
    }

    fn finalize(&self, tr: &'static Translator) -> R<()> {
        self.typeset_all(tr)?;
        if let Some(span) = self.span.get() {
            span.warning("unterminated episema");
            span.suicide();
            self.span.set(None);
        }
        Ok(())
    }
}

pub(crate) fn init() {
    add_translator("Episema_engraver", listeners(), EpisemaEngraver::create);
}
