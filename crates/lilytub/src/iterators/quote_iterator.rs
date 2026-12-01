//! Iterator of `\quoteDuring` and `\cueDuring`: replays the recorded
//! events of another part alongside the wrapped music
//! (lily/quote-iterator.cc).

use std::any::Any;
use std::cell::Cell;

use lilytub_scheme::value::Vector;
use lilytub_scheme::{R, Value, sym, write_string};

use super::context_handle::ContextHandle;
use super::min_moment;
use crate::context::Context;
use crate::geometry::CENTER;
use crate::iterator_constructor;
use crate::moment::Moment;
use crate::music_iterator::{IteratorImpl, MusicIterator, MusicWrapperIterator};
use crate::pitch::{Pitch, pitch_interval};
use crate::prob::{Prob, as_stream_event};
use crate::rational::Rational;
use crate::scm::type_error;

pub struct QuoteIterator {
    base: MusicWrapperIterator,
    quote_handle: ContextHandle,
    /// The zero moment of this music in the timeline of the score; unknown
    /// until the first call of `process`.
    zero_mom: Cell<Moment>,
    event_vector: Cell<Value>,
    /// Left closed.
    event_idx: Cell<usize>,
    /// Right open.
    end_idx: Cell<usize>,
    first_time: Cell<bool>,
}

impl Default for QuoteIterator {
    fn default() -> QuoteIterator {
        QuoteIterator {
            base: MusicWrapperIterator::default(),
            quote_handle: ContextHandle::default(),
            zero_mom: Cell::new(-Moment::INFINITY),
            event_vector: Cell::new(Value::NIL),
            event_idx: Cell::new(0),
            end_idx: Cell::new(0),
            first_time: Cell::new(true),
        }
    }
}

/// Lower bound: binary search returning the index of the first element
/// whose moment is not less than the key.
fn binsearch_scm_vector(vec: &Vector, key: Moment) -> R<usize> {
    let mut lo = 0;
    let mut hi = vec.len();

    while lo < hi {
        let cmp = (lo + hi) / 2;

        let when = vec.get(cmp).car()?.car()?;
        // Upstream dereferences without a check.
        let Some(when) = when.downcast::<Moment>() else { return type_error("moment_less", 1, when, "Moment") };
        if *when < key {
            lo = cmp + 1;
        } else {
            hi = cmp;
        }
    }

    Ok(lo)
}

impl QuoteIterator {
    fn entry(&self, i: usize) -> Value {
        self.event_vector.get().get::<Vector>().map_or(Value::NIL, |v| v.get(i))
    }

    fn accept_music_type(&self, context: &'static Context, ev: &Prob, is_cue: bool) -> bool {
        // Cue notes use the quotedCueEventTypes property, otherwise (and as
        // fallback for cue notes if quotedCueEventTypes is not set) use
        // quotedEventTypes.
        let mut accept = Value::NIL;
        if is_cue {
            accept = context.get_property(sym!("quotedCueEventTypes"));
        }
        if accept.is_nil() {
            accept = context.get_property(sym!("quotedEventTypes"));
        }
        accept.iter().any(|class| ev.in_event_class(class))
    }
}

impl IteratorImpl for QuoteIterator {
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
    fn do_quit(&self, it: &'static MusicIterator) -> R<()> {
        let result = self.base.do_quit(it);
        self.quote_handle.reset();
        result
    }
    fn create_children(&self, it: &'static MusicIterator) -> R<()> {
        self.base.create_children(it)?;

        self.event_vector.set(it.get_music().get_property(sym!("quoted-events")));
        Ok(())
    }
    fn create_contexts(&self, it: &'static MusicIterator) -> R<()> {
        self.base.create_contexts(it)?;

        let mut cue_context = None;
        let context = it.get_context().expect("iterator without context");

        let name = it.get_music().get_property(sym!("quoted-context-type"));
        if name.is_symbol() {
            let c_id = it.get_music().get_property(sym!("quoted-context-id")).as_string().unwrap_or_default();
            cue_context = context.find_create_context(CENTER, name, &c_id, Value::NIL)?;
            if cue_context.is_none() {
                it.warning(&format!("cannot find or create context: {}", Context::diagnostic_id(name, &c_id)));
            }
        }

        if cue_context.is_none() {
            cue_context = Some(it.get_context().expect("iterator without context").get_default_interpreter("")?);
        }
        self.quote_handle.set(cue_context);
        Ok(())
    }
    fn pending_moment(&self, it: &'static MusicIterator) -> Moment {
        let mut m = self.base.pending_moment(it);

        if self.event_idx.get() < self.end_idx.get() {
            let entry = self.entry(self.event_idx.get());
            // If the time is not a moment, process should issue a
            // diagnostic later, so just ignore it here.
            let when = entry.as_pair().and_then(|p| p.car().as_pair()).and_then(|p| p.car().downcast::<Moment>());
            if let Some(event_mom) = when {
                m = min_moment(m, *event_mom - self.zero_mom.get());
            }
        }

        m
    }
    fn process(&self, it: &'static MusicIterator, m: Moment) -> R<()> {
        if self.base.pending_moment(it) <= m {
            self.base.process(it, m)?;
        }

        if self.first_time.get() {
            self.first_time.set(false);

            // The start moment of this music in the timeline of the score.
            let start_mom = it.get_context().expect("iterator without context").now_mom();

            self.zero_mom.set(start_mom - it.music_start_mom());

            if let Some(vec) = self.event_vector.get().get::<Vector>() {
                // To quote grace notes, the user currently has to provide
                // grace time in the wrapped music.
                self.event_idx.set(binsearch_scm_vector(vec, start_mom)?);

                // The end moment of this music, excluding any grace notes
                // leading to an unquoted note.
                let end_mom = Moment::new(self.zero_mom.get().main_part + it.music_get_length().main_part, -Rational::INFINITY);

                self.end_idx.set(binsearch_scm_vector(vec, end_mom)?);
            }
        }

        let m = self.zero_mom.get() + m;
        while self.event_idx.get() < self.end_idx.get() {
            let entry = self.entry(self.event_idx.get());
            let when = entry.car()?.car()?;

            match when.downcast::<Moment>() {
                Some(event_mom) => {
                    if *event_mom > m {
                        // Not time to process this entry yet.
                        return Ok(());
                    }
                }
                None => {
                    it.programming_error(&format!("expected moment in event vector: {}", write_string(when)));
                    self.event_idx.set(self.event_idx.get() + 1);
                    continue;
                }
            }

            let quote_pitch = entry.car()?.cdr()?.downcast::<Pitch>().copied();
            let music = it.get_music();
            let context = it.get_context().expect("iterator without context");

            // The pitch that sounds when written central C is played.
            // quoted-transposition has a different sign convention than
            // instrumentTransposition.
            let me_pitch = match music.get_property(sym!("quoted-transposition")).downcast::<Pitch>() {
                Some(p) => Some(p.negated()),
                None => context.get_property(sym!("instrumentTransposition")).downcast::<Pitch>().copied(),
            };
            let is_cue = music.get_property(sym!("quoted-context-id")).as_string().is_some_and(|id| id == "cue");

            for ev_acc in entry.cdr()?.iter() {
                let Some(mut ev) = as_stream_event(ev_acc.car()?) else {
                    it.programming_error("no music found in quote");
                    continue;
                };
                if self.accept_music_type(context, ev, is_cue) {
                    // Create a transposed copy if necessary.
                    if quote_pitch.is_some() || me_pitch.is_some() {
                        let qp = quote_pitch.unwrap_or_default();
                        let mp = me_pitch.unwrap_or_default();

                        let diff = pitch_interval(&mp, &qp);
                        ev = as_stream_event(ev.clone_prob()).expect("copy of a stream event");
                        ev.make_transposable();
                        ev.transpose(diff)?;
                    }
                    if let Some(handle) = self.quote_handle.get() {
                        handle.event_source().broadcast(ev)?;
                    }
                }
            }
            self.event_idx.set(self.event_idx.get() + 1);
        }
        Ok(())
    }
}

pub(crate) fn init() {
    iterator_constructor!("ly:quote-iterator::constructor", QuoteIterator);
}
