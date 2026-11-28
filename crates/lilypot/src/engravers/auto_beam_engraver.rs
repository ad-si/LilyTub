//! lily/auto-beam-engraver.cc: `Auto_beam_engraver` and
//! `Grace_auto_beam_engraver`.
//!
//! The grace variant overrides two virtual functions and `process_music`;
//! here it is the same type with the `grace` flag set.

use std::any::Any;
use std::cell::{Cell, RefCell};

use lilypot_scheme::{R, Value, apply, error, sym};

use crate::context::{Context, scaled_measure_position};
use crate::context_property::GrobPropertyInfo;
use crate::duration::Duration;
use crate::engraver::{
    GrobInfo, announce_end_grob_locally_only, announce_grob_in_context, announce_grob_locally_only, lookup_acknowledger, make_grob_info,
};
use crate::engravers::template_engraver_for_beams::TemplateEngraverForBeams;
use crate::geometry::{Direction, LEFT, RIGHT, START, STOP};
use crate::grob::{Grob, Item, Spanner};
use crate::iterators::context_handle::ContextHandle;
use crate::layout::{beam, stem};
use crate::moment::Moment;
use crate::prob::{Prob, assign_event_once};
use crate::rational::Rational;
use crate::scm::{is_rational, to_bool, to_rational};
use crate::translator::{Translator, TranslatorImpl, add_translator, get_event_length_at};
use crate::{engraver_acknowledgers, translator_listeners, warn};

pub struct AutoBeamEngraver {
    base: TemplateEngraverForBeams,
    /// Whether this is a `Grace_auto_beam_engraver`.
    grace: bool,

    forbid: Cell<Option<&'static Prob>>,
    measure_position_at_start_of_timestep: Cell<Moment>,
    force_end: Cell<bool>,
    considered_bar: Cell<bool>,
    /// The shortest note in the beam.
    shortest_dur: Cell<Rational>,
    /// This engraver is designed to operate in Voice context, so only one
    /// stem per time step is expected.
    current_stem: Cell<Option<Item>>,
    stems: RefCell<Vec<Item>>,

    process_acknowledged_count: Cell<u32>,
    /// The projected ending of the beam being worked on.
    extend_mom: Cell<Moment>,
    /// The handle on the starting staff keeps it alive until the beam is
    /// complete.
    beam_start_context: ContextHandle,
    /// The global time when the beam started.
    beam_start_moment: Cell<Moment>,

    /// The engraver acts as if the beam were created, and starts a
    /// grouping anyway.
    beam_settings: Cell<Value>,

    // Grace_auto_beam_engraver:
    /// The full starting time of the last grace group.  With a grace part
    /// of zero, `test_moment` is false and `last_grace_position` is not
    /// considered.
    last_grace_start: Cell<Moment>,
    /// The measure position of the same.
    last_grace_position: Cell<Moment>,
}

fn null_dereference<T>(function: &str, what: &str) -> R<T> {
    error::misc(function, "~a: GNU LilyPond dereferences a null pointer for ~a", &[Value::str(function), Value::str(what)])
}

impl AutoBeamEngraver {
    fn new(grace: bool) -> AutoBeamEngraver {
        AutoBeamEngraver {
            base: TemplateEngraverForBeams::new(),
            grace,
            forbid: Cell::new(None),
            measure_position_at_start_of_timestep: Cell::new(Moment::ZERO),
            force_end: Cell::new(false),
            considered_bar: Cell::new(false),
            shortest_dur: Cell::new(Rational::new(1, 4)),
            current_stem: Cell::new(None),
            stems: RefCell::new(Vec::new()),
            process_acknowledged_count: Cell::new(0),
            extend_mom: Cell::new(Moment::from_main(Rational::from_int(-1))),
            beam_start_context: ContextHandle::default(),
            beam_start_moment: Cell::new(Moment::INFINITY),
            beam_settings: Cell::new(Value::NIL),
            last_grace_start: Cell::new(Moment::from_main(-Rational::INFINITY)),
            last_grace_position: Cell::new(Moment::ZERO),
        }
    }

    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(AutoBeamEngraver::new(false)))
    }

    fn create_grace(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(AutoBeamEngraver::new(true)))
    }

    fn beaming_measure_position(&self, tr: &'static Translator) -> Moment {
        scaled_measure_position(tr.context(), self.base.beaming_options.get().period)
    }

    fn listen_beam_forbid(&self, _tr: &'static Translator, ev: &'static Prob) -> R<()> {
        assign_event_once(&self.forbid, ev);
        self.force_end.set(true);
        Ok(())
    }

    /// The virtual `test_moment`.
    fn test_moment(&self, tr: &'static Translator, dir: Direction, test_mom: Moment, dur: Rational) -> R<bool> {
        if self.grace {
            // If no grace group started this main moment, there is no
            // business beaming.  Same if the original main time step has
            // been left.
            if self.last_grace_start.get().grace_part.is_zero() || self.last_grace_position.get().main_part != test_mom.main_part {
                return Ok(false);
            }
            // Autobeam start only at the start of the grace group.
            if dir == START {
                return Ok(self.last_grace_position.get() == test_mom);
            }
            // Autobeam end only when the grace part is finished.
            return Ok(test_mom.grace_part.is_zero());
        }
        // TODO upstream: scale test_mom to accumulate tuplet ratios.
        Ok(apply(
            tr.get_property(sym!("autoBeamCheck")),
            &[tr.context().value(), dir.to_value(), test_mom.to_value(), Moment::from_main(dur).to_value()],
        )?
        .is_true())
    }

    fn busy(&self) -> bool {
        self.beam_start_moment.get() < Moment::INFINITY
    }

    fn consider_begin(&self, tr: &'static Translator, dur: Rational) -> R<()> {
        if !self.busy()
            && self.forbid.get().is_none()
            && to_bool(tr.get_property(sym!("autoBeaming")))
            && self.test_moment(tr, START, self.beaming_measure_position(tr), dur)?
        {
            self.begin_beam(tr)?;
        }
        Ok(())
    }

    fn consider_end(&self, tr: &'static Translator, dur: Rational) -> R<()> {
        // Allow an autobeam to end when necessary: autoBeaming is not
        // checked.
        //
        // measurePosition might have changed, e.g. at a transition between
        // volta alternatives.  The decision is based on the previous value.
        if self.busy() && self.test_moment(tr, STOP, self.measure_position_at_start_of_timestep.get(), dur)? {
            self.end_beam(tr)?;
        }
        Ok(())
    }

    fn create_beam(&self, tr: &'static Translator) -> R<Option<Spanner>> {
        if to_bool(tr.get_property(sym!("skipTypesetting"))) {
            return Ok(None);
        }

        let stems: Vec<Item> = self.stems.borrow().clone();
        for stem in &stems {
            if stem::get_beam(stem.grob())?.is_some() {
                return Ok(None);
            }
        }

        // make_spanner () cannot be used, because the saved beam settings
        // have to be used.
        let beam = Spanner::new(self.beam_settings.get())?;

        for stem in &stems {
            beam::add_stem(beam.grob(), stem.grob())?;
        }

        let i = make_grob_info(tr, beam.grob(), stems[0].self_scm())?;
        announce_grob_locally_only(tr, i)?;
        if let Some(context) = self.beam_start_context.get() {
            announce_grob_in_context(i, START, Some(context))?;
        }

        Ok(Some(beam))
    }

    /// `Auto_beam_engraver::begin_beam`.
    fn begin_beam(&self, tr: &'static Translator) -> R<()> {
        if self.busy() || self.base.beam_pattern.borrow().is_some() {
            warn::programming_error("already have autobeam", "");
            return Ok(());
        }

        self.stems.borrow_mut().clear();

        self.beam_start_context.set(tr.context().get_parent());
        self.beam_start_moment.set(tr.now_mom());
        self.base.begin_beam(tr)?;
        self.beam_settings.set(GrobPropertyInfo::new(tr.context(), sym!("Beam")).updated()?);
        Ok(())
    }

    fn junk_beam(&self) {
        if !self.busy() {
            return;
        }

        self.beam_start_context.reset();
        self.beam_start_moment.set(Moment::INFINITY);
        self.stems.borrow_mut().clear();
        self.base.beam_pattern.replace(None);
        self.beam_settings.set(Value::NIL);

        self.shortest_dur.set(Rational::new(1, 4));
    }

    /// The virtual `is_same_grace_state`.
    fn is_same_grace_state(&self, start: Moment, now: Moment) -> bool {
        // This is for ignoring interspersed grace notes in main note
        // beaming.  Nothing inside of grace note beaming is ever ignored.
        if self.grace {
            return true;
        }
        start.grace_part.is_zero() == now.grace_part.is_zero()
    }

    fn end_beam(&self, tr: &'static Translator) -> R<()> {
        if self.stems.borrow().len() < 2 {
            self.junk_beam();
        } else {
            self.base.finished_beam.set(self.create_beam(tr)?);

            if let Some(finished_beam) = self.base.finished_beam.get() {
                let i = make_grob_info(tr, finished_beam.grob(), Value::NIL)?;
                announce_end_grob_locally_only(tr, i)?;
                if let Some(context) = self.beam_start_context.get() {
                    announce_grob_in_context(i, STOP, Some(context))?;
                }
                let pattern = self.base.beam_pattern.take();
                self.base.finished_beam_pattern.replace(pattern);
                self.base.finished_beaming_options.set(self.base.beaming_options.get());
            }

            self.beam_start_moment.set(Moment::INFINITY);
            self.stems.borrow_mut().clear();
            self.base.beam_pattern.replace(None);
            self.beam_settings.set(Value::NIL);
        }

        self.beam_start_context.reset();
        self.shortest_dur.set(Rational::new(1, 4));
        Ok(())
    }

    /// `Auto_beam_engraver::typeset_beam`.
    fn typeset_beam(&self) -> R<()> {
        if let Some(finished_beam) = self.base.finished_beam.get() {
            if finished_beam.get_bound(RIGHT)?.is_none() {
                let Some(left) = finished_beam.get_bound(LEFT)? else {
                    return null_dereference("Auto_beam_engraver::typeset_beam", "the left bound of a beam");
                };
                finished_beam.set_bound(RIGHT, left.grob())?;
            }

            self.base.typeset_beam()?;
        }
        Ok(())
    }

    fn acknowledge_beam(&self, _tr: &'static Translator, _info: GrobInfo) -> R<()> {
        self.force_end.set(true);
        Ok(())
    }

    fn acknowledge_breathing_sign(&self, _tr: &'static Translator, _info: GrobInfo) -> R<()> {
        self.force_end.set(true);
        Ok(())
    }

    fn acknowledge_rest(&self, _tr: &'static Translator, _info: GrobInfo) -> R<()> {
        self.force_end.set(true);
        Ok(())
    }

    fn acknowledge_stem(&self, _tr: &'static Translator, info: GrobInfo) -> R<()> {
        // `Grob_info_t<Item>`: other grobs are not acknowledged.
        if let Some(stem) = info.item() {
            self.current_stem.set(Some(stem));
        }
        Ok(())
    }

    fn handle_current_stem(&self, tr: &'static Translator, stem: Item) -> R<()> {
        let Some(ev) = stem.ultimate_event_cause()? else {
            return null_dereference("Auto_beam_engraver::handle_current_stem", "the cause of a stem");
        };
        if !ev.in_event_class(sym!("rhythmic-event")) {
            warn::programming_error("stem must have rhythmic structure", "");
            return Ok(());
        }

        // Don't (start to) auto-beam over empty stems (skips or rests) or
        // stems that already have a beam.
        if stem::head_count(stem.grob())? == 0 || stem::get_beam(stem.grob())?.is_some() {
            if self.busy() {
                self.end_beam(tr)?;
            }
            return Ok(());
        }

        let mut stem_duration = ev.get_property(sym!("duration")).downcast::<Duration>().copied().unwrap_or_default();

        let meter_scaling_factor = {
            let f = tr.get_property(sym!("meterScalingFactor"));
            if is_rational(f) { to_rational(f) } else { Rational::from_int(1) }
        };
        stem_duration = stem_duration.compressed(Rational::from_int(1) / meter_scaling_factor);

        if stem_duration.duration_log() <= 2 {
            if self.busy() {
                self.end_beam(tr)?;
            }
            return Ok(());
        }

        // Ignore interspersed grace notes.
        let now = tr.now_mom();
        if !self.is_same_grace_state(self.beam_start_moment.get(), now) {
            return Ok(());
        }

        let dur = stem_duration.length();
        let mut recheck_needed = false;

        if dur < self.shortest_dur.get() {
            // A new shortest moment: store it and recheck the beam.
            self.shortest_dur.set(dur);
            recheck_needed = true;
        }

        // The end is based on the shortest duration, the begin on the
        // current duration.
        self.consider_end(tr, self.shortest_dur.get())?;
        self.consider_begin(tr, dur)?;

        if !self.busy() {
            return Ok(());
        }

        self.base.last_added_moment.set(now);
        self.base.add_stem(tr, stem, stem_duration)?;

        self.stems.borrow_mut().push(stem);
        let extend_mom = self.extend_mom.get();
        self.extend_mom.set((if extend_mom < now { now } else { extend_mom }) + get_event_length_at(ev, now));
        if recheck_needed {
            self.recheck_beam(tr)?;
        }
        Ok(())
    }

    /// Rechecks the beam after the shortest duration has changed.  If the
    /// shorter duration has created a new break, the first part of the
    /// beam is typeset and the current beam is reset to just the last part.
    fn recheck_beam(&self, tr: &'static Translator) -> R<()> {
        const SUBR: &str = "Auto_beam_engraver::recheck_beam";
        let mut i = 0;
        while (i + 1) < self.stems.borrow().len() {
            let test_mom = match self.base.beam_pattern.borrow().as_ref() {
                Some(pattern) => Moment::from_main(pattern.end_moment(i) - pattern.start_moment(0) + pattern.measure_offset),
                None => return null_dereference(SUBR, "the beaming pattern of a beam"),
            };
            let found_end = self.test_moment(tr, STOP, test_mom, self.shortest_dur.get())?;
            if !found_end {
                i += 1;
            } else {
                // Save the current beam settings and the shortest
                // duration, because end_beam destroys them.
                let saved_shortest_dur = self.shortest_dur.get();
                let saved_beam_settings = self.beam_settings.get();

                // Eliminate (and save) the items that are no longer part
                // of the first beam.
                let new_grouping = match self.base.beam_pattern.borrow_mut().as_mut() {
                    Some(pattern) => pattern.split_pattern(i, self.base.beaming_options.get().period),
                    None => return null_dereference(SUBR, "the beaming pattern of a beam"),
                };
                let new_stems = self.stems.borrow_mut().split_off(i + 1);

                self.end_beam(tr)?;
                self.typeset_beam()?;

                // Now recreate the unbeamed data structures.
                self.stems.replace(new_stems);
                self.base.beam_pattern.replace(Some(new_grouping));
                self.shortest_dur.set(saved_shortest_dur);
                self.beam_settings.set(saved_beam_settings);
                self.beam_start_context.set(tr.context().get_parent());
                self.beam_start_moment.set(tr.now_mom());

                i = 0;
            }
        }
        Ok(())
    }
}

fn listeners() -> Value {
    translator_listeners!(AutoBeamEngraver, "Auto_beam_engraver";
        "beam_forbid" => listen_beam_forbid,
    )
}

fn grace_listeners() -> Value {
    translator_listeners!(AutoBeamEngraver, "Grace_auto_beam_engraver";
        "beam_forbid" => listen_beam_forbid,
    )
}

impl TranslatorImpl for AutoBeamEngraver {
    fn class_name(&self) -> &'static str {
        if self.grace { "Grace_auto_beam_engraver" } else { "Auto_beam_engraver" }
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
        if self.grace { grace_listeners() } else { listeners() }
    }
    fn get_acknowledger(&self, sym: Value, start_end: Direction) -> Value {
        if start_end != START {
            return Value::UNDEFINED;
        }
        let table = if self.grace {
            engraver_acknowledgers!(AutoBeamEngraver, "Grace_auto_beam_engraver";
                "stem" => acknowledge_stem,
                "beam" => acknowledge_beam,
                "breathing_sign" => acknowledge_breathing_sign,
                "rest" => acknowledge_rest,
            )
        } else {
            engraver_acknowledgers!(AutoBeamEngraver, "Auto_beam_engraver";
                "stem" => acknowledge_stem,
                "beam" => acknowledge_beam,
                "breathing_sign" => acknowledge_breathing_sign,
                "rest" => acknowledge_rest,
            )
        };
        lookup_acknowledger(table, sym)
    }

    fn start_translation_timestep(&self, tr: &'static Translator) -> R<()> {
        self.measure_position_at_start_of_timestep.set(self.beaming_measure_position(tr));
        Ok(())
    }

    fn process_music(&self, tr: &'static Translator) -> R<()> {
        let now = tr.now_mom();
        if self.grace {
            // `Grace_auto_beam_engraver::process_music`: the start of the
            // last grace group and its measure position are updated only
            // when the main time advances.
            if now.main_part > self.last_grace_start.get().main_part {
                self.last_grace_start.set(now);
                self.last_grace_position.set(self.beaming_measure_position(tr));
            }
        }

        // Don't beam over skips.
        if self.busy() && self.extend_mom.get() < now {
            self.end_beam(tr)?;
        }
        Ok(())
    }

    fn stop_translation_timestep(&self, _tr: &'static Translator) -> R<()> {
        self.typeset_beam()?;
        self.process_acknowledged_count.set(0);
        self.forbid.set(None);
        self.considered_bar.set(false);
        Ok(())
    }

    fn finalize(&self, _tr: &'static Translator) -> R<()> {
        // Finished beams may be typeset,
        self.typeset_beam()?;
        // but unfinished ones may need another announce/acknowledge pass.
        if self.busy() {
            self.junk_beam();
        }
        Ok(())
    }

    fn process_acknowledged(&self, tr: &'static Translator) -> R<()> {
        // This engraver cannot observe bar lines by acknowledging them,
        // because the Bar_engraver operates in Staff context.
        // process_acknowledged () can be called more than once, but
        // currentBarLine won't change.
        if !self.considered_bar.get() {
            self.considered_bar.set(true);

            if !self.force_end.get() && self.busy() && Grob::unsmob(tr.get_property(sym!("currentBarLine"))).is_some() {
                self.force_end.set(true);
            }
        }

        if self.force_end.get() {
            self.force_end.set(false);

            if self.busy() {
                self.end_beam(tr)?;
            }
        }

        if let Some(current_stem) = self.current_stem.get() {
            self.handle_current_stem(tr, current_stem)?;
            self.current_stem.set(None);
        }

        let now = tr.now_mom();
        if self.extend_mom.get() > now {
            return Ok(());
        }

        if self.busy() {
            if self.process_acknowledged_count.get() == 0 {
                self.consider_end(tr, self.shortest_dur.get())?;
            } else if self.process_acknowledged_count.get() > 1 {
                if (self.extend_mom.get() < now) || ((self.extend_mom.get() == now) && (self.base.last_added_moment.get() != now)) {
                    self.end_beam(tr)?;
                } else if self.stems.borrow().is_empty() {
                    self.junk_beam();
                }
            }
        }

        self.process_acknowledged_count.set(self.process_acknowledged_count.get().wrapping_add(1));
        Ok(())
    }
}

pub(crate) fn init() {
    add_translator("Auto_beam_engraver", listeners(), AutoBeamEngraver::create);
    add_translator("Grace_auto_beam_engraver", grace_listeners(), AutoBeamEngraver::create_grace);
}
