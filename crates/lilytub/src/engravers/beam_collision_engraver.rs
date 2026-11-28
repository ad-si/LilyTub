//! lily/beam-collision-engraver.cc

use std::any::Any;
use std::cell::RefCell;

use lilytub_scheme::{R, Value, sym};

use crate::context::Context;
use crate::cxx_sort;
use crate::engraver::{GrobInfo, lookup_acknowledger};
use crate::engraver_acknowledgers;
use crate::geometry::{Direction, LEFT, RIGHT, START};
use crate::grob::{Grob, IntervalT, pointer_group_interface};
use crate::translator::{Translator, TranslatorImpl, add_translator};

/// A grob with the context of the engraver that made it.
#[derive(Clone, Copy)]
struct GrobWithContext {
    grob: &'static Grob,
    context: &'static Context,
}

impl GrobWithContext {
    fn new(info: GrobInfo) -> GrobWithContext {
        GrobWithContext { grob: info.grob(), context: info.origin_engraver().context() }
    }
}

pub struct BeamCollisionEngraver {
    beams: RefCell<Vec<GrobWithContext>>,
    covered_grobs: RefCell<Vec<GrobWithContext>>,
}

/// `std::sort` with `grob_less`.
fn sort_by_grob_less(items: &mut [GrobWithContext]) -> R<()> {
    cxx_sort::sort_by(items, |a, b| Grob::less(a.grob, b.grob))
}

impl BeamCollisionEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(BeamCollisionEngraver { beams: RefCell::new(Vec::new()), covered_grobs: RefCell::new(Vec::new()) }))
    }

    fn covered_grob_has_interface(covered_grob: &Grob, beam: &Grob) -> R<bool> {
        let interfaces = beam.get_property(sym!("collision-interfaces"))?;
        Ok(interfaces.iter().any(|iface| covered_grob.internal_has_interface(iface)))
    }

    fn cover(&self, info: GrobInfo) {
        self.covered_grobs.borrow_mut().push(GrobWithContext::new(info));
    }

    fn acknowledge_note_head(&self, _tr: &'static Translator, info: GrobInfo) -> R<()> {
        self.cover(info);
        Ok(())
    }

    fn acknowledge_stem(&self, _tr: &'static Translator, info: GrobInfo) -> R<()> {
        self.cover(info);
        Ok(())
    }

    fn acknowledge_accidental(&self, _tr: &'static Translator, info: GrobInfo) -> R<()> {
        if info.grob().internal_has_interface(sym!("inline-accidental-interface")) {
            self.cover(info);
        }
        Ok(())
    }

    fn acknowledge_clef(&self, _tr: &'static Translator, info: GrobInfo) -> R<()> {
        self.cover(info);
        Ok(())
    }

    fn acknowledge_key_signature(&self, _tr: &'static Translator, info: GrobInfo) -> R<()> {
        self.cover(info);
        Ok(())
    }

    fn acknowledge_clef_modifier(&self, _tr: &'static Translator, info: GrobInfo) -> R<()> {
        self.cover(info);
        Ok(())
    }

    fn acknowledge_time_signature(&self, _tr: &'static Translator, info: GrobInfo) -> R<()> {
        self.cover(info);
        Ok(())
    }

    fn acknowledge_flag(&self, _tr: &'static Translator, info: GrobInfo) -> R<()> {
        self.cover(info);
        Ok(())
    }

    fn acknowledge_beam(&self, _tr: &'static Translator, info: GrobInfo) -> R<()> {
        let gc = GrobWithContext::new(info);
        self.beams.borrow_mut().push(gc);
        self.covered_grobs.borrow_mut().push(gc);
        Ok(())
    }
}

impl TranslatorImpl for BeamCollisionEngraver {
    fn class_name(&self) -> &'static str {
        "Beam_collision_engraver"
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
        let table = engraver_acknowledgers!(BeamCollisionEngraver, "Beam_collision_engraver";
            "note_head" => acknowledge_note_head,
            "stem" => acknowledge_stem,
            "accidental" => acknowledge_accidental,
            "clef" => acknowledge_clef,
            "key_signature" => acknowledge_key_signature,
            "time_signature" => acknowledge_time_signature,
            "clef_modifier" => acknowledge_clef_modifier,
            "flag" => acknowledge_flag,
            "beam" => acknowledge_beam,
        );
        lookup_acknowledger(table, sym)
    }

    fn finalize(&self, _tr: &'static Translator) -> R<()> {
        if self.covered_grobs.borrow().is_empty() {
            return Ok(());
        }

        sort_by_grob_less(&mut self.covered_grobs.borrow_mut())?;
        sort_by_grob_less(&mut self.beams.borrow_mut())?;
        let covered_grobs = self.covered_grobs.borrow().clone();
        let beams = self.beams.borrow().clone();
        let mut start = 0;

        for beam in beams {
            let beam_grob = beam.grob;

            let stems = pointer_group_interface::extract_grob_set(Some(beam_grob), sym!("normal-stems"))?;
            let mut vertical_span: IntervalT<i32> = IntervalT::empty();
            for stem in stems {
                let vag = Grob::get_vertical_axis_group_index(stem)?;
                if vag >= 0 {
                    vertical_span.add_point(vag);
                }
            }
            let beam_context = beam.context;

            let beam_spanned_rank = beam_grob.spanned_column_rank_interval()?;
            // Start considering grobs at the first grob whose end falls at
            // or after the beam's beginning.
            loop {
                // Upstream reads past the end of the vector if no grob ends
                // at or after the beam's beginning (the beam itself
                // normally does).
                let Some(candidate) = covered_grobs.get(start) else {
                    return lilytub_scheme::error::misc("Beam_collision_engraver", "no grob ends after the beginning of a beam", &[]);
                };
                if candidate.grob.spanned_column_rank_interval()?.at(RIGHT) < beam_spanned_rank.at(LEFT) {
                    start += 1;
                } else {
                    break;
                }
            }

            // Stop when the grob's beginning comes after the beam's end.
            for covered in &covered_grobs[start..] {
                let covered_grob = covered.grob;
                let vag = Grob::get_vertical_axis_group_index(covered_grob)?;
                if !vertical_span.contains(vag) {
                    continue;
                }
                let covered_grob_context = covered.context;

                let covered_grob_spanned_rank = covered_grob.spanned_column_rank_interval()?;

                if covered_grob_spanned_rank.at(LEFT) > beam_spanned_rank.at(RIGHT) {
                    break;
                }
                // Only consider grobs whose end falls at or after the
                // beam's beginning.  If the grob is a beam, it cannot start
                // before this beam.  Also, if the user wants to check for
                // collisions only in the beam's voice, then make sure the
                // beam and the covered grob are in the same voice.
                if covered_grob_spanned_rank.at(RIGHT) >= beam_spanned_rank.at(LEFT)
                    && !(beam_grob.get_property_bool(sym!("collision-voice-only"))? && !std::ptr::eq(covered_grob_context, beam_context))
                    && !(covered_grob.internal_has_interface(sym!("beam-interface"))
                        && covered_grob_spanned_rank.at(LEFT) <= beam_spanned_rank.at(LEFT))
                    && BeamCollisionEngraver::covered_grob_has_interface(covered_grob, beam_grob)?
                {
                    // Do not consider note heads attached to the beam.
                    if covered_grob.internal_has_interface(sym!("stem-interface"))
                        && Grob::unsmob(covered_grob.get_object(sym!("beam"))?).is_some()
                    {
                        continue;
                    }

                    if let Some(stem) = Grob::unsmob(covered_grob.get_object(sym!("stem"))?)
                        && let Some(other_beam) = Grob::unsmob(stem.get_object(sym!("beam"))?)
                        && other_beam == beam_grob
                    {
                        continue;
                    }

                    pointer_group_interface::add_grob(beam_grob, sym!("covered-grobs"), covered_grob)?;
                }
            }
        }
        Ok(())
    }
}

pub(crate) fn init() {
    add_translator("Beam_collision_engraver", Value::NIL, BeamCollisionEngraver::create);
}
