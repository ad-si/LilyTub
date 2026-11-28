//! Iterator of `\tuplet`: sends TupletSpanEvents at the start and end of
//! each tuplet bracket.  Extra stop/start events are sent at regular
//! intervals if tupletSpannerDuration is set (lily/tuplet-iterator.cc).

use std::any::Any;
use std::cell::Cell;

use lilytub_scheme::{R, apply, sym};

use super::context_handle::ContextHandle;
use super::{min_moment, send_to_context};
use crate::duration::Duration;
use crate::geometry::{Direction, START, STOP};
use crate::moment::Moment;
use crate::music_iterator::{IteratorImpl, MusicIterator, MusicWrapperIterator};
use crate::prob::{Prob, music_arg};
use crate::rational::Rational;
use crate::scm::{is_rational, to_rational};
use crate::{iterator_constructor, lily};

pub struct TupletIterator {
    base: MusicWrapperIterator,
    /// tupletSpannerDuration; negative until the first call of `process`.
    spanner_duration: Cell<Moment>,
    /// The next time to add a stop/start pair.
    next_split_mom: Cell<Moment>,
    /// Upstream does not reset this when the iterator quits before the
    /// end of the tuplet, and then fails the assertion of its handle
    /// class at some later garbage collection; here the context just
    /// keeps a client.
    tuplet_handler: ContextHandle,
}

impl Default for TupletIterator {
    fn default() -> TupletIterator {
        TupletIterator {
            base: MusicWrapperIterator::default(),
            spanner_duration: Cell::new(Moment::from_main(Rational::from_int(-1))),
            next_split_mom: Cell::new(Moment::ZERO),
            tuplet_handler: ContextHandle::default(),
        }
    }
}

impl TupletIterator {
    fn create_event(&self, it: &'static MusicIterator, d: Direction) -> R<&'static Prob> {
        let ev_scm = apply(lily!("make-span-event"), &[sym!("TupletSpanEvent"), d.to_value()])?;
        let ev = music_arg("make-span-event", 0, ev_scm)?;

        let mus = it.get_music();
        ev.set_spot(mus.origin());
        if d == START {
            ev.set_property(sym!("numerator"), mus.get_property(sym!("numerator")));
            ev.set_property(sym!("denominator"), mus.get_property(sym!("denominator")));
            ev.set_property(sym!("tweaks"), mus.get_property(sym!("tweaks")));
            ev.set_property(sym!("length"), self.spanner_duration.get().to_value());
        }
        Ok(ev)
    }

    fn follow_child(&self, it: &'static MusicIterator) {
        if let Some(child) = self.base.get_child()
            && child.ok()
        {
            it.descend_to_child(child.get_context());
        }
    }
}

impl IteratorImpl for TupletIterator {
    fn class_name(&self) -> &'static str {
        "Tuplet_iterator"
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn base(&self) -> Option<&dyn IteratorImpl> {
        Some(&self.base)
    }
    fn pending_moment(&self, it: &'static MusicIterator) -> Moment {
        let next_mom = self.base.pending_moment(it);
        if next_mom < Moment::INFINITY { min_moment(next_mom, self.next_split_mom.get()) } else { next_mom }
    }
    fn process(&self, it: &'static MusicIterator, m: Moment) -> R<()> {
        if self.spanner_duration.get().main_part < Rational::ZERO {
            // First time.
            if let Some(d) = it.get_music().get_property(sym!("duration")).downcast::<Duration>() {
                self.spanner_duration.set(Moment::from_main(d.length()));
            } else {
                let v = it.get_context().map_or(lilytub_scheme::Value::NIL, |c| c.get_property(sym!("tupletSpannerDuration")));
                self.spanner_duration.set(Moment::from_main(if is_rational(v) { to_rational(v) } else { Rational::INFINITY }));
            }
        }

        if !self.spanner_duration.get().is_zero() && Moment::from_main(m.main_part) == self.next_split_mom.get() {
            if let Some(handler) = self.tuplet_handler.get() {
                let ev = self.create_event(it, STOP)?;
                send_to_context(ev, handler)?;
            }

            if m.main_part < it.music_get_length().main_part {
                self.spanner_duration.set(min_moment(it.music_get_length() - self.next_split_mom.get(), self.spanner_duration.get()));
                self.tuplet_handler.set(it.get_context());
                let ev = self.create_event(it, START)?;
                it.report_event(ev)?;

                self.next_split_mom.set(self.next_split_mom.get() + self.spanner_duration.get());
            } else {
                self.tuplet_handler.reset();
            }
        }
        self.base.process(it, m)?;

        self.follow_child(it);
        Ok(())
    }
    fn create_contexts(&self, it: &'static MusicIterator) -> R<()> {
        self.base.create_contexts(it)?;

        self.follow_child(it);
        Ok(())
    }
}

pub(crate) fn init() {
    iterator_constructor!("ly:tuplet-iterator::constructor", TupletIterator);
}
