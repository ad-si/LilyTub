//! lily/completion-rest-engraver.cc
//!
//! When a rest is heard, its end is predicted, and its events are kept
//! until then.  Each time there are rest events, `process_music` works out
//! how long the rest to typeset should be: no longer than specified, than
//! what is left to do, and not crossing bar lines or sub-bar units.  The
//! events are copied into scratch rest events to get all durations right.

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::cmp::Ordering;

use lilypot_scheme::{R, Value, apply, number, sym};

use crate::context::{Context, measure_length, measure_position_with_length};
use crate::duration::{Duration, intlog2};
use crate::engraver::make_item;
use crate::grob::Item;
use crate::moment::Moment;
use crate::pitch::Pitch;
use crate::prob::{Prob, as_stream_event};
use crate::rational::Rational;
use crate::scm::{is_rational, to_bool, to_i32, to_rational};
use crate::translator::{Translator, TranslatorImpl, add_translator, get_event_length_at};
use crate::translator_listeners;

pub struct CompletionRestEngraver {
    rests: RefCell<Vec<Item>>,
    rest_events: RefCell<Vec<&'static Prob>>,
    rest_end_mom: Cell<Moment>,
    is_first: Cell<bool>,
    left_to_do: Cell<Rational>,
    do_nothing_until: Cell<Rational>,
    factor: Cell<Rational>,
}

impl CompletionRestEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(CompletionRestEngraver {
            rests: RefCell::new(Vec::new()),
            rest_events: RefCell::new(Vec::new()),
            rest_end_mom: Cell::new(Moment::ZERO),
            is_first: Cell::new(false),
            left_to_do: Cell::new(Rational::ZERO),
            do_nothing_until: Cell::new(Rational::ZERO),
            factor: Cell::new(Rational::ZERO),
        }))
    }

    fn listen_rest(&self, tr: &'static Translator, ev: &'static Prob) -> R<()> {
        self.rest_events.borrow_mut().push(ev);

        self.is_first.set(true);
        let now = tr.now_mom();
        let musiclen = get_event_length_at(ev, now);

        // `std::max`: the old end stays unless it is strictly smaller.
        let end = now + musiclen;
        if self.rest_end_mom.get() < end {
            self.rest_end_mom.set(end);
        }
        self.do_nothing_until.set(Rational::ZERO);
        Ok(())
    }

    /// The duration until the next bar line or completion unit.
    fn next_moment(&self, tr: &'static Translator, note_len: Rational) -> Rational {
        // TODO upstream: this looks like a copy & paste from
        // Completion_heads_engraver.
        let mut result = Rational::ZERO;

        if !to_bool(tr.get_property(sym!("timing"))) {
            return result;
        }

        let mlen = measure_length(tr.context());
        let mpos = measure_position_with_length(tr.context(), mlen);

        result = mlen - mpos.main_part;

        let unit_scm = tr.get_property(sym!("completionUnit"));
        let unit = if is_rational(unit_scm) { to_rational(unit_scm) } else { Rational::ZERO };
        if unit <= Rational::ZERO {
            return result;
        }

        let now_unit = mpos.main_part / unit;
        if now_unit.denominator() > 1 {
            // Within a unit: go to the end of that.
            result = unit * (Rational::from(1) - (now_unit - now_unit.trunc_rat()));
        } else {
            // At the beginning of a unit: take a power-of-two number of
            // units, but not more than required, since then the Duration
            // constructor destroys the unit structure.
            if note_len < result {
                result = note_len;
            }
            let step_unit = result / unit;
            if step_unit.denominator() < step_unit.numerator() {
                let log2 = intlog2(step_unit.numerator() / step_unit.denominator());
                result = unit * Rational::from(1i64 << log2);
            }
        }

        result
    }

    fn make_rest(&self, tr: &'static Translator, ev: &'static Prob) -> R<Item> {
        let rest = make_item(tr, "Rest", ev.value())?;
        if let Some(p) = ev.get_property(sym!("pitch")).downcast::<Pitch>() {
            let mut pos = p.steps();
            let c0 = tr.get_property(sym!("middleCPosition"));
            if number::is_number(c0) {
                pos += to_i32(c0);
            }
            rest.set_property(sym!("staff-position"), Value::int(pos as i64))?;
        }

        Ok(rest)
    }
}

fn listeners() -> Value {
    translator_listeners!(CompletionRestEngraver, "Completion_rest_engraver";
        "rest" => listen_rest,
    )
}

impl TranslatorImpl for CompletionRestEngraver {
    fn class_name(&self) -> &'static str {
        "Completion_rest_engraver"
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

    fn initialize(&self, _tr: &'static Translator) -> R<()> {
        self.is_first.set(false);
        Ok(())
    }

    fn process_music(&self, tr: &'static Translator) -> R<()> {
        if !self.is_first.get() && self.left_to_do.get().is_zero() {
            return Ok(());
        }

        self.is_first.set(false);

        let now = tr.now_mom();
        if self.do_nothing_until.get() > now.main_part {
            return Ok(());
        }

        let mut rest_dur;
        let mut orig: Option<Duration> = None;
        if !self.left_to_do.get().is_zero() {
            // rest_dur may be strictly less than left_to_do (say, if
            // left_to_do == 5/8).
            let factor = self.factor.get();
            rest_dur = Duration::from_rational(self.left_to_do.get() / factor, false).compressed(factor);
        } else {
            // Upstream reads the first event and its duration unchecked.
            let Some(first) = self.rest_events.borrow().first().copied() else {
                return lilypot_scheme::error::misc("Completion_rest_engraver::process_music", "no rest event", &[]);
            };
            let Some(dur) = first.get_property(sym!("duration")).downcast::<Duration>().copied() else {
                return lilypot_scheme::error::misc("Completion_rest_engraver::process_music", "rest event without duration", &[]);
            };
            orig = Some(dur);
            rest_dur = dur;
            let mut factor = tr.get_property(sym!("completionFactor"));
            if factor.is_procedure() {
                factor = apply(factor, &[tr.context().value(), rest_dur.to_value()])?;
            }
            self.factor.set(if is_rational(factor) { to_rational(factor) } else { rest_dur.factor() });
            self.left_to_do.set(dur.length());
        }

        let nb = self.next_moment(tr, rest_dur.length());
        if !nb.is_zero() && nb < rest_dur.length() {
            let factor = self.factor.get();
            rest_dur = Duration::from_rational(nb / factor, false).compressed(factor);
        }

        self.do_nothing_until.set(now.main_part + rest_dur.length());

        let rest_events: Vec<&'static Prob> = self.rest_events.borrow().clone();
        for original_event in rest_events {
            if self.left_to_do.get().is_zero() {
                break;
            }
            // Durations compare by length.
            let need_clone = orig.is_none_or(|orig| orig.compare(&rest_dur) != Ordering::Equal);
            let event = if need_clone {
                as_stream_event(original_event.clone_prob()).expect("the clone of a stream event")
            } else {
                original_event
            };

            let pits = original_event.get_property(sym!("pitch"));
            event.set_property(sym!("pitch"), pits);
            event.set_property(sym!("duration"), rest_dur.to_value());
            event.set_property(sym!("length"), Moment::from_main(rest_dur.length()).to_value());
            event.set_property(sym!("duration-log"), Value::int(rest_dur.duration_log() as i64));

            let rest = self.make_rest(tr, event)?;
            self.rests.borrow_mut().push(rest);
        }

        self.left_to_do.set(self.left_to_do.get() - rest_dur.length());
        if !self.left_to_do.get().is_zero() {
            tr.find_global_context().add_moment_to_process(Moment::from_main(now.main_part + rest_dur.length()));
        }
        // Don't do complicated arithmetic with grace rests.
        if orig.is_some() && !now.grace_part.is_zero() {
            self.left_to_do.set(Rational::ZERO);
        }
        Ok(())
    }

    fn stop_translation_timestep(&self, _tr: &'static Translator) -> R<()> {
        self.rests.borrow_mut().clear();
        Ok(())
    }

    fn start_translation_timestep(&self, tr: &'static Translator) -> R<()> {
        let now = tr.now_mom();
        if self.rest_end_mom.get().main_part <= now.main_part {
            self.rest_events.borrow_mut().clear();
        }
        tr.context().set_property(sym!("restCompletionBusy"), Value::bool(!self.rest_events.borrow().is_empty()))
    }
}

pub(crate) fn init() {
    add_translator("Completion_rest_engraver", listeners(), CompletionRestEngraver::create);
}
