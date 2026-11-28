//! lily/ligature-bracket-engraver.cc

use std::any::Any;
use std::cell::Cell;

use lilypot_scheme::{R, Value};

use crate::context::Context;
use crate::engraver::{GrobInfo, lookup_acknowledger, make_spanner, non_null};
use crate::engraver_acknowledgers;
use crate::geometry::{Direction, START};
use crate::grob::{Spanner, add_bound_item};
use crate::layout::tuplet_bracket;
use crate::prob::Prob;
use crate::span_event_listener::SpanEventListener;
use crate::translator::{Translator, TranslatorImpl, add_translator};
use crate::translator_listeners;

pub struct LigatureBracketEngraver {
    ligature_listener: SpanEventListener,
    ligature: Cell<Option<Spanner>>,
}

impl LigatureBracketEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(LigatureBracketEngraver { ligature_listener: SpanEventListener::unique(), ligature: Cell::new(None) }))
    }

    fn listen_ligature(&self, _tr: &'static Translator, ev: &'static Prob) -> R<()> {
        self.ligature_listener.listen(ev);
        Ok(())
    }

    fn acknowledge_note_column(&self, _tr: &'static Translator, info: GrobInfo) -> R<()> {
        if let Some(ligature) = self.ligature.get() {
            // TODO upstream: this might be a MultiMeasureRest, which is a
            // Spanner, when called from acknowledge_rest.  Upstream then
            // passes a null pointer on, which crashes when it becomes a
            // bound.
            let item = non_null(info.grob().as_item(), "Ligature_bracket_engraver::acknowledge_note_column", "a rest that is no item")?;
            tuplet_bracket::add_column(ligature, item)?;
            add_bound_item(ligature, item.grob())?;
        }
        Ok(())
    }

    fn acknowledge_rest(&self, tr: &'static Translator, info: GrobInfo) -> R<()> {
        self.acknowledge_note_column(tr, info)
    }
}

fn listeners() -> Value {
    translator_listeners!(LigatureBracketEngraver, "Ligature_bracket_engraver";
        "ligature" => listen_ligature,
    )
}

impl TranslatorImpl for LigatureBracketEngraver {
    fn class_name(&self) -> &'static str {
        "Ligature_bracket_engraver"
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
        let table = engraver_acknowledgers!(LigatureBracketEngraver, "Ligature_bracket_engraver";
            "rest" => acknowledge_rest,
            "note_column" => acknowledge_note_column,
        );
        lookup_acknowledger(table, sym)
    }

    fn process_music(&self, tr: &'static Translator) -> R<()> {
        if let Some(ender) = self.ligature_listener.get_stop() {
            if self.ligature.get().is_none() {
                ender.warning("cannot find start of ligature");
                return Ok(());
            }

            self.ligature.set(None);
        }

        if let Some(starter) = self.ligature_listener.get_start() {
            if let Some(ligature) = self.ligature.get() {
                starter.warning("already have a ligature");
                ligature.warning("ligature was started here");
                return Ok(());
            }

            self.ligature.set(Some(make_spanner(tr, "LigatureBracket", starter.value())?));
        }
        Ok(())
    }

    fn stop_translation_timestep(&self, _tr: &'static Translator) -> R<()> {
        self.ligature_listener.reset();
        Ok(())
    }
}

pub(crate) fn init() {
    add_translator("Ligature_bracket_engraver", listeners(), LigatureBracketEngraver::create);
}
