//! Iterator of `\volta`: brackets an alternative with VoltaSpanEvents
//! (lily/volta-specced-music-iterator.cc).

use std::any::Any;
use std::cell::Cell;

use lilypot_scheme::{R, Value, apply, sym};

use super::alternative_sequence_iterator::AlternativeSequenceIterator;
use super::context_handle::ContextHandle;
use super::send_to_context;
use crate::geometry::{Direction, START, STOP};
use crate::moment::Moment;
use crate::music_iterator::{IteratorImpl, MusicIterator, MusicWrapperIterator};
use crate::prob::{Prob, music_arg};
use crate::{iterator_constructor, lily};

#[derive(Default)]
pub struct VoltaSpeccedMusicIterator {
    base: MusicWrapperIterator,
    /// Like the handle of `Tuplet_iterator`, this stays set if the
    /// iterator quits early.
    event_handler: ContextHandle,
    volta_depth: Cell<usize>,
    started: Cell<bool>,
    stopped: Cell<bool>,
}

impl VoltaSpeccedMusicIterator {
    fn create_event(&self, it: &'static MusicIterator, d: Direction) -> R<&'static Prob> {
        let ev_scm = apply(lily!("make-span-event"), &[sym!("VoltaSpanEvent"), d.to_value()])?;
        let ev = music_arg("make-span-event", 0, ev_scm)?;

        let mus = it.get_music();
        ev.set_spot(mus.origin());
        ev.set_property(sym!("repeat-count"), it.get_property(sym!("repeat-count")));
        ev.set_property(sym!("volta-depth"), Value::int(self.volta_depth.get() as i64));
        ev.set_property(sym!("volta-numbers"), mus.get_property(sym!("volta-numbers")));
        Ok(ev)
    }
}

impl IteratorImpl for VoltaSpeccedMusicIterator {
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
        if !self.started.get() {
            // The result of volta_brackets_enabled of the
            // Alternative_sequence_iterator is not accurate until process.
            // If not for that, all this could have been prepared in
            // create_children.
            match it.get_parent().and_then(|p| p.downcast::<AlternativeSequenceIterator>()) {
                Some(parent) => {
                    self.volta_depth.set(parent.volta_bracket_depth());

                    // Let the Alternative_sequence_iterator veto the
                    // bracket, e.g. for the tail alternatives of a
                    // \repeat segno.
                    if !parent.volta_brackets_enabled() {
                        self.stopped.set(true);
                    }
                }
                // Do not create volta brackets except for children of
                // \alternative.
                None => self.stopped.set(true),
            }

            self.started.set(self.stopped.get());
        }

        if !self.started.get() {
            self.started.set(true);
            self.event_handler.set(it.get_context());
            let ev = self.create_event(it, START)?;
            if let Some(handler) = self.event_handler.get() {
                send_to_context(ev, handler)?;
            }
        }

        self.base.process(it, m)?;

        if self.started.get() && !self.stopped.get() && m == it.music_get_length() {
            self.stopped.set(true);
            if let Some(handler) = self.event_handler.get() {
                let ev = self.create_event(it, STOP)?;
                send_to_context(ev, handler)?;
                self.event_handler.reset();
            }
        }
        Ok(())
    }
}

pub(crate) fn init() {
    iterator_constructor!("ly:volta-specced-music-iterator::constructor", VoltaSpeccedMusicIterator);
}
