//! lily/mark-engraver.cc (lily/include/mark-engraver.hh): the engraver.
//!
//! The static member functions that choose the current marks, which
//! `Mark_performer` and `Jump_engraver` use as well, are in
//! `crate::mark_engraver`.

use std::any::Any;
use std::cell::Cell;

use lilypot_scheme::{R, Value, sym};

use crate::context::Context;
use crate::engraver::{make_item, non_null};
use crate::font::text_interface;
use crate::grob::{Item, grob_list_to_grob_array};
use crate::mark_engraver::{CurrentMark, get_current_performance_mark, get_current_rehearsal_mark};
use crate::prob::as_stream_event;
use crate::translator::{Translator, TranslatorImpl, add_translator};

#[derive(Default)]
struct MarkState {
    text: Cell<Option<Item>>,
    final_text: Cell<Option<Item>>,
}

impl MarkState {
    fn reset(&self) {
        self.text.set(None);
        self.final_text.set(None);
    }
}

/// Puts rehearsal marks, segno and coda marks, and section labels over the
/// staves.
pub struct MarkEngraver {
    performance_mark_state: MarkState,
    rehearsal_mark_state: MarkState,
    first_time: Cell<bool>,
}

impl MarkEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(MarkEngraver {
            performance_mark_state: MarkState::default(),
            rehearsal_mark_state: MarkState::default(),
            first_time: Cell::new(true),
        }))
    }

    fn process_mark(&self, tr: &'static Translator, mark: &MarkState, get_current_mark: fn(&'static Context) -> R<CurrentMark>) -> R<()> {
        if mark.text.get().is_none() {
            let current = get_current_mark(tr.context())?;
            if let Some(ev) = as_stream_event(current.event) {
                // Upstream passes a null name on for an event of an
                // unexpected class.
                let grob_name = non_null(current.grob_name, "Mark_engraver::process_music", "the grob name of a mark")?;
                let text = make_item(tr, grob_name, ev.value())?;
                mark.text.set(Some(text));
                if text_interface::is_markup(current.text)? {
                    text.set_property(sym!("text"), current.text)?;
                } else {
                    ev.warning("mark label must be a markup object");
                }
            }
        }
        Ok(())
    }

    fn finish_mark(&self, tr: &'static Translator, mark: &MarkState) -> R<()> {
        if let Some(text) = mark.text.get() {
            if self.first_time.get() {
                // A mark created at the very beginning is always visible
                // even if it would not be visible at the beginning of a
                // broken line.
                text.set_property(sym!("break-visibility"), Value::vector(vec![Value::TRUE; 3]))?;
            }

            text.set_object(sym!("side-support-elements"), grob_list_to_grob_array(tr.get_property(sym!("stavesFound"))));
            mark.final_text.set(Some(text));
            mark.text.set(None);
        }
        Ok(())
    }
}

fn finalize_mark(mark: &MarkState) -> R<()> {
    if let Some(final_text) = mark.final_text.get() {
        // A mark created at the very end is always visible even if it
        // would not be visible at the end of a broken line.
        final_text.set_property(sym!("break-visibility"), Value::vector(vec![Value::TRUE; 3]))?;
    }
    mark.final_text.set(None);
    Ok(())
}

impl TranslatorImpl for MarkEngraver {
    fn class_name(&self) -> &'static str {
        "Mark_engraver"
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

    fn start_translation_timestep(&self, _tr: &'static Translator) -> R<()> {
        self.performance_mark_state.reset();
        self.rehearsal_mark_state.reset();
        Ok(())
    }

    fn stop_translation_timestep(&self, tr: &'static Translator) -> R<()> {
        self.finish_mark(tr, &self.performance_mark_state)?;
        self.finish_mark(tr, &self.rehearsal_mark_state)?;
        self.first_time.set(false);
        Ok(())
    }

    fn finalize(&self, _tr: &'static Translator) -> R<()> {
        finalize_mark(&self.performance_mark_state)?;
        finalize_mark(&self.rehearsal_mark_state)
    }

    fn process_music(&self, tr: &'static Translator) -> R<()> {
        self.process_mark(tr, &self.performance_mark_state, get_current_performance_mark)?;
        self.process_mark(tr, &self.rehearsal_mark_state, get_current_rehearsal_mark)
    }
}

pub(crate) fn init() {
    add_translator("Mark_engraver", Value::NIL, MarkEngraver::create);
}
