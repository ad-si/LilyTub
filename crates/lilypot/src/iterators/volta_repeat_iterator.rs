//! Iterator of `\repeat volta` and `\repeat segno`
//! (lily/volta-repeat-iterator.cc).

use std::any::Any;
use std::cell::Cell;

use lilypot_scheme::{R, sym};

use super::repeat_styler::RepeatStyler;
use super::sequential_iterator::SequentialIterator;
use crate::iterator_constructor;
use crate::moment::Moment;
use crate::music_iterator::{IteratorImpl, MusicIterator};
use crate::scm::{is_integer, to_i64};

#[derive(Default)]
pub struct VoltaRepeatIterator {
    base: SequentialIterator,
    started: Cell<bool>,
    stopped: Cell<bool>,
    repeat_styler: Cell<Option<&'static RepeatStyler>>,
}

impl VoltaRepeatIterator {
    pub fn get_repeat_styler(&self) -> Option<&'static RepeatStyler> {
        self.repeat_styler.get()
    }

    fn styler(&self) -> &'static RepeatStyler {
        self.repeat_styler.get().expect("repeat styler")
    }

    fn empty(it: &'static MusicIterator) -> bool {
        it.music_get_length().is_zero() && it.music_start_mom().grace_part.is_zero()
    }

    fn repeat_count(it: &'static MusicIterator) -> i64 {
        let count = it.get_music().get_property(sym!("repeat-count"));
        if is_integer(count) { to_i64(count) } else { 1 }
    }
}

impl IteratorImpl for VoltaRepeatIterator {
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
    fn create_children(&self, it: &'static MusicIterator) -> R<()> {
        // Do not style repeats inside LyricCombineMusic because the way the
        // Lyric_combine_music_iterator drives the processing tends to place
        // things at the wrong point in time.  Instead, that iterator
        // forwards repeat events from the music context that it follows to
        // the lyrics context that it guides.
        let create_styler = |factory: fn(&'static MusicIterator) -> &'static RepeatStyler| {
            let timing_is_accurate = it.find_above_by_music_type(sym!("lyric-combine-music")).is_none();
            if timing_is_accurate { factory(it) } else { RepeatStyler::create_null(it) }
        };

        let styler = if it.get_music().is_mus_type("segno-repeated-music") {
            create_styler(RepeatStyler::create_segno)
        } else if it.get_music().is_mus_type("volta-repeated-music") {
            create_styler(RepeatStyler::create_volta)
        } else {
            it.programming_error("no repeat styler for this type of music");
            RepeatStyler::create_null(it)
        };
        self.repeat_styler.set(Some(styler));

        self.base.create_children(it)
    }
    fn process(&self, it: &'static MusicIterator, m: Moment) -> R<()> {
        if !self.started.get() {
            // Robustness: avoid printing a misleading bar line for a
            // zero-duration repeated section.
            if !VoltaRepeatIterator::empty(it) {
                // This won't compute the correct lifetime inside \grace.
                let start = it.get_context().expect("iterator without context").now_mom();
                let len = it.music_get_length() - it.music_start_mom();

                self.styler().report_start((start, start + len), VoltaRepeatIterator::repeat_count(it))?;
            }
            self.started.set(true);
        }

        self.base.process(it, m)?;

        if self.started.get() && !self.stopped.get() && m == it.music_get_length() {
            // When there are tail alternatives, the
            // Alternative_sequence_iterator issues end-repeat commands.
            if !VoltaRepeatIterator::empty(it) && !self.styler().reported_return() {
                // -1 because there is no return for the final volta.
                let return_count = VoltaRepeatIterator::repeat_count(it) - 1;
                self.styler().report_return(0, return_count)?;
            }
            self.stopped.set(true);
        }
        Ok(())
    }
}

pub(crate) fn init() {
    iterator_constructor!("ly:volta-repeat-iterator::constructor", VoltaRepeatIterator);
}
