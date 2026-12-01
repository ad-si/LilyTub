//! lily/accidental-engraver.cc
//!
//! `localAlterations` is changed at run time: references to it in grobs
//! must always hold deep copies.

use std::any::Any;
use std::cell::{Cell, RefCell};

use lilytub_scheme::{R, Value, apply, equal, sym};

use crate::context::{Context, find_context_above, measure_number, note_end_mom, preorder_walk};
use crate::duration::Duration;
use crate::engraver::{GrobInfo, lookup_acknowledger, make_item};
use crate::engraver_acknowledgers;
use crate::geometry::{Axis, Direction, LEFT, RIGHT, START};
use crate::grob::{Grob, Item, Spanner};
use crate::layout::{accidental_placement, separation_item, side_position_interface, tie};
use crate::pitch::Pitch;
use crate::prob::{Prob, deep_copy};
use crate::scm::{from_rational, to_bool};
use crate::translator::{Translator, TranslatorImpl, add_translator};
use crate::type_check::print_scm_val;
use crate::warn;

#[derive(Clone, Copy)]
struct AccidentalEntry {
    done: bool,
    melodic: &'static Prob,
    accidental: Option<&'static Grob>,
    origin: &'static Context,
    origin_engraver: &'static Translator,
    head: &'static Grob,
    tied: bool,
}

pub struct AccidentalEngraver {
    last_keysig: Cell<Value>,
    left_objects: RefCell<Vec<&'static Grob>>,
    // Nothing ever enters this list upstream either.
    right_objects: RefCell<Vec<&'static Grob>>,
    accidental_placement: Cell<Option<Item>>,
    accidentals: RefCell<Vec<AccidentalEntry>>,
    ties: RefCell<Vec<Spanner>>,
    note_columns: RefCell<Vec<Item>>,
}

#[derive(Clone, Copy, Default)]
struct AccidentalResult {
    need_acc: bool,
    need_restore: bool,
}

impl AccidentalResult {
    /// The result of an accidental rule: `(need-restore . need-acc)`.
    fn from_value(scm: Value) -> R<AccidentalResult> {
        let need_restore = to_bool(scm.car()?);
        let need_acc = to_bool(scm.cdr()?);
        Ok(AccidentalResult { need_acc, need_restore })
    }

    fn score(&self) -> i32 {
        i32::from(self.need_acc) + i32::from(self.need_restore)
    }
}

fn check_pitch_against_rules(pitch: &Pitch, origin: &'static Context, rules: Value, bar_number: i32) -> R<AccidentalResult> {
    let mut result = AccidentalResult::default();
    let pitch_scm = pitch.to_value();
    let barnum_scm = Value::int(bar_number as i64);
    let mut origin = origin;

    if let Some(first) = rules.as_pair()
        && !first.car().is_symbol()
    {
        // Upstream asserts that the offending element is a string.
        let Some(text) = first.car().as_string() else {
            return lilytub_scheme::error::misc(
                "Accidental_engraver",
                "accidental typesetting list must begin with context-name: ~S",
                &[first.car()],
            );
        };
        warn::warning(&format!("accidental typesetting list must begin with context-name: {text}"), "");
    }

    let mut rules = rules;
    while let Some(p) = rules.as_pair() {
        let rule = p.car();
        if rule.is_procedure() {
            let rule_result_scm = apply(rule, &[origin.value(), pitch_scm, barnum_scm])?;
            let rule_result = AccidentalResult::from_value(rule_result_scm)?;

            result.need_acc |= rule_result.need_acc;
            result.need_restore |= rule_result.need_restore;
        } else if rule.is_symbol() {
            // A context name: continue with the parent context of that name.
            if let Some(dad) = find_context_above(Some(origin), rule, "")? {
                origin = dad;
            }
        } else {
            warn::warning(&format!("procedure or context-name expected for accidental rule, found {}", print_scm_val(rule)), "");
        }
        rules = p.cdr();
    }

    Ok(result)
}

/// `ly_assoc_prepend_x`: inserts at the front, removing a duplicate.
fn assoc_prepend_x(alist: Value, key: Value, val: Value) -> R {
    let rest = apply(lilytub_scheme::module::core_ref("assoc-remove!"), &[alist, key])?;
    Ok(Value::cons(Value::cons(key, val), rest))
}

impl AccidentalEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(AccidentalEngraver {
            last_keysig: Cell::new(Value::NIL),
            left_objects: RefCell::new(Vec::new()),
            right_objects: RefCell::new(Vec::new()),
            accidental_placement: Cell::new(None),
            accidentals: RefCell::new(Vec::new()),
            ties: RefCell::new(Vec::new()),
            note_columns: RefCell::new(Vec::new()),
        }))
    }

    fn update_local_key_signature(&self, tr: &'static Translator, new_sig: Value) -> R<()> {
        self.last_keysig.set(new_sig);
        let mut status = Ok(());
        preorder_walk(tr.context(), &mut |ctx| {
            if status.is_ok() {
                status = ctx.set_property(sym!("localAlterations"), deep_copy(new_sig));
            }
        });
        status?;

        // Reset the parent contexts, so that e.g. piano-accidentals do not
        // remember old cross-staff accidentals after a key signature change.
        let mut trans = tr.context().get_parent();
        while let Some(c) = trans {
            if c.here_defined(sym!("localAlterations")).is_none() {
                break;
            }
            c.set_property(sym!("localAlterations"), deep_copy(self.last_keysig.get()))?;
            trans = c.get_parent();
        }
        Ok(())
    }

    fn create_accidental(&self, tr: &'static Translator, index: usize, restore_natural: bool, cautionary: bool) -> R<()> {
        let entry = self.accidentals.borrow()[index];
        let note = entry.melodic;
        let support = entry.head;
        let suggest = entry.origin.get_property(sym!("suggestAccidentals"));
        let bsuggest = to_bool(suggest);
        let a = if bsuggest || (cautionary && suggest == sym!("cautionary")) {
            self.make_suggested_accidental(note, support, entry.origin_engraver)?
        } else {
            self.make_standard_accidental(tr, note, support, entry.origin_engraver, cautionary)?
        };

        if restore_natural && to_bool(tr.get_property(sym!("extraNatural"))) {
            a.set_property(sym!("restore-first"), Value::TRUE)?;
        }

        self.accidentals.borrow_mut()[index].accidental = Some(a);
        Ok(())
    }

    fn make_standard_accidental(
        &self,
        tr: &'static Translator,
        _note: &'static Prob,
        note_head: &'static Grob,
        trans: &'static Translator,
        cautionary: bool,
    ) -> R<&'static Grob> {
        // The accidental is made at the level of the originating Voice, so
        // that it gets the property settings for Accidental from there.
        let a = make_item(trans, if cautionary { "AccidentalCautionary" } else { "Accidental" }, note_head.self_scm())?.grob();

        // The accidentals support the arpeggio, which so ends up left of
        // them.
        let left_objects: Vec<&'static Grob> = self.left_objects.borrow().clone();
        for left in left_objects {
            if equal(left.get_property(sym!("side-axis"))?, Axis::X.to_value()) {
                side_position_interface::add_support(left, a)?;
            }
        }

        let right_objects: Vec<&'static Grob> = self.right_objects.borrow().clone();
        for right in right_objects {
            side_position_interface::add_support(a, right)?;
        }

        a.set_y_parent(Some(note_head));

        let placement = match self.accidental_placement.get() {
            Some(placement) => placement,
            None => {
                let placement = make_item(tr, "AccidentalPlacement", a.self_scm())?;
                self.accidental_placement.set(Some(placement));
                placement
            }
        };

        // Upstream hashes the address of the originating engraver.
        accidental_placement::add_accidental(
            placement.grob(),
            a,
            tr.get_property(sym!("accidentalGrouping")) == sym!("voice"),
            std::ptr::from_ref(trans) as usize,
        )?;

        note_head.set_object(sym!("accidental-grob"), a.self_scm());

        Ok(a)
    }

    fn make_suggested_accidental(&self, _note: &'static Prob, note_head: &'static Grob, trans: &'static Translator) -> R<&'static Grob> {
        let a = make_item(trans, "AccidentalSuggestion", note_head.self_scm())?.grob();

        side_position_interface::add_support(a, note_head)?;
        if let Some(stem) = Grob::unsmob(a.get_object(sym!("stem"))?) {
            side_position_interface::add_support(a, stem)?;
        }

        a.set_x_parent(Some(note_head));
        Ok(a)
    }

    fn acknowledge_accidental_participating_head(&self, tr: &'static Translator, info: GrobInfo) -> R<()> {
        let Some(note) = info.event_cause()? else { return Ok(()) };
        // Accidentals on string harmonics can be skipped; non-printing
        // voices like NullVoice get none.
        if (to_bool(tr.get_property(sym!("harmonicAccidentals"))) || info.grob().get_property(sym!("style"))? != sym!("harmonic"))
            && !to_bool(info.origin_engraver().context().get_property(sym!("nullAccidentals")))
        {
            let origin_engraver = info.origin_engraver();
            self.accidentals.borrow_mut().push(AccidentalEntry {
                done: false,
                melodic: note,
                accidental: None,
                origin: origin_engraver.context(),
                origin_engraver,
                head: info.grob(),
                tied: false,
            });
        }
        Ok(())
    }

    fn acknowledge_end_tie(&self, _tr: &'static Translator, info: GrobInfo) -> R<()> {
        self.ties.borrow_mut().push(info.spanner_arg()?);
        Ok(())
    }

    fn acknowledge_note_column(&self, _tr: &'static Translator, info: GrobInfo) -> R<()> {
        self.note_columns.borrow_mut().push(info.item_arg()?);
        Ok(())
    }

    fn acknowledge_arpeggio(&self, _tr: &'static Translator, info: GrobInfo) -> R<()> {
        self.left_objects.borrow_mut().push(info.grob());
        Ok(())
    }

    fn acknowledge_finger(&self, _tr: &'static Translator, info: GrobInfo) -> R<()> {
        self.left_objects.borrow_mut().push(info.grob());
        Ok(())
    }
}

impl TranslatorImpl for AccidentalEngraver {
    fn class_name(&self) -> &'static str {
        "Accidental_engraver"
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
        let table = if start_end == START {
            engraver_acknowledgers!(AccidentalEngraver, "Accidental_engraver";
                "accidental_participating_head" => acknowledge_accidental_participating_head,
                "arpeggio" => acknowledge_arpeggio,
                "chord_bracket" => acknowledge_arpeggio,
                "chord_slur" => acknowledge_arpeggio,
                "finger" => acknowledge_finger,
                "note_column" => acknowledge_note_column,
            )
        } else {
            engraver_acknowledgers!(AccidentalEngraver, "Accidental_engraver";
                "tie" => acknowledge_end_tie,
            )
        };
        lookup_acknowledger(table, sym)
    }

    fn process_music(&self, tr: &'static Translator) -> R<()> {
        let sig = tr.get_property(sym!("keyAlterations"));
        if self.last_keysig.get() != sig {
            self.update_local_key_signature(tr, sig)?;
        }
        Ok(())
    }

    fn process_acknowledged(&self, tr: &'static Translator) -> R<()> {
        if self.accidentals.borrow().last().is_some_and(|last| !last.done) {
            let accidental_rules = tr.get_property(sym!("autoAccidentals"));
            let cautionary_rules = tr.get_property(sym!("autoCautionaries"));
            let barnum = measure_number(tr.context());

            let count = self.accidentals.borrow().len();
            for i in 0..count {
                let entry = self.accidentals.borrow()[i];
                if entry.done {
                    continue;
                }
                self.accidentals.borrow_mut()[i].done = true;

                let note = entry.melodic;
                let origin = entry.origin;

                let Some(pitch) = note.get_property(sym!("pitch")).downcast::<Pitch>() else { continue };

                let mut acc = check_pitch_against_rules(pitch, origin, accidental_rules, barnum)?;
                let caut = check_pitch_against_rules(pitch, origin, cautionary_rules, barnum)?;

                let mut cautionary = to_bool(note.get_property(sym!("cautionary")));
                if caut.score() > acc.score() {
                    acc.need_acc |= caut.need_acc;
                    acc.need_restore |= caut.need_restore;

                    cautionary = true;
                }

                let forced = to_bool(note.get_property(sym!("force-accidental")));
                if !acc.need_acc && forced {
                    acc.need_acc = true;
                }

                // Ties cannot be looked for here: they are not guaranteed
                // to arrive before the notes.
                if !note.in_event_class(sym!("trill-span-event")) {
                    if acc.need_acc {
                        self.create_accidental(tr, i, acc.need_restore, cautionary)?;
                    }

                    if forced || cautionary {
                        // Upstream dereferences the accidental without
                        // checking; there is none when a cautionary rule
                        // asks for a restoration only.
                        let Some(accidental) = self.accidentals.borrow()[i].accidental else {
                            return lilytub_scheme::error::misc("Accidental_engraver", "cautionary accidental without accidental", &[]);
                        };
                        accidental.set_property(sym!("forced"), Value::TRUE)?;
                    }
                }
            }
        }
        Ok(())
    }

    fn finalize(&self, _tr: &'static Translator) -> R<()> {
        self.last_keysig.set(Value::NIL);
        Ok(())
    }

    fn stop_translation_timestep(&self, tr: &'static Translator) -> R<()> {
        let mut j = self.ties.borrow().len();
        while j > 0 {
            j -= 1;
            let tie = self.ties.borrow()[j];
            let r = tie::head(tie, RIGHT)?;
            let l = tie::head(tie, LEFT)?;
            if let (Some(l), Some(r)) = (l, r) {
                // Accidentals are not marked as tied when the pitch is not
                // actually the same, as in enharmonic ties.
                let le = l.event_cause()?;
                let re = r.event_cause()?;
                if let (Some(le), Some(re)) = (le, re)
                    && !equal(le.get_property(sym!("pitch")), re.get_property(sym!("pitch")))
                {
                    continue;
                }
            }

            let mut i = self.accidentals.borrow().len();
            while i > 0 {
                i -= 1;
                let entry = self.accidentals.borrow()[i];
                if r.is_some_and(|r| entry.head == r.grob()) {
                    if let Some(g) = entry.accidental {
                        g.set_object(sym!("tie"), tie.self_scm());
                        self.accidentals.borrow_mut()[i].tied = true;
                    }
                    self.ties.borrow_mut().remove(j);
                    break;
                }
            }
        }

        let mut i = self.accidentals.borrow().len();
        while i > 0 {
            i -= 1;
            let entry = self.accidentals.borrow()[i];
            let note = entry.melodic;

            let barnum = measure_number(entry.origin);

            let Some(pitch) = note.get_property(sym!("pitch")).downcast::<Pitch>() else { continue };

            let n = pitch.notename();
            let o = pitch.octave();
            let a = pitch.alteration();
            let key = Value::cons(Value::int(o as i64), Value::int(n as i64));

            let dur = note.get_property(sym!("duration")).downcast::<Duration>();
            let end_mom = note_end_mom(tr.context(), dur);
            let position = Value::cons(Value::int(barnum as i64), end_mom.to_value());

            let mut origin = Some(entry.origin);
            while let Some(c) = origin {
                let Some((_, mut localsig)) = c.where_defined(sym!("localAlterations")) else { break };
                let forced = match entry.accidental {
                    Some(accidental) if entry.tied => to_bool(accidental.get_property(sym!("forced"))?),
                    _ => false,
                };
                if entry.tied && !forced {
                    // Remember an alteration that is different both from
                    // that of the tied note and of the key signature.
                    localsig = assoc_prepend_x(localsig, key, Value::cons(sym!("tied"), position))?;
                } else {
                    // Upstream: not really correct if there is more than
                    // one note head with the same note name.
                    localsig = assoc_prepend_x(localsig, key, Value::cons(from_rational(a)?, position))?;
                }

                // The signature is set in this context even if it was found
                // in a context above.
                c.set_property(sym!("localAlterations"), localsig)?;

                origin = c.get_parent();
            }
        }

        if let Some(placement) = self.accidental_placement.get() {
            let note_columns: Vec<Item> = self.note_columns.borrow().clone();
            for column in note_columns {
                separation_item::add_conditional_item(column.grob(), placement.grob())?;
            }
        }

        self.accidental_placement.set(None);
        self.accidentals.borrow_mut().clear();
        self.note_columns.borrow_mut().clear();
        self.left_objects.borrow_mut().clear();
        self.right_objects.borrow_mut().clear();
        Ok(())
    }
}

pub(crate) fn init() {
    add_translator("Accidental_engraver", Value::NIL, AccidentalEngraver::create);
}
