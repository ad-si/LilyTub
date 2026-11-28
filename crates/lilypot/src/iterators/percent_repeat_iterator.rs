//! Iterator of `\repeat percent`: plays the body once and then reports a
//! percent event for every further repetition
//! (lily/percent-repeat-iterator.cc).

use std::any::Any;
use std::cell::Cell;

use lilypot_scheme::{R, Value, apply, sym};

use super::sequential_iterator::SequentialIterator;
use crate::context::measure_length;
use crate::moment::Moment;
use crate::music_iterator::{IteratorImpl, MusicIterator};
use crate::prob::{as_music, make_music_by_name};
use crate::rational::Rational;
use crate::scm::to_i32;
use crate::{iterator_constructor, lily};

#[derive(Default)]
pub struct PercentRepeatIterator {
    base: SequentialIterator,
    done_count: Cell<i32>,
    rep_count: Cell<i32>,
    body_length: Cell<Moment>,
    event_type: Cell<Option<&'static str>>,
    slash_count: Cell<Option<Value>>,
}

impl IteratorImpl for PercentRepeatIterator {
    fn class_name(&self) -> &'static str {
        "Percent_repeat_iterator"
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn base(&self) -> Option<&dyn IteratorImpl> {
        Some(&self.base)
    }
    fn create_contexts(&self, it: &'static MusicIterator) -> R<()> {
        let mus = it.get_music();
        if let Some(body) = as_music(mus.get_property(sym!("element"))) {
            self.body_length.set(body.get_length()?);
        }
        self.rep_count.set(to_i32(mus.get_property(sym!("repeat-count"))));

        self.base.create_contexts(it)?;

        it.descend_to_bottom_context()
    }
    /// Arrives here for the first time after the original percent
    /// expression is completed, and then after each placeholder element.
    /// At this point of time, we can determine what kind of percent
    /// expression we are dealing with and provide the respective music
    /// expressions for the remaining repeats.
    fn next_element(&self, it: &'static MusicIterator) -> R<()> {
        self.base.next_element(it)?;

        self.done_count.set(self.done_count.get() + 1);
        if self.done_count.get() < self.rep_count.get() {
            let mus = it.get_music();
            let body_length = self.body_length.get();
            if self.done_count.get() == 1 {
                let context = it.get_context().expect("iterator without context");
                let mlen = measure_length(context);
                if body_length.main_part == mlen {
                    self.event_type.set(Some("PercentEvent"));
                } else if body_length.main_part == mlen * Rational::from_int(2) {
                    self.event_type.set(Some("DoublePercentEvent"));
                } else {
                    if let Some(body) = as_music(mus.get_property(sym!("element"))) {
                        self.slash_count.set(Some(apply(lily!("calc-repeat-slash-count"), &[body.value()])?));
                    }
                    self.event_type.set(Some("RepeatSlashEvent"));
                }
            }

            let percent = make_music_by_name(self.event_type.get().expect("percent event type"))?;
            percent.set_spot(mus.origin());
            percent.set_property(sym!("length"), body_length.to_value());
            percent.set_property(sym!("repeat-count"), Value::int(i64::from(self.done_count.get() + 1)));
            if let Some(slash_count) = self.slash_count.get() {
                percent.set_property(sym!("slash-count"), slash_count);
            }
            it.report_event(percent)?;
        }
        Ok(())
    }
}

pub(crate) fn init() {
    iterator_constructor!("ly:percent-repeat-iterator::constructor", PercentRepeatIterator);
}
