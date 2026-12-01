//! lily/ambitus-engraver.cc, with `Pitch_interval` of lily/pitch-interval.cc
//! (used by this engraver only).

use std::any::Any;
use std::cell::Cell;

use lilytub_scheme::{R, Value, apply, sym};

use crate::context::Context;
use crate::engraver::{GrobInfo, lookup_acknowledger, make_item};
use crate::engraver_acknowledgers;
use crate::general::assoc;
use crate::geometry::{DOWN, Direction, Drul, LEFT, RIGHT, START, UP};
use crate::grob::{Item, pointer_group_interface};
use crate::layout::{accidental_placement, axis_group_interface, separation_item};
use crate::pitch::Pitch;
use crate::prob::Prob;
use crate::rational::Rational;
use crate::scm::{is_integer, is_rational, to_bool, to_i32, to_rational};
use crate::translator::{Translator, TranslatorImpl, add_translator};

/// `Pitch_interval`: the lowest and the highest pitch seen, by sound.
#[derive(Clone, Copy)]
struct PitchInterval(Drul<Pitch>);

impl PitchInterval {
    fn new() -> PitchInterval {
        PitchInterval(Drul::new(Pitch::new(100, 0, Rational::ZERO), Pitch::new(-100, 0, Rational::ZERO)))
    }

    fn is_empty(&self) -> bool {
        self.0[LEFT] > self.0[RIGHT]
    }

    /// Returns in which directions the pitch extended the interval.
    fn add_point(&mut self, p: Pitch) -> Drul<bool> {
        let mut expansions = Drul::new(false, false);
        if self.0[LEFT].tone_pitch() > p.tone_pitch() {
            self.0[LEFT] = p;
            expansions[LEFT] = true;
        }
        if self.0[RIGHT].tone_pitch() < p.tone_pitch() {
            self.0[RIGHT] = p;
            expansions[RIGHT] = true;
        }
        expansions
    }
}

pub struct AmbitusEngraver {
    ambitus: Cell<Option<Item>>,
    group: Cell<Option<Item>>,
    heads: Cell<Drul<Option<Item>>>,
    accidentals: Cell<Drul<Option<Item>>>,
    causes: Cell<Drul<Option<&'static Prob>>>,
    pitch_interval: Cell<PitchInterval>,
    is_typeset: Cell<bool>,
    // Upstream leaves this uninitialized; it is set in the first time step.
    start_c0: Cell<i32>,
    start_key_sig: Cell<Value>,
}

/// Upstream dereferences pointers that are null when the engraver never
/// saw a time step.
fn missing<T>() -> R<T> {
    lilytub_scheme::error::misc("Ambitus_engraver", "the ambitus has not been created", &[])
}

impl AmbitusEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(AmbitusEngraver {
            ambitus: Cell::new(None),
            group: Cell::new(None),
            heads: Cell::new(Drul::new(None, None)),
            accidentals: Cell::new(Drul::new(None, None)),
            causes: Cell::new(Drul::new(None, None)),
            pitch_interval: Cell::new(PitchInterval::new()),
            is_typeset: Cell::new(false),
            start_c0: Cell::new(0),
            start_key_sig: Cell::new(Value::NIL),
        }))
    }

    fn create_ambitus(&self, tr: &'static Translator) -> R<()> {
        let ambitus = make_item(tr, "AmbitusLine", Value::NIL)?;
        self.ambitus.set(Some(ambitus));
        let group = make_item(tr, "Ambitus", Value::NIL)?;
        self.group.set(Some(group));
        let mut heads = Drul::new(None, None);
        let mut accidentals = Drul::new(None, None);
        for d in [DOWN, UP] {
            let head = make_item(tr, "AmbitusNoteHead", Value::NIL)?;
            heads[d] = Some(head);
            self.heads.set(heads);
            let accidental = make_item(tr, "AmbitusAccidental", Value::NIL)?;
            accidentals[d] = Some(accidental);
            self.accidentals.set(accidentals);
            accidental.set_y_parent(Some(head.grob()));
            head.set_object(sym!("accidental-grob"), accidental.self_scm());
            axis_group_interface::add_element(group.grob(), head.grob())?;
            axis_group_interface::add_element(group.grob(), accidental.grob())?;
        }

        ambitus.set_x_parent(heads[DOWN].map(Item::grob));
        axis_group_interface::add_element(group.grob(), ambitus.grob())?;

        self.is_typeset.set(false);
        Ok(())
    }

    fn acknowledge_note_head(&self, _tr: &'static Translator, info: GrobInfo) -> R<()> {
        let Some(nr) = info.event_cause()? else { return Ok(()) };
        if nr.in_event_class(sym!("note-event")) && !to_bool(info.grob().get_property(sym!("ignore-ambitus"))?) {
            // In a percussion context, note heads have no pitch.
            let Some(pitch) = nr.get_property(sym!("pitch")).downcast::<Pitch>().copied() else { return Ok(()) };
            let mut interval = self.pitch_interval.get();
            let expands = interval.add_point(pitch);
            self.pitch_interval.set(interval);
            let mut causes = self.causes.get();
            if expands[UP] {
                causes[UP] = Some(nr);
            }
            if expands[DOWN] {
                causes[DOWN] = Some(nr);
            }
            self.causes.set(causes);
        }
        Ok(())
    }
}

impl TranslatorImpl for AmbitusEngraver {
    fn class_name(&self) -> &'static str {
        "Ambitus_engraver"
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
    fn get_acknowledger(&self, sym: Value, start_end: Direction) -> Value {
        if start_end != START {
            return Value::UNDEFINED;
        }
        let table = engraver_acknowledgers!(AmbitusEngraver, "Ambitus_engraver";
            "note_head" => acknowledge_note_head,
        );
        lookup_acknowledger(table, sym)
    }

    fn process_music(&self, tr: &'static Translator) -> R<()> {
        // The ambitus must be created in the very first time step.
        if self.ambitus.get().is_none() {
            self.create_ambitus(tr)?;
        }
        Ok(())
    }

    fn stop_translation_timestep(&self, tr: &'static Translator) -> R<()> {
        if self.ambitus.get().is_some() && !self.is_typeset.get() {
            let c_pos = tr.get_property(sym!("middleCPosition"));
            let cue_pos = tr.get_property(sym!("middleCCuePosition"));
            let int_property = |name: Value| {
                let v = tr.get_property(name);
                if is_integer(v) { to_i32(v) } else { 0 }
            };

            // \ottava reads middleCClefPosition and overrides middleCOffset
            // and middleCPosition, ignoring the values set before.  So the
            // changes of \ottava need not be reverted: the clef position
            // says it all.  (Upstream: this makes \ottava incompatible with
            // non-default offsets and positions; a bug?)
            if tr.get_property(sym!("ottavaStartNow")) == Value::TRUE {
                self.start_c0.set(int_property(sym!("middleCClefPosition")));
            } else if is_integer(c_pos) && !is_integer(cue_pos) {
                self.start_c0.set(to_i32(c_pos));
            } else {
                let clef_pos = int_property(sym!("middleCClefPosition"));
                let offset = int_property(sym!("middleCOffset"));
                self.start_c0.set(clef_pos + offset);
            }

            self.start_key_sig.set(tr.get_property(sym!("keyAlterations")));

            self.is_typeset.set(true);
        }
        Ok(())
    }

    fn finalize(&self, tr: &'static Translator) -> R<()> {
        let heads = self.heads.get();
        let accidentals = self.accidentals.get();
        let pitch_interval = self.pitch_interval.get();
        if let Some(ambitus) = self.ambitus.get()
            && !pitch_interval.is_empty()
        {
            let (Some(group), Some(accidental_down)) = (self.group.get(), accidentals[DOWN]) else { return missing() };
            let accidental_placement = make_item(tr, "AccidentalPlacement", accidental_down.self_scm())?;

            let layout_proc = tr.get_property(sym!("staffLineLayoutFunction"));
            let start_key_sig = self.start_key_sig.get();

            for d in [DOWN, UP] {
                let p = pitch_interval.0[d];
                let (Some(head), Some(accidental), Some(cause)) = (heads[d], accidentals[d], self.causes.get()[d]) else {
                    return missing();
                };

                let pos = if layout_proc.is_procedure() { to_i32(apply(layout_proc, &[p.to_value()])?) } else { p.steps() };

                head.set_property(sym!("cause"), cause.value())?;
                head.set_property(sym!("staff-position"), Value::int((self.start_c0.get() + pos) as i64))?;

                let handle = assoc(Value::cons(Value::int(p.octave() as i64), Value::int(p.notename() as i64)), start_key_sig)
                    .or_else(|| assoc(Value::int(p.notename() as i64), start_key_sig));

                let sig_alter = match handle.and_then(|h| h.as_pair()).map(|h| h.cdr()) {
                    Some(alter) if is_rational(alter) => to_rational(alter),
                    _ => Rational::ZERO,
                };

                let other = pitch_interval.0[-d];

                if sig_alter == p.alteration() && !((p.steps() == other.steps()) && (p.alteration() != other.alteration())) {
                    accidental.suicide();
                    head.set_object(sym!("accidental-grob"), Value::NIL);
                } else {
                    accidental.set_property(sym!("alteration"), crate::scm::from_rational(p.alteration())?)?;
                }
                separation_item::add_conditional_item(head.grob(), accidental_placement.grob())?;
                accidental_placement::add_accidental(accidental_placement.grob(), accidental.grob(), false, 0)?;
                pointer_group_interface::add_grob(ambitus.grob(), sym!("note-heads"), head.grob())?;
            }

            axis_group_interface::add_element(group.grob(), accidental_placement.grob())?;
        } else {
            for d in [DOWN, UP] {
                let (Some(head), Some(accidental)) = (heads[d], accidentals[d]) else { return missing() };
                accidental.suicide();
                head.suicide();
            }

            let Some(ambitus) = self.ambitus.get() else { return missing() };
            ambitus.suicide();
        }
        Ok(())
    }
}

pub(crate) fn init() {
    add_translator("Ambitus_engraver", Value::NIL, AmbitusEngraver::create);
}
