//! lily/stem-engraver.cc

use std::any::Any;
use std::cell::{Cell, RefCell};

use lilytub_scheme::{R, Value, number, sym};

use crate::context::Context;
use crate::duration::{Duration, intlog2};
use crate::engraver::{GrobInfo, lookup_acknowledger, make_item};
use crate::engraver_acknowledgers;
use crate::geometry::{Direction, LEFT, RIGHT, START};
use crate::grob::{Grob, Item};
use crate::layout::{rhythmic_head, stem};
use crate::prob::{Prob, assign_event_once};
use crate::program_option::PROFILE_PROPERTY_ACCESSES;
use crate::scm::scm_to_int;
use crate::translator::{Translator, TranslatorImpl, add_translator};
use crate::translator_listeners;
use crate::warn;

pub struct StemEngraver {
    stem: Cell<Option<&'static Grob>>,
    tremolo: Cell<Option<&'static Grob>>,
    maybe_flags: RefCell<Vec<Item>>,
    tremolo_ev: Cell<Option<&'static Prob>>,
}

/// The error for a place where upstream dereferences a null pointer.
fn null_dereference<T>(function: &str, what: &str) -> R<T> {
    lilytub_scheme::error::misc(function, "~a: GNU LilyPond dereferences a null pointer", &[Value::str(what)])
}

impl StemEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(StemEngraver {
            stem: Cell::new(None),
            tremolo: Cell::new(None),
            maybe_flags: RefCell::new(Vec::new()),
            tremolo_ev: Cell::new(None),
        }))
    }

    fn make_stem(&self, tr: &'static Translator, gi: GrobInfo) -> R<&'static Grob> {
        // The cause of the head is announced as the cause of the stem:
        // the stem needs a rhythmic structure to fit into a beam.
        let stem = make_item(tr, "Stem", gi.grob().self_scm())?.grob();
        self.stem.set(Some(stem));
        make_item(tr, "StemStub", gi.grob().self_scm())?;

        if let Some(tremolo_ev) = self.tremolo_ev.get() {
            // A stem tremolo is never applied to a note by default; it
            // must be requested.  But there is a default for the tremolo
            // value: in `c4:8 c c:` the first and the last (quarter) note
            // both get one tremolo flag.
            let tremolo_type = tremolo_ev.get_property(sym!("tremolo-type"));
            let requested_type = tremolo_type.as_fixnum().and_then(|n| i32::try_from(n).ok()).unwrap_or(8);

            // The duration log comes from the event: the duration-log of
            // a note head is always <= 2.
            let Some(ev) = gi.event_cause()? else {
                return null_dereference("Stem_engraver::make_stem", "note head without an event as its cause");
            };
            let Some(dur) = ev.get_property(sym!("duration")).downcast::<Duration>() else {
                return null_dereference("Stem_engraver::make_stem", "event without a duration");
            };
            if requested_type <= 0 {
                warn::error(&format!("intlog2 with negative argument: {requested_type}"), "");
            }
            let mut tremolo_flags =
                intlog2(i64::from(requested_type)) - 2 - (if dur.duration_log() > 2 { dur.duration_log() - 2 } else { 0 });
            if tremolo_flags <= 0 {
                tremolo_ev.warning("tremolo duration is too long");
                tremolo_flags = 0;
            }

            if tremolo_flags != 0 {
                let tremolo = make_item(tr, "StemTremolo", tremolo_ev.value())?.grob();
                self.tremolo.set(Some(tremolo));

                // The number of tremolo flags is the number of flags of
                // the tremolo-type minus the number of flags of the note
                // itself.
                tremolo.set_property(sym!("flag-count"), Value::int(i64::from(tremolo_flags)))?;
                tremolo.set_x_parent(Some(stem));
                stem.set_object(sym!("tremolo-flag"), tremolo.self_scm());
                tremolo.set_object(sym!("stem"), stem.self_scm());
            }
        }
        Ok(stem)
    }

    fn acknowledge_rhythmic_head(&self, tr: &'static Translator, gi: GrobInfo) -> R<()> {
        if rhythmic_head::get_stem(gi.grob())?.is_some() {
            return Ok(());
        }

        let Some(cause) = gi.event_cause()? else { return Ok(()) };
        let Some(d) = cause.get_property(sym!("duration")).downcast::<Duration>() else { return Ok(()) };

        let stem_grob = match self.stem.get() {
            Some(stem) => stem,
            None => self.make_stem(tr, gi)?,
        };

        let mut ds = stem::duration_log(stem_grob)?;
        let mut dc = d.duration_log();

        // Half notes and quarter notes all have compatible stems.  Longas
        // are done differently (oops?), so they cannot be unified with
        // the other stemmed notes.
        if ds == 1 {
            ds = 2;
        }
        if dc == 1 {
            dc = 2;
        }
        // Whole notes and breves both have no stems.
        if ds == -1 {
            ds = 0;
        }
        if dc == -1 {
            dc = 0;
        }

        if ds != dc {
            cause.warning(&format!(
                "adding note head to incompatible stem (type = {}/{})",
                if ds < 0 { 1i32.wrapping_shl(ds.unsigned_abs()) } else { 1 },
                if ds > 0 { 1i32.wrapping_shl(ds.unsigned_abs()) } else { 1 }
            ));
            cause.warning("maybe input should specify polyphonic voices");
        }

        stem::add_head(stem_grob, gi.grob())?;

        if stem::is_normal_stem(stem_grob)?
            && stem::duration_log(stem_grob)? > 2
            && Grob::unsmob(stem_grob.get_object(sym!("flag"))?).is_none()
        {
            let flag = make_item(tr, "Flag", stem_grob.self_scm())?;
            flag.set_x_parent(Some(stem_grob));
            stem_grob.set_object(sym!("flag"), flag.self_scm());
            self.maybe_flags.borrow_mut().push(flag);
        }
        Ok(())
    }

    fn kill_unused_flags(&self) -> R<()> {
        let maybe_flags: Vec<Item> = self.maybe_flags.borrow().clone();
        for maybe_flag in maybe_flags {
            // Q. (upstream) Why are pointers to killed flags not removed
            // from the vector?
            let Some(parent) = maybe_flag.get_x_parent() else {
                return null_dereference("Stem_engraver::kill_unused_flags", "flag without a stem");
            };
            if Grob::unsmob(parent.get_object(sym!("beam"))?).is_some() {
                maybe_flag.suicide();
            }
        }
        // Not in upstream, which looks at every flag again at each bar
        // line: a killed flag keeps its stem, and killing it again does
        // nothing, so it can be forgotten.  Except when property accesses
        // are counted, as the looks at the stems are counted too.
        if !PROFILE_PROPERTY_ACCESSES.with(Cell::get) {
            self.maybe_flags.borrow_mut().retain(|flag| flag.grob().is_live());
        }
        Ok(())
    }

    fn listen_tremolo(&self, _tr: &'static Translator, ev: &'static Prob) -> R<()> {
        assign_event_once(&self.tremolo_ev, ev);
        Ok(())
    }
}

fn listeners() -> Value {
    translator_listeners!(StemEngraver, "Stem_engraver";
        "tremolo" => listen_tremolo,
    )
}

impl TranslatorImpl for StemEngraver {
    fn class_name(&self) -> &'static str {
        "Stem_engraver"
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
        let table = engraver_acknowledgers!(StemEngraver, "Stem_engraver";
            "rhythmic_head" => acknowledge_rhythmic_head,
        );
        lookup_acknowledger(table, sym)
    }

    fn finalize(&self, _tr: &'static Translator) -> R<()> {
        self.kill_unused_flags()
    }

    fn stop_translation_timestep(&self, tr: &'static Translator) -> R<()> {
        if Grob::unsmob(tr.get_property(sym!("currentBarLine"))).is_some() {
            self.kill_unused_flags()?;
        }

        self.tremolo.set(None);
        if let Some(stem_grob) = self.stem.get() {
            // FIXME upstream: junk these properties.
            let mut prop = tr.get_property(sym!("stemLeftBeamCount"));
            if number::is_number(prop) {
                stem::set_beaming(stem_grob, scm_to_int(prop)?, LEFT)?;
                tr.context().unset_property(sym!("stemLeftBeamCount"))?;
            }
            prop = tr.get_property(sym!("stemRightBeamCount"));
            if number::is_number(prop) {
                stem::set_beaming(stem_grob, scm_to_int(prop)?, RIGHT)?;
                tr.context().unset_property(sym!("stemRightBeamCount"))?;
            }
            self.stem.set(None);
        }
        self.tremolo_ev.set(None);
        Ok(())
    }
}

pub(crate) fn init() {
    add_translator("Stem_engraver", listeners(), StemEngraver::create);
}
