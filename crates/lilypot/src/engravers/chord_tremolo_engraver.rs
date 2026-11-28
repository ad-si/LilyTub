//! lily/chord-tremolo-engraver.cc
//!
//! Acknowledges repeated music with "tremolo" style, and typesets a beam.
//!
//! TODO upstream:
//! - perhaps use this engraver to steer other engravers?  That would
//!   create dependencies between engravers, which is bad.
//! - create dots if appropriate.
//! - create TremoloBeam instead of Beam?

use std::any::Any;
use std::cell::Cell;

use lilypot_scheme::{R, Value, error, sym};

use crate::context::Context;
use crate::engraver::{GrobInfo, announce_end_grob, lookup_acknowledger, make_spanner};
use crate::engraver_acknowledgers;
use crate::geometry::{Direction, LEFT, RIGHT, START, STOP};
use crate::grob::{Grob, Spanner};
use crate::layout::beaming_pattern::intlog2;
use crate::layout::{beam, stem};
use crate::prob::{Prob, assign_event_once};
use crate::translator::{Translator, TranslatorImpl, add_translator};
use crate::translator_listeners;

pub struct ChordTremoloEngraver {
    repeat: Cell<Option<&'static Prob>>,

    beam: Cell<Option<Spanner>>,
    /// The previous stem, so that a beam can be created if necessary and
    /// the spanner be ended.
    previous_stem: Cell<Option<&'static Grob>>,
}

fn null_dereference<T>(function: &str, what: &str) -> R<T> {
    error::misc(function, "~a: GNU LilyPond dereferences a null pointer for ~a", &[Value::str(function), Value::str(what)])
}

/// `from_scm (v, 1)` for an `int`.
fn int_or_one(v: Value) -> i32 {
    v.as_fixnum().and_then(|n| i32::try_from(n).ok()).unwrap_or(1)
}

impl ChordTremoloEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(ChordTremoloEngraver { repeat: Cell::new(None), beam: Cell::new(None), previous_stem: Cell::new(None) }))
    }

    fn listen_tremolo_span(&self, _tr: &'static Translator, ev: &'static Prob) -> R<()> {
        let span_dir = Direction::from_value(ev.get_property(sym!("span-direction")));
        if span_dir == START {
            assign_event_once(&self.repeat, ev);
        } else if span_dir == STOP {
            if self.repeat.get().is_none() {
                ev.warning("No tremolo to end");
            }
            self.repeat.set(None);
            self.beam.set(None);
            self.previous_stem.set(None);
        }
        Ok(())
    }

    fn acknowledge_stem(&self, tr: &'static Translator, info: GrobInfo) -> R<()> {
        const SUBR: &str = "Chord_tremolo_engraver::acknowledge_stem";
        if let Some(beam) = self.beam.get() {
            let Some(repeat) = self.repeat.get() else { return null_dereference(SUBR, "the tremolo event") };
            let tremolo_type = int_or_one(repeat.get_property(sym!("tremolo-type")));
            let flags = std::cmp::max(0, intlog2(i64::from(tremolo_type)) - 2);
            let repeat_count = int_or_one(repeat.get_property(sym!("repeat-count")));
            let gap_count = std::cmp::min(flags, intlog2(i64::from(repeat_count)) + 1);

            let s = info.grob();
            if let Some(previous_stem) = self.previous_stem.get() {
                // FIXME upstream: that the beam has ended is known only in
                // listen_tremolo_span, but then it is too late for the
                // Spanner_break_forbid_engraver to allow a line break.
                // So, as a nasty hack, the end of the spanner is announced
                // after each note except the first.  The only "drawback"
                // is that for multi-note tremolos a break would
                // theoretically be allowed after the second note.
                announce_end_grob(tr, beam.grob(), previous_stem.self_scm())?;
                // Create the whole beam between the previous and the current note.
                stem::set_beaming(previous_stem, flags, RIGHT)?;
                stem::set_beaming(s, flags, LEFT)?;
            }

            if stem::duration_log(s)? != 1 {
                beam.set_property(sym!("gap-count"), Value::int(i64::from(gap_count)))?;
            }

            let Some(cause) = info.ultimate_event_cause()? else { return null_dereference(SUBR, "the cause of a stem") };
            if cause.in_event_class(sym!("rhythmic-event")) {
                beam::add_stem(beam.grob(), s)?;
            } else {
                s.warning("stem must have Rhythmic structure");
            }

            // Store the current grob, so that the spanner can possibly be
            // ended here.
            self.previous_stem.set(Some(s));
        }
        Ok(())
    }
}

fn listeners() -> Value {
    translator_listeners!(ChordTremoloEngraver, "Chord_tremolo_engraver";
        "tremolo_span" => listen_tremolo_span,
    )
}

impl TranslatorImpl for ChordTremoloEngraver {
    fn class_name(&self) -> &'static str {
        "Chord_tremolo_engraver"
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn is_engraver(&self) -> bool {
        true
    }
    fn is_midi(&self) -> bool {
        false
    }
    fn listener_list(&self) -> Value {
        listeners()
    }
    fn get_acknowledger(&self, sym: Value, start_end: Direction) -> Value {
        if start_end != START {
            return Value::UNDEFINED;
        }
        let table = engraver_acknowledgers!(ChordTremoloEngraver, "Chord_tremolo_engraver";
            "stem" => acknowledge_stem,
        );
        lookup_acknowledger(table, sym)
    }

    fn process_music(&self, tr: &'static Translator) -> R<()> {
        if let Some(repeat) = self.repeat.get()
            && self.beam.get().is_none()
        {
            self.beam.set(Some(make_spanner(tr, "Beam", repeat.value())?));
        }
        Ok(())
    }

    fn finalize(&self, tr: &'static Translator) -> R<()> {
        if let Some(beam) = self.beam.get() {
            let Some(repeat) = self.repeat.get() else {
                return null_dereference("Chord_tremolo_engraver::finalize", "the tremolo event");
            };
            repeat.warning("unterminated chord tremolo");
            announce_end_grob(tr, beam.grob(), Value::NIL)?;
            beam.suicide();
        }
        Ok(())
    }
}

pub(crate) fn init() {
    add_translator("Chord_tremolo_engraver", listeners(), ChordTremoloEngraver::create);
}
