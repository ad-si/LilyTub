//! Walks through an `EventChord` (lily/event-chord-iterator.cc).

use std::any::Any;

use lilytub_scheme::{R, sym};

use crate::iterator_constructor;
use crate::moment::Moment;
use crate::music_iterator::{IteratorImpl, MusicIterator, SimpleMusicIterator};
use crate::prob::as_music;

#[derive(Default)]
pub struct EventChordIterator {
    base: SimpleMusicIterator,
}

impl IteratorImpl for EventChordIterator {
    fn class_name(&self) -> &'static str {
        "Event_chord_iterator"
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn base(&self) -> Option<&dyn IteratorImpl> {
        Some(&self.base)
    }
    fn create_contexts(&self, it: &'static MusicIterator) -> R<()> {
        self.base.create_contexts(it)?;
        it.descend_to_bottom_context()
    }
    fn process(&self, it: &'static MusicIterator, m: Moment) -> R<()> {
        if !self.base.has_started(it) {
            for prop in [sym!("elements"), sym!("articulations")] {
                for item in it.get_music().get_property(prop).iter() {
                    if let Some(mus) = as_music(item) {
                        it.report_event(mus)?;
                    }
                }
            }
        }
        self.base.process(it, m)
    }
}

pub(crate) fn init() {
    iterator_constructor!("ly:event-chord-iterator::constructor", EventChordIterator);
}
