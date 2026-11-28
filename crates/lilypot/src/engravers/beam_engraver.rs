//! lily/beam-engraver.cc: `Beam_engraver` and `Grace_beam_engraver`.
//!
//! The grace variant differs in two virtual functions only; here it is
//! the same type with the `grace` flag set.

use std::any::Any;
use std::cell::Cell;

use lilypot_scheme::{R, Value, error, number, sym};

use crate::context::Context;
use crate::duration::Duration;
use crate::engraver::{GrobInfo, announce_end_grob, lookup_acknowledger, make_spanner};
use crate::engravers::template_engraver_for_beams::TemplateEngraverForBeams;
use crate::geometry::{Axis, CENTER, Direction, LEFT, RIGHT, START, STOP};
use crate::grob::{Spanner, chain_offset_callback, core_proc};
use crate::layout::directional_element_interface::set_grob_direction;
use crate::layout::{beam, stem};
use crate::prob::{Prob, assign_event_once};
use crate::scm::to_bool;
use crate::translator::{Translator, TranslatorImpl, add_translator};
use crate::unpure_pure::UnpurePureContainer;
use crate::{engraver_acknowledgers, translator_listeners};

pub struct BeamEngraver {
    base: TemplateEngraverForBeams,
    /// Whether this is a `Grace_beam_engraver`.
    grace: bool,

    start_ev: Cell<Option<&'static Prob>>,

    beam: Cell<Option<Spanner>>,
    prev_start_ev: Cell<Option<&'static Prob>>,

    stop_ev: Cell<Option<&'static Prob>>,

    forced_direction: Cell<Direction>,
}

impl BeamEngraver {
    fn new(grace: bool) -> BeamEngraver {
        BeamEngraver {
            base: TemplateEngraverForBeams::new(),
            grace,
            start_ev: Cell::new(None),
            beam: Cell::new(None),
            prev_start_ev: Cell::new(None),
            stop_ev: Cell::new(None),
            forced_direction: Cell::new(CENTER),
        }
    }

    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(BeamEngraver::new(false)))
    }

    fn create_grace(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(BeamEngraver::new(true)))
    }

    /// `valid_start_point`.  Hmm, this is not necessary, since grace beams
    /// and normal beams are always nested.
    fn valid_start_point(&self, tr: &'static Translator) -> bool {
        let in_main_time = tr.now_mom().grace_part.is_zero();
        if self.grace { !in_main_time } else { in_main_time }
    }

    fn valid_end_point(&self, tr: &'static Translator) -> bool {
        if self.grace { self.beam.get().is_some() && self.valid_start_point(tr) } else { self.valid_start_point(tr) }
    }

    fn listen_beam(&self, tr: &'static Translator, ev: &'static Prob) -> R<()> {
        let d = Direction::from_value(ev.get_property(sym!("span-direction")));

        if d == START && self.valid_start_point(tr) {
            assign_event_once(&self.start_ev, ev);

            let updown = Direction::from_value(ev.get_property(sym!("direction")));
            if updown != CENTER {
                self.forced_direction.set(updown);
            }
        } else if d == STOP && self.valid_end_point(tr) {
            assign_event_once(&self.stop_ev, ev);
        }
        Ok(())
    }

    fn set_melisma(&self, tr: &'static Translator, ml: bool) -> R<()> {
        let b = tr.get_property(sym!("autoBeaming"));
        if !to_bool(b) {
            tr.context().set_property(sym!("beamMelismaBusy"), Value::bool(ml))?;
        }
        Ok(())
    }

    /// `Beam_engraver::typeset_beam`.
    fn typeset_beam(&self) -> R<()> {
        if let Some(finished_beam) = self.base.finished_beam.get() {
            let mut stem = finished_beam.get_bound(RIGHT)?;
            if stem.is_none() {
                stem = finished_beam.get_bound(LEFT)?;
                if let Some(stem) = stem {
                    finished_beam.set_bound(RIGHT, stem.grob())?;
                }
            }

            if let Some(stem) = stem
                && self.forced_direction.get() != CENTER
            {
                set_grob_direction(stem.grob(), self.forced_direction.get())?;
            }

            self.forced_direction.set(CENTER);

            self.base.typeset_beam()?;
        }
        Ok(())
    }

    fn acknowledge_rest(&self, _tr: &'static Translator, info: GrobInfo) -> R<()> {
        if self.beam.get().is_some() && !number::is_number(info.grob().get_property_data(sym!("staff-position"))) {
            chain_offset_callback(
                info.grob(),
                UnpurePureContainer::make(
                    core_proc!("ly:beam::rest-collision-callback"),
                    Some(core_proc!("ly:beam::pure-rest-collision-callback")),
                ),
                Axis::Y,
            )?;
        }
        Ok(())
    }

    fn acknowledge_stem(&self, tr: &'static Translator, info: GrobInfo) -> R<()> {
        // `Grob_info_t<Item>`: other grobs are not acknowledged.
        let Some(stem) = info.item() else { return Ok(()) };
        let Some(beam) = self.beam.get() else { return Ok(()) };

        if !self.valid_start_point(tr) {
            return Ok(());
        }

        // It is suboptimal that callbacks returning #f are not supported,
        // but this makes beams have no effect on "stems" reliably in
        // TabStaff when \tabFullNotation is switched off: the real stencil
        // callback for beams is called quite late in the process, and it
        // must not be triggered early.
        if beam.get_property_data(sym!("stencil")).is_false() {
            return Ok(());
        }

        if stem::get_beam(stem.grob())?.is_some() {
            return Ok(());
        }

        let Some(ev) = info.ultimate_event_cause()? else {
            return error::misc("Beam_engraver::acknowledge_stem", "GNU LilyPond dereferences a null pointer for the cause of a stem", &[]);
        };
        if !ev.in_event_class(sym!("rhythmic-event")) {
            info.grob().warning("stem must have Rhythmic structure");
            return Ok(());
        }

        let Some(stem_duration) = ev.get_property(sym!("duration")).downcast::<Duration>().copied() else {
            return error::misc(
                "Beam_engraver::acknowledge_stem",
                "GNU LilyPond dereferences a null pointer for the duration of a rhythmic event",
                &[],
            );
        };
        let durlog = stem_duration.duration_log();
        if durlog <= 2 {
            ev.warning("stem does not fit in beam");
            match self.prev_start_ev.get() {
                Some(prev_start_ev) => prev_start_ev.warning("beam was started here"),
                None => {
                    return error::misc(
                        "Beam_engraver::acknowledge_stem",
                        "GNU LilyPond dereferences a null pointer for the event that started the beam",
                        &[],
                    );
                }
            }
            // Don't return, since [r4 c8] can just as well be modern notation.
        }

        if self.forced_direction.get() != CENTER {
            set_grob_direction(stem.grob(), self.forced_direction.get())?;
        }

        stem.set_property(sym!("duration-log"), Value::int(i64::from(durlog)))?;
        self.base.last_added_moment.set(tr.now_mom());
        self.base.add_stem(tr, stem, stem_duration)?;
        beam::add_stem(beam.grob(), stem.grob())
    }
}

fn listeners() -> Value {
    translator_listeners!(BeamEngraver, "Beam_engraver";
        "beam" => listen_beam,
    )
}

fn grace_listeners() -> Value {
    translator_listeners!(BeamEngraver, "Grace_beam_engraver";
        "beam" => listen_beam,
    )
}

impl TranslatorImpl for BeamEngraver {
    fn class_name(&self) -> &'static str {
        if self.grace { "Grace_beam_engraver" } else { "Beam_engraver" }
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
            engraver_acknowledgers!(BeamEngraver, "Grace_beam_engraver";
                "stem" => acknowledge_stem,
                "rest" => acknowledge_rest,
            )
        } else {
            engraver_acknowledgers!(BeamEngraver, "Beam_engraver";
                "stem" => acknowledge_stem,
                "rest" => acknowledge_rest,
            )
        };
        lookup_acknowledger(table, sym)
    }

    fn process_music(&self, tr: &'static Translator) -> R<()> {
        if let Some(start_ev) = self.start_ev.get() {
            if self.beam.get().is_some() {
                start_ev.warning("already have a beam");
                return Ok(());
            }

            self.set_melisma(tr, true)?;
            self.prev_start_ev.set(Some(start_ev));
            self.beam.set(Some(make_spanner(tr, "Beam", start_ev.value())?));

            self.base.begin_beam(tr)?;
        }

        self.typeset_beam()?;
        if let Some(stop_ev) = self.stop_ev.get()
            && let Some(beam) = self.beam.get()
        {
            announce_end_grob(tr, beam.grob(), stop_ev.value())?;
        }
        Ok(())
    }

    fn start_translation_timestep(&self, tr: &'static Translator) -> R<()> {
        self.start_ev.set(None);

        if self.beam.get().is_some() {
            self.set_melisma(tr, true)?;
        }
        Ok(())
    }

    fn stop_translation_timestep(&self, tr: &'static Translator) -> R<()> {
        if self.stop_ev.get().is_some() {
            self.base.finished_beam.set(self.beam.get());
            let pattern = self.base.beam_pattern.take();
            self.base.finished_beam_pattern.replace(pattern);
            self.base.finished_beaming_options.set(self.base.beaming_options.get());

            self.stop_ev.set(None);
            self.beam.set(None);
            self.typeset_beam()?;
            self.set_melisma(tr, false)?;
        }
        Ok(())
    }

    fn finalize(&self, _tr: &'static Translator) -> R<()> {
        self.typeset_beam()?;
        if let Some(beam) = self.beam.get() {
            match self.prev_start_ev.get() {
                Some(prev_start_ev) => prev_start_ev.warning("unterminated beam"),
                None => {
                    return error::misc(
                        "Beam_engraver::finalize",
                        "GNU LilyPond dereferences a null pointer for the event that started the beam",
                        &[],
                    );
                }
            }

            // The beam is not typeset.  (It used to be, but that was
            // commented out, reason unknown.)
            beam.suicide();
            self.base.beam_pattern.replace(None);
        }
        Ok(())
    }
}

pub(crate) fn init() {
    add_translator("Beam_engraver", listeners(), BeamEngraver::create);
    add_translator("Grace_beam_engraver", grace_listeners(), BeamEngraver::create_grace);
}
