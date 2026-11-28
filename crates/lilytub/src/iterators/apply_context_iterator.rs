//! Iterator of `\applyContext` (lily/apply-context-iterator.cc).

use std::any::Any;

use lilytub_scheme::{R, sym};

use crate::iterator_constructor;
use crate::moment::Moment;
use crate::music_iterator::{IteratorImpl, MusicIterator, SimpleMusicIterator};
use crate::parser::support::with_location;

#[derive(Default)]
pub struct ApplyContextIterator {
    base: SimpleMusicIterator,
}

impl IteratorImpl for ApplyContextIterator {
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
        let music = it.get_music();
        let proc = music.get_property(sym!("procedure"));
        if proc.is_procedure() {
            let context = it.get_context().expect("iterator without context");
            with_location(music.get_property(sym!("origin")), proc, &[context.value()])?;
        } else {
            it.warning("\\applycontext argument is not a procedure");
        }

        self.base.process(it, m)
    }
}

pub(crate) fn init() {
    iterator_constructor!("ly:apply-context-iterator::constructor", ApplyContextIterator);
}
