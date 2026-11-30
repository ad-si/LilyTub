//! lily/mensural-ligature-engraver.cc
//!
//! TODO upstream: accidentals are aligned with the first note; they must
//! appear ahead.  Prohibit ligatures having notes differing only in
//! accidentals (like \[ a\breve g as \]).  Do something with multiple
//! voices within a ligature.  Enhance robustness: break an invalid ligature
//! (e.g. one that contains a minima) into smaller, valid pieces.

use std::any::Any;

use lilytub_scheme::{R, Value, number, sym};

use crate::context::Context;
use crate::engraver::{GrobInfo, lookup_acknowledger, make_spanner, non_null};
use crate::engraver_acknowledgers;
use crate::engravers::coherent_ligature_engraver::{CoherentLigatureEngraver, CoherentLigatureEngraverImpl, move_related_items_to_column};
use crate::engravers::ligature_engraver::LigatureEngraverImpl;
use crate::geometry::{Axis, Direction, START};
use crate::grob::{Item, Spanner, core_proc};
use crate::layout::{font_interface, rhythmic_head, staff_symbol_referencer};
use crate::misc::{contract, contract_sub_mul};
use crate::pitch::Pitch;
use crate::prob::Prob;
use crate::stencil::as_stencil;
use crate::translator::{Translator, TranslatorImpl, add_translator};
use crate::translator_listeners;
use crate::warn;

// The mensural ligature primitives of lily/include/mensural-ligature.hh.
// They are defined here because the layout module of that header does not
// have them (yet).  `MLP_NONE` (0, no output) is what a skipped head keeps.
/// Upward left stem.
const MLP_UP: i32 = 0x01;
/// Downward left stem.
const MLP_DOWN: i32 = 0x02;
/// Upward right stem (in the middle, a left stem of the next note).
const MLP_JOIN_UP: i32 = 0x04;
/// Downward right stem.
const MLP_JOIN_DOWN: i32 = 0x08;
/// Mensural brevis head.
const MLP_BREVIS: i32 = 0x10;
/// Mensural brevis head with right cauda.
const MLP_LONGA: i32 = 0x20;
/// Mensural maxima head without stem.
const MLP_MAXIMA: i32 = 0x40;
/// Start of obliqua.
const MLP_FLEXA_BEGIN: i32 = 0x80;
/// End of obliqua.
const MLP_FLEXA_END: i32 = 0x100;

const MLP_STEM: i32 = MLP_UP | MLP_DOWN;
const MLP_SINGLE_HEAD: i32 = MLP_BREVIS | MLP_LONGA | MLP_MAXIMA;
const MLP_FLEXA: i32 = MLP_FLEXA_BEGIN | MLP_FLEXA_END;
const MLP_ANY: i32 = MLP_FLEXA | MLP_SINGLE_HEAD;

pub struct MensuralLigatureEngraver {
    coherent: CoherentLigatureEngraver,
}

/// The event that caused a primitive, which upstream takes for granted.
fn event_cause(primitive: Item, function: &str) -> R<&'static Prob> {
    non_null(primitive.event_cause()?, function, "the event of a ligature primitive")
}

/// The steps of the pitch of an event, which upstream takes for granted.
fn pitch_steps(ev: &Prob, function: &str) -> R<i32> {
    Ok(non_null(ev.get_property(sym!("pitch")).downcast::<Pitch>(), function, "the pitch of a ligature primitive")?.steps())
}

/// `from_scm<int> (v)` without a fallback: Guile raises an error for
/// anything but an integer.
fn int_arg(v: Value) -> R<i32> {
    match v.as_fixnum().and_then(|n| i32::try_from(n).ok()) {
        Some(n) => Ok(n),
        None => lilytub_scheme::error::wrong_type("scm_to_int", 1, v),
    }
}

/// `from_scm<double> (v)` without a fallback.
fn real_arg(v: Value) -> R<f64> {
    match number::to_f64(v) {
        Some(x) => Ok(x),
        None => lilytub_scheme::error::wrong_type("scm_to_double", 1, v),
    }
}

impl MensuralLigatureEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        let coherent = CoherentLigatureEngraver::new();
        coherent.base.brew_ligature_primitive_proc.set(core_proc!("ly:mensural-ligature::brew-ligature-primitive"));
        Ok(Box::new(MensuralLigatureEngraver { coherent }))
    }

    fn listen_ligature(&self, _tr: &'static Translator, ev: &'static Prob) -> R<()> {
        self.coherent.base.listen_ligature(ev);
        Ok(())
    }

    fn acknowledge_rest(&self, tr: &'static Translator, info: GrobInfo) -> R<()> {
        self.coherent.base.acknowledge_rest(tr, info)
    }

    fn acknowledge_ligature_head(&self, tr: &'static Translator, info: GrobInfo) -> R<()> {
        self.coherent.base.acknowledge_ligature_head(tr, info)
    }

    fn transform_heads(&self, primitives: &[Item]) -> R<()> {
        const FUNCTION: &str = "Mensural_ligature_engraver::transform_heads";
        if primitives.len() < 2 {
            warn::warning("ligature with less than 2 heads; skipping", "");
            return Ok(());
        }
        let mut prev_pitch = 0;
        let mut at_beginning = true;

        // Needed to check whether the previous note can be turned into a
        // flexa.
        let mut prev_brevis_shape = false;

        let mut prev_semibrevis = false;
        let mut prev_primitive: Option<Item> = None;
        // The previous primitive where upstream uses it unchecked.
        let prev = |prev_primitive: Option<Item>| non_null(prev_primitive, FUNCTION, "the previous primitive");

        let s = primitives.len();
        for (i, &primitive) in primitives.iter().enumerate() {
            let duration_log = rhythmic_head::duration_log(primitive.grob())?;

            let nr = event_cause(primitive, FUNCTION)?;
            // Upstream: "ugh. why not simply check for pitch?"
            if !nr.in_event_class(sym!("note-event")) {
                nr.warning("cannot determine pitch of ligature primitive; skipping");
                at_beginning = true;
                continue;
            }

            let pitch = pitch_steps(nr, FUNCTION)?;
            let mut prim = 0;

            let is_last = i == s - 1;

            if at_beginning {
                if is_last {
                    // We can get here after invalid input.
                    nr.warning("single note ligature; skipping");
                    break;
                }
                prev_semibrevis = false;
                prev_brevis_shape = false;
                prev_primitive = None;
            } else if pitch == prev_pitch {
                nr.warning("prime interval within ligature; skipping");
                at_beginning = true;
                continue;
            }

            if !(-3..=0).contains(&duration_log) {
                // (Upstream wonders whether less than -3 is possible at
                // all.)
                nr.warning("mensural ligature: duration none of maxima, longa, breve, or semibreve; skipping");
                at_beginning = true;
                continue;
            }

            let mut general_case = true;
            let mut make_flexa = false;
            let mut allow_flexa = true;
            let is_brevis = duration_log == -1;

            // First check special cases.
            // 1. Initial longa or brevis.
            if at_beginning && 0 > duration_log && duration_log > -3 {
                // descendens
                if pitch_steps(event_cause(primitives[i + 1], FUNCTION)?, FUNCTION)? < pitch
                    || (is_brevis && primitive.get_property_bool(sym!("left-down-stem"))?)
                {
                    let left_stem = if is_brevis { MLP_DOWN } else { 0 };
                    prim = left_stem | MLP_BREVIS;
                    general_case = false;
                }
            }
            // 2. A semibrevis must not be followed by a brevis.
            //    (Theoretical sources require semibrevis, but longa and
            //    maxima can be denoted unambiguously, and in extremely
            //    rare cases these are used, see e.g. Wylkynson's five part
            //    Salve regina in the Eton Choirbook: fol. i2, Bassus part
            //    at words Et Jesum.)
            else if prev_semibrevis && duration_log > -2 {
                prev_semibrevis = false;
                if duration_log == 0 {
                    prim = MLP_BREVIS;
                    general_case = false;
                } else {
                    nr.warning("semibrevis must not be followed by a brevis; skipping");
                    at_beginning = true;
                    continue;
                }
            }
            // 3. Semibreves are denoted by an upward tail on the left.
            //    (Theoretical sources require them at the beginning, but
            //    an upward tail is not used for anything else in the
            //    middle, and in extremely rare cases it's used to denote
            //    semibreves, see e.g. Fayrfax's Aeternae laudis lilium in
            //    the Lambeth Choirbook: fol. 58v, start of the fourth
            //    line.)
            else if duration_log == 0 {
                prim = MLP_UP | MLP_BREVIS;
                general_case = false;
            }
            // 4. End, descendens.
            else if is_last && pitch < prev_pitch {
                // brevis; the previous note must be turned into a flexa
                if is_brevis {
                    if prev_brevis_shape {
                        make_flexa = true;
                        general_case = false;
                    } else {
                        nr.warning(
                            "invalid ligature ending:\n\
                             when the last note is a descending brevis,\n\
                             the penultimate note must be another one,\n\
                             or the ligature must be longa-brevis or\n\
                             semibrevis-semibrevis-brevis",
                        );
                        break;
                    }
                }
                // longa
                else if duration_log == -2 && !prev_semibrevis && !primitive.get_property_bool(sym!("right-down-stem"))? {
                    prim = MLP_BREVIS;
                    general_case = false;
                    allow_flexa = false;
                    if primitive.get_property_bool(sym!("right-up-stem"))? {
                        prim |= MLP_JOIN_UP;
                    }
                }
                // else maxima (or longa-after-semibrevis); fall through to
                // the regular case below.
            }

            if allow_flexa && primitive.get_property_bool(sym!("ligature-flexa"))? {
                // A flexa is requested; check whether it is allowed:
                // - there should be a previous note
                // - both of the notes must be of brevis shape (i.e. can't
                //   be maxima or flexa; longa is forbidden as well - it's
                //   nonexistent anyway)
                // - there mustn't be a stem here
                // - no compulsory flexa for the next note, i.e. it's not
                //   an ultimate descending breve
                make_flexa = !at_beginning && prev_brevis_shape && duration_log > -2 && (prim & MLP_STEM) == 0;
                if make_flexa && i + 2 == s {
                    // Check the last condition: look ahead to the next note.
                    let next_primitive = primitives[i + 1];
                    if rhythmic_head::duration_log(next_primitive.grob())? == -1 {
                        // breve: check whether descending
                        let next_pitch = pitch_steps(event_cause(next_primitive, FUNCTION)?, FUNCTION)?;
                        if next_pitch < pitch {
                            // sorry, forbidden
                            make_flexa = false;
                        }
                    }
                }
            }

            if general_case {
                const SHAPE: [i32; 3] = [MLP_MAXIMA, MLP_LONGA, MLP_BREVIS];

                prim = SHAPE[(duration_log + 3) as usize];
                if duration_log == -3 {
                    if primitive.get_property_bool(sym!("right-down-stem"))? {
                        prim |= MLP_JOIN_DOWN;
                    } else if is_last && primitive.get_property_bool(sym!("right-up-stem"))? {
                        prim |= MLP_JOIN_UP;
                    }
                }
            }

            if make_flexa {
                // Turn the note with the previous one into a flexa.
                let prev_primitive = prev(prev_primitive)?;
                let prev_prim = int_arg(prev_primitive.get_property(sym!("primitive"))?)?;
                prev_primitive.set_property(sym!("primitive"), Value::int((MLP_FLEXA_BEGIN | (prev_prim & MLP_STEM)) as i64))?;
                prev_primitive.set_property(sym!("flexa-interval"), Value::int((pitch - prev_pitch) as i64))?;
                prim = MLP_FLEXA_END;
                primitive.set_property(sym!("flexa-interval"), Value::int((pitch - prev_pitch) as i64))?;
            }

            // join_primitives replacement
            if !(at_beginning || make_flexa) {
                prev(prev_primitive)?.set_property(sym!("add-join"), Value::TRUE)?;
            }

            at_beginning = false;
            prev_primitive = Some(primitive);
            prev_pitch = pitch;
            primitive.set_property(sym!("primitive"), Value::int(prim as i64))?;
            prev_brevis_shape = (prim & MLP_BREVIS) != 0;
            prev_semibrevis = (prim & MLP_UP) != 0;
        }
        Ok(())
    }

    /// Copies the properties of the ligature to its heads; returns the
    /// minimum length of the ligature.
    ///
    /// A MensuralLigature grob consists of a bunch of NoteHead grobs that
    /// are glued together.  It (a) does not make sense to change
    /// properties like thickness or flexa-width from one head to the next
    /// within a ligature (this would totally screw up alignment), and (b)
    /// some of these properties (like flexa-width) are specific to e.g.
    /// the MensuralLigature (as in contrast to e.g. LigatureBracket), and
    /// therefore should not be handled in the NoteHead code (which is also
    /// used by LigatureBracket).  Therefore the user controls these
    /// properties via the concrete ligature grob, and they are copied as
    /// necessary to each of the NoteHead grobs.
    fn propagate_properties(&self, ligature: Spanner, primitives: &[Item]) -> R<f64> {
        const FUNCTION: &str = "Mensural_ligature_engraver::propagate_properties";
        let mut thickness = ligature.get_property_real(sym!("thickness"), 1.3)?;
        thickness *= non_null(ligature.layout(), FUNCTION, "the layout of the ligature")?.get_dimension(sym!("line-thickness"))?;

        let head_width = non_null(font_interface::get_default_font(ligature.grob())?, FUNCTION, "the font of the ligature")?
            .find_by_name("noteheads.sM1mensural")
            .extent(Axis::X)
            .length();
        let maxima_head_width = non_null(font_interface::get_default_font(ligature.grob())?, FUNCTION, "the font of the ligature")?
            .find_by_name("noteheads.sM3ligmensural")
            .extent(Axis::X)
            .length();

        let mut min_length = 0.0;
        let mut prev_primitive: Option<Item> = None;
        let mut prev_output = 0;

        for &primitive in primitives {
            let output = primitive.get_property_int(sym!("primitive"), 0)?;
            primitive.set_property(sym!("thickness"), Value::real(thickness))?;

            match output & MLP_ANY {
                MLP_BREVIS | MLP_LONGA => {
                    min_length += head_width;
                    primitive.set_property(sym!("head-width"), Value::real(head_width))?;
                }
                MLP_MAXIMA => {
                    min_length += maxima_head_width;
                    primitive.set_property(sym!("head-width"), Value::real(maxima_head_width))?;
                }
                MLP_FLEXA_BEGIN => {
                    // The next note (should be MLP_FLEXA_END) will handle
                    // this one.
                }
                MLP_FLEXA_END => {
                    let flexa_scm = primitive.get_property(sym!("flexa-width"))?;
                    let flexa_width = crate::scm::to_real(flexa_scm, 2.0);
                    min_length += flexa_width + thickness;
                    let head_width = Value::real(0.5 * (flexa_width + thickness));
                    primitive.set_property(sym!("head-width"), head_width)?;
                    let prev_primitive = non_null(prev_primitive, FUNCTION, "the head a flexa begins at")?;
                    prev_primitive.set_property(sym!("head-width"), head_width)?;
                    prev_primitive.set_property(sym!("flexa-width"), flexa_scm)?;
                }
                _ => warn::programming_error("unexpected case fall-through", ""),
            }

            // The join to the previous note head is handled with the
            // previous note.  It has to know when this note has a left
            // stem, as it mustn't be hidden by the join.
            if let Some(prev_primitive) = prev_primitive
                && (output & MLP_UP) != 0
            {
                prev_primitive.set_property(sym!("primitive"), Value::int((prev_output | MLP_JOIN_UP) as i64))?;
            }

            prev_primitive = Some(primitive);
            prev_output = output;
        }
        Ok(min_length)
    }

    fn fold_up_primitives(&self, primitives: &[Item], min_length: &mut f64) -> R<()> {
        const FUNCTION: &str = "Mensural_ligature_engraver::fold_up_primitives";
        let mut first: Option<Item> = None;
        let mut distance = 0.0;
        let mut staff_space = 0.0;
        let mut thickness = 0.0;

        for (i, &current) in primitives.iter().enumerate() {
            if i == 0 {
                first = Some(current);
                staff_space = staff_symbol_referencer::staff_space(current.grob())?;
                thickness = real_arg(current.get_property(sym!("thickness"))?)?;
            }

            move_related_items_to_column(current, first.expect("set in the first round").get_column(), distance)?;

            let head_width = current.get_property_real(sym!("head-width"), 0.0)?;
            distance += head_width - thickness;

            let dot_count = rhythmic_head::dot_count(current.grob())?;
            if dot_count != 0 {
                // Move dots above/behind the ligature.  Dots should also
                // avoid staff lines.
                let dot_gr = non_null(rhythmic_head::get_dots(current.grob())?, FUNCTION, "the dots of a dotted head")?;

                let on_line = staff_symbol_referencer::on_line(current.grob(), current.get_property_int(sym!("staff-position"), 0)?)?;
                let mut vert_shift = if on_line { staff_space * 0.5 } else { 0.0 };
                let flexa_begin = (int_arg(current.get_property(sym!("primitive"))?)? & MLP_FLEXA_BEGIN) != 0;

                if i + 1 < primitives.len() {
                    // A dot in the midst => avoid the next note; what to
                    // avoid and where depends on being on a line or between
                    // lines.
                    let delta = int_arg(current.get_property(sym!("delta-position"))?)?;
                    if flexa_begin {
                        vert_shift += if delta < 0 { staff_space } else { (if on_line { -2.0 } else { -1.0 }) * staff_space };
                    } else if on_line {
                        if 0 < delta && delta < 3 {
                            vert_shift -= staff_space;
                        }
                    } else if delta == 1 || delta == -1 {
                        vert_shift = contract_sub_mul(vert_shift, f64::from(delta), staff_space);
                    }
                } else {
                    *min_length = contract(head_width, f64::from(dot_count), *min_length);
                }

                dot_gr.translate_axis(vert_shift, Axis::Y);

                // Move all dots behind the head.  Upstream: this is ugly
                // and should probably be handled by configuring the
                // DotColumn appropriately.  These dots are disconnected
                // from their dot column, see move_related_items_to_column.
                // This also means the padding isn't configurable as
                // DotColumn.padding is.
                let stil = as_stencil(dot_gr.get_property(sym!("dot-stencil"))?);
                let dot_width = stil.map_or(0.0, |stil| stil.extent(Axis::X).length());
                dot_gr.translate_axis(
                    contract_sub_mul(if flexa_begin { staff_space * 0.6 } else { head_width }, 2.0, thickness) + dot_width,
                    Axis::X,
                );
            }
        }
        Ok(())
    }
}

impl LigatureEngraverImpl for MensuralLigatureEngraver {
    fn create_ligature_spanner(&self, tr: &'static Translator) -> R<Spanner> {
        make_spanner(tr, "MensuralLigature", Value::NIL)
    }

    fn typeset_ligature(&self, tr: &'static Translator, ligature: Spanner, primitives: &[Item]) -> R<()> {
        self.coherent.typeset_ligature(tr, self, ligature, primitives)
    }
}

impl CoherentLigatureEngraverImpl for MensuralLigatureEngraver {
    fn build_ligature(&self, _tr: &'static Translator, ligature: Spanner, primitives: &[Item]) -> R<()> {
        // The minimum length is the X extent of the actual graphics
        // representing the ligature; less space than that means collision.
        self.transform_heads(primitives)?;
        let mut min_length = self.propagate_properties(ligature, primitives)?;
        self.fold_up_primitives(primitives, &mut min_length)?;

        if ligature.get_property_real(sym!("minimum-length"), 0.0)? < min_length {
            ligature.set_property(sym!("minimum-length"), Value::real(min_length))?;
        }
        Ok(())
    }
}

fn listeners() -> Value {
    translator_listeners!(MensuralLigatureEngraver, "Mensural_ligature_engraver";
        "ligature" => listen_ligature,
    )
}

impl TranslatorImpl for MensuralLigatureEngraver {
    fn class_name(&self) -> &'static str {
        "Mensural_ligature_engraver"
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
        let table = engraver_acknowledgers!(MensuralLigatureEngraver, "Mensural_ligature_engraver";
            "rest" => acknowledge_rest,
            "ligature_head" => acknowledge_ligature_head,
        );
        lookup_acknowledger(table, sym)
    }

    fn pre_process_music(&self, tr: &'static Translator) -> R<()> {
        self.coherent.base.pre_process_music(tr)
    }

    fn process_music(&self, tr: &'static Translator) -> R<()> {
        self.coherent.base.process_music(tr, self)
    }

    fn stop_translation_timestep(&self, tr: &'static Translator) -> R<()> {
        self.coherent.base.stop_translation_timestep(tr, self)
    }

    fn finalize(&self, tr: &'static Translator) -> R<()> {
        self.coherent.base.finalize(tr, self)
    }
}

pub(crate) fn init() {
    add_translator("Mensural_ligature_engraver", listeners(), MensuralLigatureEngraver::create);
}
