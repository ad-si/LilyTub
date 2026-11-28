//! Iterator of `\partCombine`: runs the parts in parallel and ends
//! multi-measure rests in the contexts they leave
//! (lily/part-combine-iterator.cc).

use std::any::Any;
use std::cell::Cell;

use lilypot_scheme::{R, Value, apply, sym};

use super::same_context;
use super::simultaneous_music_iterator::SimultaneousMusicIterator;
use crate::context::Context;
use crate::moment::Moment;
use crate::music_iterator::{IteratorImpl, MusicIterator};
use crate::prob::Prob;
use crate::{iterator_constructor, lily};

#[derive(Default)]
pub struct PartCombineIterator {
    base: SimultaneousMusicIterator,
    mmrest_event: Cell<Option<&'static Prob>>,
}

impl PartCombineIterator {
    fn is_active_context(&self, c: &'static Context) -> bool {
        self.base.get_children().into_iter().any(|child| same_context(child.get_context(), Some(c)))
    }

    fn kill_mmrest(&self, c: &'static Context) -> R<()> {
        let ev = match self.mmrest_event.get() {
            Some(ev) => ev,
            None => {
                let class = apply(lily!("ly:make-event-class"), &[sym!("multi-measure-rest-event")])?;
                let ev = Prob::new_stream_event(class, Value::NIL);
                ev.set_property(sym!("duration"), Value::NIL);
                self.mmrest_event.set(Some(ev));
                ev
            }
        };
        c.event_source().broadcast(ev)
    }
}

impl IteratorImpl for PartCombineIterator {
    fn class_name(&self) -> &'static str {
        // Upstream does not override the class name.
        self.base.class_name()
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn base(&self) -> Option<&dyn IteratorImpl> {
        Some(&self.base)
    }
    fn process(&self, it: &'static MusicIterator, m: Moment) -> R<()> {
        // Catalog the contexts that the part iterators were previously
        // sending events to.
        let prev_active_contexts: Vec<&'static Context> =
            self.base.get_children().into_iter().filter_map(MusicIterator::get_context).collect();

        // Run the part iterators.  They may change contexts.
        self.base.process(it, m)?;

        // Kill multi-measure rests in contexts that were previously active
        // and are no longer active.
        for c in prev_active_contexts {
            if !self.is_active_context(c) {
                self.kill_mmrest(c)?;
            }
        }
        Ok(())
    }
}

pub(crate) fn init() {
    iterator_constructor!("ly:part-combine-iterator::constructor", PartCombineIterator);
}
