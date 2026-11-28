//! Iterator of `\fine` (lily/fine-iterator.cc).
//!
//! It is not derived from `Event_iterator` because there are conditions
//! under which it does not send its event.

use std::any::Any;

use lilytub_scheme::{R, Value, sym};

use crate::iterator_constructor;
use crate::moment::Moment;
use crate::music_iterator::{IteratorImpl, MusicIterator, SimpleMusicIterator};
use crate::prob::as_music;

#[derive(Default)]
pub struct FineIterator {
    base: SimpleMusicIterator,
}

impl IteratorImpl for FineIterator {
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
    fn create_contexts(&self, it: &'static MusicIterator) -> R<()> {
        it.descend_to_bottom_context()?;
        self.base.create_contexts(it)
    }
    fn process(&self, it: &'static MusicIterator, m: Moment) -> R<()> {
        if !self.base.has_started(it) {
            // Ignore \fine inside LyricCombineMusic because the way the
            // Lyric_combine_music_iterator drives the processing tends to
            // place things at the wrong point in time.
            let timing_is_accurate = it.find_above_by_music_type(sym!("lyric-combine-music")).is_none();

            if timing_is_accurate && let Some(copy) = as_music(it.get_music().clone_prob()) {
                let folded = it.find_above_by_music_type(sym!("folded-repeated-music")).is_some();
                copy.set_property(sym!("fine-folded"), Value::bool(folded));
                it.report_event(copy)?;
            }
        }

        self.base.process(it, m)
    }
}

pub(crate) fn init() {
    iterator_constructor!("ly:fine-iterator::constructor", FineIterator);
}
