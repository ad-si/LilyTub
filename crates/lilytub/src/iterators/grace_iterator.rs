//! Iterator of grace music: maps the main time of the wrapped music to
//! grace time (lily/grace-iterator.cc).

use std::any::Any;
use std::cell::Cell;

use lilytub_scheme::R;

use crate::iterator_constructor;
use crate::moment::Moment;
use crate::music_iterator::{IteratorImpl, MusicIterator, MusicWrapperIterator};
use crate::rational::Rational;

#[derive(Default)]
pub struct GraceIterator {
    base: MusicWrapperIterator,
    in_grace: Cell<bool>,
}

impl IteratorImpl for GraceIterator {
    fn class_name(&self) -> &'static str {
        "Grace_iterator"
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn base(&self) -> Option<&dyn IteratorImpl> {
        Some(&self.base)
    }
    fn process(&self, it: &'static MusicIterator, m: Moment) -> R<()> {
        let main = Moment::from_main(-it.music_start_mom().grace_part + m.grace_part);

        // GraceChange is announced in order to make the Grace_engraver able
        // to distinguish \stemNeutral \grace { ... and
        // \grace { \stemNeutral ...
        let now_in_grace = !m.grace_part.is_zero();
        if self.in_grace.get() != now_in_grace
            && let Some(context) = self.base.get_child().and_then(MusicIterator::get_context)
        {
            context.send_stream_event("GraceChange", it.origin(), &[])?;
        }
        self.in_grace.set(now_in_grace);

        self.base.process(it, main)?;

        // We can safely do this, since \grace should always be inside
        // sequential.
        if let Some(child) = self.base.get_child() {
            it.descend_to_child(child.get_context());
        }
        Ok(())
    }
    fn pending_moment(&self, it: &'static MusicIterator) -> Moment {
        let cp = self.base.pending_moment(it);
        if cp.main_part.is_infinite() {
            return cp;
        }
        Moment::new(Rational::ZERO, it.music_start_mom().grace_part + cp.main_part)
    }
}

pub(crate) fn init() {
    iterator_constructor!("ly:grace-iterator::constructor", GraceIterator);
}
