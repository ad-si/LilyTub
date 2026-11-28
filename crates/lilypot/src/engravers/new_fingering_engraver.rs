//! lily/new-fingering-engraver.cc

use std::any::Any;
use std::cell::{Cell, RefCell};

use lilypot_scheme::{R, Value, number, sym};

use crate::context::Context;
use crate::cxx_sort;
use crate::engraver::{GrobInfo, lookup_acknowledger, make_item, make_item_sym};
use crate::engravers::script_engraver::make_script_from_event;
use crate::geometry::{Axis, CENTER, DOWN, Direction, LEFT, RIGHT, START, UP};
use crate::grob::{Grob, Item};
use crate::layout::{rhythmic_head, self_alignment_interface, side_position_interface};
use crate::prob::{Prob, as_stream_event};
use crate::scm::{to_bool, to_i32, to_real};
use crate::translator::{Translator, TranslatorImpl, add_translator};
use crate::{engraver_acknowledgers, warn};

#[derive(Clone, Copy)]
struct FingerTuple {
    head: Option<&'static Grob>,
    script: &'static Grob,
    finger_event: Option<&'static Prob>,
    position: i32,
}

pub struct NewFingeringEngraver {
    fingerings: RefCell<Vec<FingerTuple>>,
    stroke_fingerings: RefCell<Vec<FingerTuple>>,
    articulations: RefCell<Vec<FingerTuple>>,
    string_numbers: RefCell<Vec<FingerTuple>>,
    heads: RefCell<Vec<&'static Grob>>,
    accidentals: RefCell<Vec<&'static Grob>>,
    stem: Cell<Option<&'static Grob>>,
    note_column: Cell<Option<Item>>,
}

/// Which of the lists of fingering-like scripts a grob goes to.
#[derive(Clone, Copy)]
enum TupleVector {
    Fingerings,
    StringNumbers,
    StrokeFingerings,
}

impl NewFingeringEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(NewFingeringEngraver {
            fingerings: RefCell::new(Vec::new()),
            stroke_fingerings: RefCell::new(Vec::new()),
            articulations: RefCell::new(Vec::new()),
            string_numbers: RefCell::new(Vec::new()),
            heads: RefCell::new(Vec::new()),
            accidentals: RefCell::new(Vec::new()),
            stem: Cell::new(None),
            note_column: Cell::new(None),
        }))
    }

    fn tuple_vector(&self, which: TupleVector) -> &RefCell<Vec<FingerTuple>> {
        match which {
            TupleVector::Fingerings => &self.fingerings,
            TupleVector::StringNumbers => &self.string_numbers,
            TupleVector::StrokeFingerings => &self.stroke_fingerings,
        }
    }

    fn acknowledge_inline_accidental(&self, _tr: &'static Translator, inf: GrobInfo) -> R<()> {
        self.accidentals.borrow_mut().push(inf.grob());
        Ok(())
    }

    fn acknowledge_rhythmic_head(&self, tr: &'static Translator, inf: GrobInfo) -> R<()> {
        let Some(note_ev) = inf.event_cause()? else { return Ok(()) };

        let arts = note_ev.get_property(sym!("articulations"));
        let mut s = arts;
        while let Some(p) = s.as_pair() {
            s = p.cdr();
            let Some(ev) = as_stream_event(p.car()) else { continue };

            if ev.in_event_class(sym!("fingering-event")) {
                self.add_fingering(tr, inf.grob(), sym!("Fingering"), TupleVector::Fingerings, ev)?;
            } else if ev.in_event_class(sym!("text-script-event")) {
                ev.warning("cannot add text scripts to individual note heads");
            } else if ev.in_event_class(sym!("script-event")) {
                self.add_script(tr, inf.grob(), ev)?;
            } else if ev.in_event_class(sym!("string-number-event")) {
                self.add_fingering(tr, inf.grob(), sym!("StringNumber"), TupleVector::StringNumbers, ev)?;
            } else if ev.in_event_class(sym!("stroke-finger-event")) {
                self.add_fingering(tr, inf.grob(), sym!("StrokeFinger"), TupleVector::StrokeFingerings, ev)?;
            } else if ev.in_event_class(sym!("harmonic-event")) {
                inf.grob().set_property(sym!("style"), sym!("harmonic"))?;
                let d = Grob::unsmob(inf.grob().get_object(sym!("dot"))?);
                if let Some(d) = d
                    && !to_bool(tr.get_property(sym!("harmonicDots")))
                {
                    d.suicide();
                }
            }
        }

        self.heads.borrow_mut().push(inf.grob());
        Ok(())
    }

    fn acknowledge_stem(&self, _tr: &'static Translator, inf: GrobInfo) -> R<()> {
        self.stem.set(Some(inf.grob()));
        Ok(())
    }

    fn acknowledge_note_column(&self, _tr: &'static Translator, inf: GrobInfo) -> R<()> {
        self.note_column.set(Some(inf.item_arg()?));
        Ok(())
    }

    fn add_script(&self, tr: &'static Translator, head: &'static Grob, event: &'static Prob) -> R<()> {
        let g = make_item(tr, "Script", event.value())?.grob();
        make_script_from_event(g, tr.context(), event.get_property(sym!("articulation-type")), 0)?;
        g.set_x_parent(Some(head));

        let forced_dir = event.get_property(sym!("direction"));
        if Direction::from_value(forced_dir) != CENTER {
            g.set_property(sym!("direction"), forced_dir)?;
        }

        self.articulations.borrow_mut().push(FingerTuple { head: None, script: g, finger_event: None, position: 0 });
        Ok(())
    }

    fn add_fingering(
        &self,
        tr: &'static Translator,
        head: &'static Grob,
        grob_sym: Value,
        which: TupleVector,
        event: &'static Prob,
    ) -> R<()> {
        let script = make_item_sym(tr, grob_sym, event.value())?.grob();
        side_position_interface::add_support(script, head)?;
        self.tuple_vector(which).borrow_mut().push(FingerTuple { head: Some(head), script, finger_event: Some(event), position: 0 });
        Ok(())
    }

    /// Positions the scripts of one list.  Upstream modifies the list in
    /// place and its caller clears it afterwards; here the caller hands the
    /// list over.
    fn position_scripts(&self, orientations: Value, mut scripts: Vec<FingerTuple>) -> R<()> {
        // Every tuple of these lists was made by add_fingering.
        let head_of = |ft: &FingerTuple| ft.head.expect("fingering with a note head");
        let heads: Vec<&'static Grob> = self.heads.borrow().clone();
        let stem = self.stem.get();

        for ft in &scripts {
            if let Some(stem) = stem {
                side_position_interface::add_support(ft.script, stem)?;
                if let Some(flag) = Grob::unsmob(stem.get_object(sym!("flag"))?) {
                    side_position_interface::add_support(ft.script, flag)?;
                }
            }
        }

        // This is not extremely elegant, but we have to do a little
        // formatting here, because the parent/child relations should be
        // known before we move on to the next time step.
        //
        // A more sophisticated approach would be to set both X and Y
        // parents to the note head, and write a more flexible function for
        // positioning the fingerings, setting both X and Y coordinates.
        for ft in scripts.iter_mut() {
            ft.position = to_i32(head_of(ft).get_property(sym!("staff-position"))?);
        }

        for ft in scripts.iter().rev() {
            for head in heads.iter().rev() {
                side_position_interface::add_support(ft.script, head)?;
            }
        }

        let mut up: Vec<FingerTuple> = Vec::new();
        let mut down: Vec<FingerTuple> = Vec::new();
        let mut horiz: Vec<FingerTuple> = Vec::new();
        for i in (0..scripts.len()).rev() {
            let d = scripts[i].finger_event.expect("fingering with an event").get_property(sym!("direction"));
            let d = Direction::from_value(d);
            if d != CENTER {
                if d == UP { &mut up } else { &mut down }.push(scripts[i]);
                scripts.remove(i);
            }
        }

        cxx_sort::sort_by_less(&mut scripts, |a, b| a.position < b.position);

        let memq = |name: Value| orientations.iter().any(|o| o == name);
        let up_p = memq(sym!("up"));
        let down_p = memq(sym!("down"));
        let left_p = memq(sym!("left"));
        let right_p = memq(sym!("right"));
        let hordir = if right_p { RIGHT } else { LEFT };
        if left_p || right_p {
            if up_p && up.is_empty() && !scripts.is_empty() {
                up.push(scripts.pop().expect("nonempty"));
            }

            if down_p && down.is_empty() && !scripts.is_empty() {
                down.push(scripts.remove(0));
            }

            horiz.extend(scripts.iter().copied());
        } else if up_p && down_p {
            let center = scripts.len() / 2;
            down.extend(scripts[..center].iter().copied());
            up.extend(scripts[center..].iter().copied());
        } else if up_p {
            up.append(&mut scripts);
        } else {
            if !down_p {
                warn::warning("no placement found for fingerings", "");
                warn::warning("placing below", "");
            }
            down.append(&mut scripts);
        }

        for ft in &horiz {
            let f = ft.script;
            let head = head_of(ft);
            f.set_x_parent(Some(head));
            f.set_y_parent(Some(head));
            f.set_property(sym!("avoid-slur"), sym!("inside"))?;
            if hordir == LEFT && Grob::unsmob(head.get_object(sym!("accidental-grob"))?).is_some() {
                let accidental = Grob::unsmob(head.get_object(sym!("accidental-grob"))?).expect("accidental grob");
                side_position_interface::add_support(f, accidental)?;
            } else if rhythmic_head::dot_count(head)? != 0 {
                for h in &heads {
                    if let Some(d) = Grob::unsmob(h.get_object(sym!("dot"))?) {
                        side_position_interface::add_support(f, d)?;
                    }
                }
            }

            if horiz.len() > 1 {
                // -> FingeringColumn.  Upstream: "Ouch, should do this in
                // the typesetting phase."
                if let Some(stil) = f.get_stencil()? {
                    let mut aligned = *stil;
                    aligned.align_to(Axis::Y, CENTER.sign())?;
                    f.set_property(sym!("stencil"), aligned.to_value())?;
                }
            } else {
                let mut self_align_y = self_alignment_interface::aligned_on_parent(f, Axis::Y)?;
                let yoff = f.get_property(sym!("Y-offset"))?;
                if number::is_number(yoff) {
                    self_align_y += to_real(yoff, 0.0);
                }
                f.set_property(sym!("Y-offset"), Value::real(self_align_y))?;
            }
            side_position_interface::set_axis(f, Axis::X)?;

            f.set_property(sym!("direction"), hordir.to_value())?;
        }

        let note_column = self.note_column.get().map(|nc| nc.grob());
        for (d, vertical) in [(DOWN, &down), (UP, &up)] {
            for ft in vertical {
                let f = ft.script;
                let finger_prio = f.get_property_int(sym!("script-priority"), 200)?;

                if heads.len() > 1 && to_bool(f.get_property(sym!("X-align-on-main-noteheads"))?) {
                    f.set_x_parent(note_column);
                } else {
                    f.set_x_parent(Some(head_of(ft)));
                    if heads.len() > 1 {
                        let accidentals: Vec<&'static Grob> = self.accidentals.borrow().clone();
                        for accidental in accidentals {
                            side_position_interface::add_support(f, accidental)?;
                        }
                    }
                }

                f.set_property(sym!("script-priority"), Value::int((finger_prio + d.0 * ft.position) as i64))?;

                self_alignment_interface::set_aligned_on_parent(f, Axis::X)?;
                side_position_interface::set_axis(f, Axis::Y)?;

                f.set_property(sym!("direction"), d.to_value())?;
            }
        }
        Ok(())
    }

    fn position_all(&self, tr: &'static Translator) -> R<()> {
        for (list, orientations) in [
            (&self.fingerings, sym!("fingeringOrientations")),
            (&self.string_numbers, sym!("stringNumberOrientations")),
            (&self.stroke_fingerings, sym!("strokeFingerOrientations")),
        ] {
            if !list.borrow().is_empty() {
                let scripts = std::mem::take(&mut *list.borrow_mut());
                self.position_scripts(tr.get_property(orientations), scripts)?;
            }
        }

        let articulations = std::mem::take(&mut *self.articulations.borrow_mut());
        let stem = self.stem.get();
        for ft in articulations.iter().rev() {
            let script = ft.script;

            let accidentals = std::mem::take(&mut *self.accidentals.borrow_mut());
            for accidental in accidentals {
                side_position_interface::add_support(script, accidental)?;
            }
            let heads: Vec<&'static Grob> = self.heads.borrow().clone();
            for head in heads.iter().rev() {
                side_position_interface::add_support(script, head)?;
            }

            if let Some(stem) = stem
                && Direction::from_value(script.get_property(sym!("side-relative-direction"))?) != CENTER
            {
                script.set_object(sym!("direction-source"), stem.self_scm());
            }

            if let Some(stem) = stem
                && to_bool(script.get_property(sym!("add-stem-support"))?)
            {
                side_position_interface::add_support(script, stem)?;
            }
        }
        Ok(())
    }
}

impl TranslatorImpl for NewFingeringEngraver {
    fn class_name(&self) -> &'static str {
        "New_fingering_engraver"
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
        let table = engraver_acknowledgers!(NewFingeringEngraver, "New_fingering_engraver";
            "rhythmic_head" => acknowledge_rhythmic_head,
            "inline_accidental" => acknowledge_inline_accidental,
            "stem" => acknowledge_stem,
            "note_column" => acknowledge_note_column,
        );
        lookup_acknowledger(table, sym)
    }

    fn stop_translation_timestep(&self, tr: &'static Translator) -> R<()> {
        self.position_all(tr)?;
        self.stem.set(None);
        self.note_column.set(None);
        self.heads.borrow_mut().clear();
        self.accidentals.borrow_mut().clear();
        Ok(())
    }
}

pub(crate) fn init() {
    add_translator("New_fingering_engraver", Value::NIL, NewFingeringEngraver::create);
}
