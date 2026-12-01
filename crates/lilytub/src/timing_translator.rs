//! Keeps the timing properties (measure position, bar number, …) of a
//! Timing context up to date (lily/timing-translator.cc).

use std::any::Any;
use std::cell::{Cell, RefCell};

use lilytub_scheme::{R, Value, apply, number, sym, write_string};

use crate::context::{Context, find_context_above, measure_length};
use crate::duration::Duration;
use crate::geometry::{CENTER, Direction, LEFT, RIGHT};
use crate::moment::Moment;
use crate::prob::{Prob, assign_event_once};
use crate::rational::Rational;
use crate::scm::{is_integer, is_rational, to_bool, to_i64};
use crate::translator::{Translator, TranslatorImpl, add_translator};
use crate::{lily, translator_listeners, warn};

pub struct TimingTranslator {
    measure_start_mom: Cell<Moment>,
    warned_for_bar_check: Cell<bool>,
    // The alt_ members pertain to bar numbering for repeat alternatives.
    alt_event: Cell<Option<&'static Prob>>,
    alt_starting_bar_number: Cell<i64>,
    alt_number: Cell<i64>,
    alt_reset_enabled: Cell<bool>,
    bar_check_event: Cell<Option<&'static Prob>>,
    fine_event: Cell<Option<&'static Prob>>,
    partial_event: Cell<Option<&'static Prob>>,
    polymetric_time_signature_events: RefCell<Vec<&'static Prob>>,
}

fn moment_property(tr: &Translator, name: Value) -> Moment {
    Moment::from_value(tr.get_property(name), Moment::ZERO)
}

impl TimingTranslator {
    fn new(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(TimingTranslator {
            measure_start_mom: Cell::new(Moment::INFINITY),
            warned_for_bar_check: Cell::new(false),
            alt_event: Cell::new(None),
            alt_starting_bar_number: Cell::new(0),
            alt_number: Cell::new(0),
            alt_reset_enabled: Cell::new(false),
            bar_check_event: Cell::new(None),
            fine_event: Cell::new(None),
            partial_event: Cell::new(None),
            polymetric_time_signature_events: RefCell::new(Vec::new()),
        }))
    }

    fn listen_alternative(&self, _tr: &'static Translator, ev: &'static Prob) -> R<()> {
        // Alternative bar numbers are used for the outermost volta brackets.
        let depth = ev.get_property(sym!("volta-depth"));
        if !is_integer(depth) || to_i64(depth) != 1 {
            return Ok(());
        }
        // The same repeat structure is common in several voices, so
        // simultaneous events are ignored.
        if self.alt_event.get().is_none() {
            self.alt_event.set(Some(ev));
        }
        Ok(())
    }

    fn listen_bar(&self, tr: &'static Translator, ev: &'static Prob) -> R<()> {
        // To mimic the previous implementation, whichBar is always set.
        tr.context().set_property(sym!("whichBar"), ev.get_property(sym!("bar-type")))
    }

    fn listen_bar_check(&self, tr: &'static Translator, ev: &'static Prob) -> R<()> {
        // Simultaneous bar checks are normal; at most one warning is
        // issued, so one event is enough.
        if self.bar_check_event.get().is_none() {
            self.bar_check_event.set(Some(ev));
        }
        // barCheckSynchronize is implemented here so that changes to timing
        // properties occur before any translator's pre_process_music.
        let now = tr.now_mom();
        if now.main_part != self.measure_start_mom.get().main_part && to_bool(tr.get_property(sym!("deprecatedBarCheckSynchronize"))) {
            let mp = moment_property(tr, sym!("measurePosition"));
            if !mp.main_part.is_zero() && !to_bool(tr.get_property(sym!("ignoreBarChecks"))) {
                tr.context().set_property(sym!("measurePosition"), Moment::ZERO.to_value())?;
                tr.context().set_property(sym!("measureStartNow"), Value::TRUE)?;
            }
        }
        Ok(())
    }

    fn listen_fine(&self, _tr: &'static Translator, ev: &'static Prob) -> R<()> {
        assign_event_once(&self.fine_event, ev);
        Ok(())
    }

    fn listen_partial(&self, tr: &'static Translator, ev: &'static Prob) -> R<()> {
        let Some(dur) = ev.get_property(sym!("duration")).downcast::<Duration>() else {
            ev.programming_error("invalid duration in \\partial");
            return Ok(());
        };
        if !assign_event_once(&self.partial_event, ev) {
            return Ok(());
        }
        let context = tr.context();
        if context.init_mom() < tr.now_mom() {
            // In mid piece.
            context.set_property(sym!("partialBusy"), Value::TRUE)?;
        } else {
            // An infinite measureLength is detected in pre_process_music;
            // it could still change right after this.
            let mut mp = moment_property(tr, sym!("measurePosition"));
            mp.main_part = -dur.length();
            context.set_property(sym!("measurePosition"), mp.to_value())?;
            if !mp.is_zero() {
                context.set_property(sym!("measureStartNow"), Value::NIL)?;
            }
        }
        Ok(())
    }

    fn listen_polymetric_time_signature(&self, _tr: &'static Translator, ev: &'static Prob) -> R<()> {
        self.polymetric_time_signature_events.borrow_mut().push(ev);
        Ok(())
    }
}

impl TranslatorImpl for TimingTranslator {
    fn class_name(&self) -> &'static str {
        "Timing_translator"
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn listener_list(&self) -> Value {
        listeners()
    }

    fn connect_to_context(&self, tr: &'static Translator) -> R<()> {
        let timing = sym!("Timing");
        if !tr.context().is_alias(timing) {
            tr.context().add_alias(timing);
        }
        Ok(())
    }

    fn initialize(&self, tr: &'static Translator) -> R<()> {
        let context = tr.context();
        // Sanity check: when this is not the top user-accessible context
        // (recommended for polymeter with unaligned measures), a context
        // above is expected to have been initialised as Timing, so that
        // its current values can be copied here.
        if let Some(parent) = context.get_parent()
            && parent.is_accessible_to_user()
            && find_context_above(Some(parent), sym!("Timing"), "")?.is_none()
        {
            warn::programming_error("Can't find Timing context template", "");
        }

        let mut bar_number = tr.get_property(sym!("currentBarNumber"));
        if !is_integer(bar_number) {
            bar_number = Value::int(1);
        }
        context.set_property(sym!("currentBarNumber"), bar_number)?;
        context.set_property(sym!("internalBarNumber"), bar_number)?;

        let mut time_signature = tr.get_property(sym!("timeSignature"));
        if !time_signature.is_pair() && !time_signature.is_false() {
            warn::programming_error("missing timeSignature", "");
            time_signature = Value::FALSE;
        }
        context.set_property(sym!("timeSignature"), time_signature)?;

        let mut measure_length = tr.get_property(sym!("measureLength"));
        if measure_length.is_nil() {
            measure_length = apply(lily!("calc-measure-length"), &[time_signature])?;
        }
        context.set_property(sym!("measureLength"), measure_length)?;

        let mp = Moment::new(Rational::ZERO, tr.now_mom().grace_part);
        context.set_property(sym!("measurePosition"), mp.to_value())?;
        context.set_property(sym!("measureStartNow"), Value::TRUE)?;

        let mut time_signature_settings = tr.get_property(sym!("timeSignatureSettings"));
        if !time_signature_settings.is_pair() {
            warn::programming_error("missing timeSignatureSettings", "");
            time_signature_settings = lily!("default-time-signature-settings");
        }
        context.set_property(sym!("timeSignatureSettings"), time_signature_settings)?;

        let mut beam_exceptions = tr.get_property(sym!("beamExceptions"));
        if !beam_exceptions.is_pair() {
            beam_exceptions = apply(lily!("beam-exceptions"), &[time_signature, time_signature_settings])?;
        }
        context.set_property(sym!("beamExceptions"), beam_exceptions)?;

        let mut beat_base = tr.get_property(sym!("beatBase"));
        if !is_rational(beat_base) {
            beat_base = apply(lily!("beat-base"), &[time_signature, time_signature_settings])?;
        }
        context.set_property(sym!("beatBase"), beat_base)?;

        let mut beat_structure = tr.get_property(sym!("beatStructure"));
        if !beat_structure.is_pair() {
            beat_structure = apply(lily!("beat-structure"), &[beat_base, time_signature, time_signature_settings])?;
        }
        context.set_property(sym!("beatStructure"), beat_structure)?;

        let mut submeasure_structure = tr.get_property(sym!("submeasureStructure"));
        if !submeasure_structure.is_pair() {
            submeasure_structure = apply(lily!("calc-submeasure-structure"), &[beat_base, time_signature, time_signature_settings])?;
        }
        context.set_property(sym!("submeasureStructure"), submeasure_structure)?;

        context.set_property(sym!("beamHalfMeasure"), tr.get_property(sym!("beamHalfMeasure")))?;
        context.set_property(sym!("autoBeaming"), tr.get_property(sym!("autoBeaming")))
    }

    fn start_translation_timestep(&self, tr: &'static Translator) -> R<()> {
        let context = tr.context();
        let global = tr.find_global_context();
        let now = global.now_mom();
        let mut dt = now - global.previous_moment();
        if dt < Moment::ZERO {
            warn::programming_error("moving backwards in time", "");
            dt = Moment::ZERO;
        } else if dt.main_part.is_infinite() {
            warn::programming_error("moving infinitely to future", "");
            dt = Moment::ZERO;
        }
        if dt.is_zero() {
            return Ok(());
        }

        if let Some(fine) = self.fine_event.take()
            && !to_bool(fine.get_property(sym!("fine-folded")))
        {
            fine.warning("found music after \\fine");
        }
        if self.partial_event.take().is_some() {
            context.unset_property(sym!("partialBusy"))?;
        }

        let mut mp = moment_property(tr, sym!("measurePosition")).main_part;
        let mut measure_start_now = Value::NIL;
        if to_bool(tr.get_property(sym!("timing"))) {
            let len = measure_length(context);
            mp += dt.main_part;
            if mp >= len {
                let integer_property = |name: Value| {
                    let v = tr.get_property(name);
                    if is_integer(v) { to_i64(v) } else { 0 }
                };
                let mut cbn = integer_property(sym!("currentBarNumber"));
                let mut ibn = integer_property(sym!("internalBarNumber"));
                // Advance by just one measure.
                mp -= len;
                cbn += 1;
                ibn += 1;
                // Advance through any remaining measures.
                let num_measures = (mp / len).trunc_int();
                mp = mp % len;
                cbn += num_measures;
                ibn += num_measures;
                context.set_property(sym!("currentBarNumber"), Value::int(cbn))?;
                context.set_property(sym!("internalBarNumber"), Value::int(ibn))?;
                self.measure_start_mom.set(Moment::INFINITY);
            }
            if mp.is_zero() && !dt.main_part.is_zero() && self.measure_start_mom.get() == Moment::INFINITY {
                // We have arrived at zero (as opposed to revisiting it).
                measure_start_now = Value::TRUE;
                self.measure_start_mom.set(now);
            }
        }

        // The grace part follows the main timing even while "timing" is
        // off, since it makes no sense for it to diverge.
        context.set_property(sym!("measurePosition"), Moment::new(mp, now.grace_part).to_value())?;
        context.set_property(sym!("measureStartNow"), measure_start_now)?;
        // whichBar is reset at each timestep, because the manuals used to
        // suggest setting it without \once.
        context.set_property(sym!("whichBar"), Value::NIL)
    }

    fn pre_process_music(&self, tr: &'static Translator) -> R<()> {
        let context = tr.context();
        let now = tr.now_mom();

        if let Some(partial) = self.partial_event.get() {
            let mlen = measure_length(context);
            if !mlen.is_finite() {
                partial.warning("cannot calculate a finite measurePosition from an infinite measureLength");
            }
            // \partial in mid piece; at the start it is handled in
            // listen_partial, so that measureStartNow is right before any
            // translator's first pre_process_music.
            if context.init_mom() < tr.now_mom()
                && let Some(dur) = partial.get_property(sym!("duration")).downcast::<Duration>()
                && mlen.is_finite()
            {
                let mp = mlen - dur.length();
                context.set_property(sym!("measurePosition"), Moment::new(mp, now.grace_part).to_value())?;
            }
        }

        // The measure length of every \polymeter \time command must match
        // the reference measure length of the Timing context.
        if !self.polymetric_time_signature_events.borrow().is_empty() {
            // measureLength can be changed to create ad-hoc irregular
            // measures, so the regular length is recomputed.
            let ref_tsig = tr.get_property(sym!("timeSignature"));
            let ref_mlen = apply(lily!("calc-measure-length"), &[ref_tsig])?;
            let events: Vec<&'static Prob> = self.polymetric_time_signature_events.borrow().clone();
            for ev in events {
                let poly_tsig = ev.get_property(sym!("time-signature"));
                // \polymetric \default is ignored.
                if poly_tsig.is_nil() {
                    continue;
                }
                let mut poly_mlen = apply(lily!("calc-measure-length"), &[poly_tsig])?;
                // A time signature scaled by \scaleDurations scales the
                // nominal measure length by the same factor.
                let factor = ev.get_property(sym!("duration")).downcast::<Duration>().map_or(Rational::from_int(1), Duration::factor);
                poly_mlen = number::mul(poly_mlen, crate::scm::from_rational(factor)?)?;
                if !lilytub_scheme::equal(poly_mlen, ref_mlen) {
                    ev.warning(&format!("conflicting measure length: {}", write_string(poly_mlen)));
                    warn::warning(&format!("measure length in Timing context: {}", write_string(ref_mlen)), "");
                }
            }
        }

        // measurePosition and measureStartNow may have changed since the
        // start of the timestep (a partial event, alternatives).  Bar
        // checks ignore differences in grace part: simultaneous sequences
        // may include different amounts of grace time.
        let mut bar_check_ok = now.main_part == self.measure_start_mom.get().main_part;
        if to_bool(context.get_property(sym!("measureStartNow"))) {
            self.measure_start_mom.set(now);
            bar_check_ok = true;
        }
        // One mistake offsets all following bar checks by the same amount,
        // so only the first failure is reported.
        if !bar_check_ok
            && let Some(bar_check) = self.bar_check_event.get()
            && !self.warned_for_bar_check.get()
            && !to_bool(tr.get_property(sym!("ignoreBarChecks")))
        {
            let mp = moment_property(tr, sym!("measurePosition"));
            bar_check.warning(&format!("bar check failed at: {mp}"));
            self.warned_for_bar_check.set(true);
        }
        Ok(())
    }

    fn process_music(&self, tr: &'static Translator) -> R<()> {
        let Some(alt_event) = self.alt_event.get() else { return Ok(()) };
        let context = tr.context();
        // LEFT: starting the first alternative; CENTER: starting a later
        // alternative; RIGHT: ending the last alternative.
        let dir_value = alt_event.get_property(sym!("alternative-dir"));
        let alt_dir = if Direction::is_scm(dir_value) { Direction::from_value(dir_value) } else { CENTER };
        if alt_dir == LEFT {
            // The numbering algorithm is chosen on the first alternative
            // and kept for the full set.
            let style = tr.get_property(sym!("alternativeNumberingStyle"));
            self.alt_reset_enabled.set(style == sym!("numbers") || style == sym!("numbers-with-letters"));
            if self.alt_reset_enabled.get() {
                let bn = tr.get_property(sym!("currentBarNumber"));
                self.alt_starting_bar_number.set(if is_integer(bn) { to_i64(bn) } else { 0 });
            }
        } else if alt_dir == CENTER && self.alt_reset_enabled.get() {
            context.set_property(sym!("currentBarNumber"), Value::int(self.alt_starting_bar_number.get()))?;
        }

        self.alt_number.set(0);
        if alt_dir != RIGHT {
            let nums = alt_event.get_property(sym!("volta-numbers"));
            // Paranoia: there should always be a number.
            if nums.is_pair() {
                let num = apply(lilytub_scheme::module::core_ref("min"), &nums.list_to_vec().unwrap_or_default())?;
                if is_integer(num) {
                    self.alt_number.set(to_i64(num));
                }
            }
            context.set_property(sym!("alternativeNumber"), Value::int(self.alt_number.get()))
        } else {
            context.set_property(sym!("alternativeNumber"), Value::NIL)
        }
    }

    fn stop_translation_timestep(&self, tr: &'static Translator) -> R<()> {
        if to_bool(tr.get_property(sym!("timing"))) && !to_bool(tr.get_property(sym!("skipBars"))) {
            let mp = moment_property(tr, sym!("measurePosition")).main_part;
            let barleft = if mp < Rational::ZERO { -mp } else { measure_length(tr.context()) - mp };
            if barleft > Rational::ZERO && barleft.is_finite() {
                let nextmom = Moment::from_main(tr.now_mom().main_part + barleft);
                tr.find_global_context().add_moment_to_process(nextmom);
            }
        }
        self.alt_event.set(None);
        self.bar_check_event.set(None);
        self.polymetric_time_signature_events.borrow_mut().clear();
        Ok(())
    }
}

fn listeners() -> Value {
    translator_listeners!(TimingTranslator, "Timing_translator";
        "alternative" => listen_alternative,
        "bar" => listen_bar,
        "bar_check" => listen_bar_check,
        "fine" => listen_fine,
        "partial" => listen_partial,
        "polymetric_time_signature" => listen_polymetric_time_signature,
    )
}

pub(crate) fn init() {
    add_translator("Timing_translator", listeners(), TimingTranslator::new);
}
