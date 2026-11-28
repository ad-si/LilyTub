//! Sequential music iteration: walks each element in turn, with an
//! iterator for the current element (lily/sequential-iterator.cc).

use std::any::Any;
use std::cell::Cell;

use lilypot_scheme::{R, Value};

use super::min_moment;
use crate::iterator_constructor;
use crate::moment::Moment;
use crate::music_iterator::{IteratorImpl, MusicIterator};
use crate::music_sequence::{calc_elements, first_start};
use crate::prob::as_music;
use crate::rational::Rational;

pub struct SequentialIterator {
    /// All elements subsequent to the element that `iter` is iterating.
    remaining_music: Cell<Value>,
    /// The first element of `remaining_music` that starts at a moment with
    /// a main part in the future.
    ahead_music: Cell<Value>,
    /// Iterator for the current music element.
    iter: Cell<Option<&'static MusicIterator>>,
    /// While `iter` is valid, its start moment relative to the zero point
    /// of the whole sequence.
    iter_start_mom: Cell<Moment>,
    /// The starting point of `ahead_music` within the whole sequence; if
    /// `ahead_music` is empty and `remaining_music` is not, the ending
    /// point of `remaining_music`.
    ahead_mom: Cell<Moment>,
}

impl Default for SequentialIterator {
    fn default() -> SequentialIterator {
        SequentialIterator {
            remaining_music: Cell::new(Value::NIL),
            ahead_music: Cell::new(Value::NIL),
            iter: Cell::new(None),
            iter_start_mom: Cell::new(Moment::ZERO),
            ahead_mom: Cell::new(Moment::INFINITY),
        }
    }
}

impl SequentialIterator {
    pub fn get_child(&self) -> Option<&'static MusicIterator> {
        self.iter.get()
    }

    fn look_ahead(&self) -> R<()> {
        // Move past elements that have no main duration, then move past the
        // first one with duration.
        while let Some(p) = self.ahead_music.get().as_pair() {
            self.ahead_music.set(p.cdr());
            // Paranoia: other things should have complained already.
            if let Some(mus) = as_music(p.car()) {
                let end_mom = mus.get_length()?;
                if end_mom.main_part > Rational::ZERO {
                    let mut ahead = self.ahead_mom.get();
                    ahead.main_part += end_mom.main_part;
                    self.ahead_mom.set(ahead);
                    break;
                }
            }
        }

        // The state is now similar to the initial state of sequential music
        // before it has called the start-callback, with fewer elements.
        let start_mom = first_start(self.ahead_music.get())?;
        let mut ahead = self.ahead_mom.get();
        // The accumulated main part is kept.
        ahead.grace_part = start_mom.grace_part;
        self.ahead_mom.set(ahead);
        Ok(())
    }

    /// Removes the next element to be processed and creates an iterator
    /// for it.
    fn pop_element(&self, it: &'static MusicIterator) -> R<()> {
        self.iter.set(None);

        let have_ready_music = || self.remaining_music.get() != self.ahead_music.get();
        let mut ready = have_ready_music();
        if !ready {
            self.look_ahead()?;
            ready = have_ready_music();
        }
        if ready && let Some(p) = self.remaining_music.get().as_pair() {
            let mus_scm = p.car();
            self.remaining_music.set(p.cdr());

            if !p.cdr().is_pair() {
                // That was the last one.
                self.ahead_mom.set(Moment::INFINITY);
            }
            if let Some(mus) = as_music(mus_scm) {
                self.iter.set(Some(it.create_child(mus)?));
            }
        }

        if self.iter.get().is_none() && self.iter_start_mom.get() != it.music_get_length() {
            // Maybe a callback provided music inconsistent with the
            // precomputed length.
            it.warning("total length of sequential music elements is different than anticipated");
        }
        Ok(())
    }
}

impl IteratorImpl for SequentialIterator {
    fn class_name(&self) -> &'static str {
        "Sequential_iterator"
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn do_quit(&self, _it: &'static MusicIterator) -> R<()> {
        match self.iter.get() {
            Some(iter) => iter.quit(),
            None => Ok(()),
        }
    }
    fn preorder_walk(&self, it: &'static MusicIterator, visit: &mut dyn FnMut(&'static MusicIterator)) {
        visit(it);
        if let Some(iter) = self.iter.get() {
            iter.preorder_walk(visit);
        }
    }
    fn create_children(&self, it: &'static MusicIterator) -> R<()> {
        self.remaining_music.set(calc_elements(it.get_music())?);
        self.ahead_music.set(self.remaining_music.get());
        self.iter_start_mom.set(it.music_start_mom());
        self.ahead_mom.set(self.iter_start_mom.get());

        self.pop_element(it)
    }
    fn create_contexts(&self, it: &'static MusicIterator) -> R<()> {
        if let Some(iter) = self.iter.get()
            && let Some(own) = it.get_own_context()
        {
            iter.init_context(own)?;
            it.descend_to_child(iter.get_context());
        }
        Ok(())
    }
    fn process(&self, it: &'static MusicIterator, until: Moment) -> R<()> {
        while let Some(iter) = self.iter.get() {
            // Moments in the timeline of this sequence.
            let iter_zero = self.iter_start_mom.get() - iter.music_start_mom();
            let iter_end = iter_zero + iter.music_get_length();

            if iter.ok() {
                // When it is time to advance the main part, we try to finish
                // all prior elements, even if it is before their time when
                // grace notes are considered.
                let fast_forward = self.ahead_mom.get() <= until;
                let proc_mom = if fast_forward { iter_end } else { until };
                iter.process(proc_mom - iter_zero)?;
                if iter.ok() {
                    return Ok(());
                }
            }

            let next_mom = min_moment(iter_end, self.ahead_mom.get());
            if until < next_mom && next_mom < Moment::INFINITY {
                // The element is done earlier than the length of its music
                // predicts.  Mitigate by waiting until the expected time so
                // that the next element starts in sync.
                iter.warning("music is shorter than anticipated");
                return Ok(());
            }

            self.iter_start_mom.set(next_mom);
            it.descend_to_child(iter.get_context());
            iter.quit()?;
            self.iter.set(None);

            self.pop_element(it)?;
            if let Some(iter) = self.iter.get()
                && let Some(own) = it.get_own_context()
            {
                iter.init_context(own)?;
            }

            it.implementation().next_element(it)?;
        }

        self.iter_start_mom.set(until);
        Ok(())
    }
    fn pending_moment(&self, it: &'static MusicIterator) -> Moment {
        let Some(iter) = self.iter.get() else {
            // Defensive: if for any reason we haven't advanced the full
            // length of the music, stay alive until the end to help keep
            // things in sync.  Normally, we skip to infinity here.
            let end = it.music_get_length();
            return if self.iter_start_mom.get() < end { end } else { Moment::INFINITY };
        };

        // Moments in the timeline of this sequence.
        let iter_zero = self.iter_start_mom.get() - iter.music_start_mom();
        let iter_end = iter_zero + iter.music_get_length();
        let iter_pend = iter_zero + iter.pending_moment();

        // Don't overshoot either of these.  The current element's ending
        // time might fall within a span of grace notes that ahead_mom
        // already looks beyond.  ahead_mom might account for grace notes
        // that need to borrow time from the current element.
        let next_mom = min_moment(iter_end, self.ahead_mom.get());
        min_moment(iter_pend, next_mom)
    }
    fn run_always(&self, _it: &'static MusicIterator) -> bool {
        self.iter.get().is_some_and(MusicIterator::run_always)
    }
}

pub(crate) fn init() {
    iterator_constructor!("ly:sequential-iterator::constructor", SequentialIterator);
}
