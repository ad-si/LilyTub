//! lily/vaticana-ligature-engraver.cc
//!
//! The notation specific aspects of Vaticana style ligatures for
//! Gregorian chant notation.  The base classes
//! (`Gregorian_ligature_engraver` < `Coherent_ligature_engraver` <
//! `Ligature_engraver`) are embedded as `base`; see the modules of those
//! classes for how their virtual functions are passed around.
//!
//! TODO upstream: maybe move the handling of dots/mora to
//! Gregorian_ligature_engraver; it is probably common to all types of
//! Gregorian chant notation that have dotted notes.
//!
//! FIXME upstream: the horizontal alignment of the mora column is bad
//! (too far to the left) if the last dotted note is not the last
//! primitive of the ligature.  In valid ligatures dotted notes come at
//! the end.
//!
//! TODO upstream: Graduale Triplex, tempus per annum, hebdomada septima,
//! alleluia (page 280) shows a counter-example for collecting dots always
//! in a single column behind the ligature.

use std::any::Any;
use std::cell::RefCell;

use lilytub_scheme::{R, Value, sym};

use crate::context::Context;
use crate::engraver::{GrobInfo, lookup_acknowledger, make_item, make_spanner};
use crate::engraver_acknowledgers;
use crate::engravers::coherent_ligature_engraver::{CoherentLigatureEngraverImpl, move_related_items_to_column};
use crate::engravers::gregorian_ligature_engraver::{GregorianLigatureEngraver, GregorianLigatureEngraverImpl};
use crate::engravers::ligature_engraver::LigatureEngraverImpl;
use crate::geometry::{Axis, Direction, START};
use crate::grob::{Item, PaperColumn, Spanner};
use crate::layout::gregorian_ligature::{
    self, AFTER_DEMINUTUM, ASCENDENS, AUCTUM, CAVUM, DEMINUTUM, FLEXA_LEFT, FLEXA_RIGHT, INCLINATUM, LINEA, ORISCUS, PES_LOWER,
    PES_OR_FLEXA, PES_UPPER, QUILISMA, STROPHA, VIRGA,
};
use crate::layout::vaticana_ligature::STACKED_HEAD;
use crate::layout::{dot_column, font_interface, rhythmic_head, separation_item};
use crate::pitch::Pitch;
use crate::prob::Prob;
use crate::scm::scm_to_int;
use crate::translator::{Translator, TranslatorImpl, add_translator};
use crate::translator_listeners;
use crate::warn;

pub struct VaticanaLigatureEngraver {
    base: GregorianLigatureEngraver,
    augmented_primitives: RefCell<Vec<Item>>,
}

/// The error for a place where upstream dereferences a null pointer.
fn null_dereference<T>(function: &str, what: &str) -> R<T> {
    lilytub_scheme::error::misc(function, "~a: GNU LilyPond dereferences a null pointer", &[Value::str(what)])
}

/// The steps of the pitch of the event that caused a head; upstream uses
/// both the event and its pitch unchecked.
fn pitch_steps(primitive: Item) -> R<i32> {
    let Some(cause) = primitive.event_cause()? else {
        return null_dereference(
            "Vaticana_ligature_engraver::check_for_ambiguous_dot_pitch",
            "ligature head without an event as its cause",
        );
    };
    match cause.get_property(sym!("pitch")).downcast::<Pitch>() {
        Some(pitch) => Ok(pitch.steps()),
        None => null_dereference("Vaticana_ligature_engraver::check_for_ambiguous_dot_pitch", "event without a pitch"),
    }
}

/// The width of the glyph `noteheads.s` + `glyph_name` in the default font
/// of the head.
fn glyph_width(primitive: Item, glyph_name: &str) -> R<f64> {
    let Some(font) = font_interface::get_default_font(primitive.grob())? else {
        return null_dereference("Vaticana_ligature_engraver::align_heads", "ligature head without a font");
    };
    Ok(font.find_by_name(&format!("noteheads.s{glyph_name}")).extent(Axis::X).length())
}

fn is_stacked_head(prefix_set: i32, context_info: i32) -> bool {
    // The upper head of a pes is stacked upon the lower head of the pes ...
    let mut is_stacked = context_info & PES_UPPER != 0;

    // ... unless this note starts a flexa
    if context_info & FLEXA_LEFT != 0 {
        is_stacked = false;
    }

    // ... or another pes
    if context_info & PES_LOWER != 0 {
        is_stacked = false;
    }

    // ... or the previous note is a semivocalis or inclinatum.
    if context_info & AFTER_DEMINUTUM != 0 {
        is_stacked = false;
    }

    // An auctum head is never stacked upon the preceding note,
    if prefix_set & AUCTUM != 0 {
        is_stacked = false;
    }

    // nor is a virga,
    if prefix_set & VIRGA != 0 {
        is_stacked = false;
    }

    // nor is an oriscus.
    if prefix_set & ORISCUS != 0 {
        is_stacked = false;
    }

    if (prefix_set & DEMINUTUM != 0) && (prefix_set & INCLINATUM == 0) && (context_info & FLEXA_RIGHT != 0) {
        // The semivocalis head of a deminutus form.
        is_stacked = true;
    }

    is_stacked
}

/// When aligning the heads, sometimes extra space is needed, e.g. to
/// avoid clashing with the appendix of an adjacent note head, or with an
/// adjacent note head itself if it has the same pitch.  Extra space is
/// added at most once between two heads.
fn need_extra_horizontal_space(prev_prefix_set: i32, prefix_set: i32, context_info: i32, delta_pitch: i32) -> bool {
    if prev_prefix_set & VIRGA != 0 {
        // After a virga, so that the appendix on the right side of the
        // head does not touch the following head.
        return true;
    }

    if (prefix_set & INCLINATUM != 0) && (prev_prefix_set & INCLINATUM == 0) {
        // A series of inclinatum heads always starts with an extra space.
        return true;
    }

    if (context_info & FLEXA_LEFT != 0) && (context_info & PES_UPPER == 0) {
        // Before a flexa (but not within a torculus), so that the
        // appendix on the left side of the flexa does not touch this
        // head.
        return true;
    }

    if delta_pitch == 0 {
        // Two adjacent note heads of the same pitch must not touch.
        return true;
    }

    false
}

impl VaticanaLigatureEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        let base = GregorianLigatureEngraver::new();
        base.base.base.brew_ligature_primitive_proc.set(lilytub_scheme::module::core_ref("ly:vaticana-ligature::brew-ligature-primitive"));
        Ok(Box::new(VaticanaLigatureEngraver { base, augmented_primitives: RefCell::new(Vec::new()) }))
    }

    fn align_heads(&self, primitives: &[Item], flexa_width: f64, thickness: f64) -> R<f64> {
        let Some(first) = primitives.first() else {
            warn::programming_error("Vaticana_ligature: empty ligature [ignored]", "");
            return Ok(0.0);
        };

        // The paper column that the whole ligature is put into.  Upstream
        // uses it and its layout unchecked.
        let Some(column) = first.get_column() else {
            return null_dereference("Vaticana_ligature_engraver::align_heads", "ligature head without a paper column");
        };
        let Some(layout) = column.layout() else {
            return null_dereference("Vaticana_ligature_engraver::align_heads", "paper column without a layout");
        };

        let join_thickness = thickness * layout.get_dimension(sym!("line-thickness"))?;

        // The extra space to put between some particular configurations
        // of adjacent heads.
        //
        // TODO upstream: make this a property of the primitive grobs.
        let extra_space = 4.0 * join_thickness;

        // The total width of the ligature.
        let mut ligature_width = 0.0;

        let mut prev_primitive: Option<Item> = None;
        let mut prev_prefix_set = 0;
        for &primitive in primitives {
            let prefix_set = scm_to_int(primitive.get_property(sym!("prefix-set"))?)?;
            let context_info = scm_to_int(primitive.get_property(sym!("context-info"))?)?;

            // Get glyph_name, delta_pitch and context_info for this head.

            let glyph_name_scm = primitive.get_property(sym!("glyph-name"))?;
            if glyph_name_scm.is_nil() {
                primitive.programming_error("Vaticana_ligature: undefined glyph-name -> ignoring grob");
                continue;
            }
            // `from_scm<std::string>` asserts that it gets a string.
            let Some(glyph_name) = glyph_name_scm.as_string() else {
                return lilytub_scheme::error::misc(
                    "Vaticana_ligature_engraver::align_heads",
                    "glyph-name is not a string: ~s (GNU LilyPond fails an assertion)",
                    &[glyph_name_scm],
                );
            };

            let mut delta_pitch = 0;
            // Urgh upstream: prev_primitive is needed only here.
            if let Some(prev_primitive) = prev_primitive {
                let delta_pitch_scm = prev_primitive.get_property(sym!("delta-position"))?;
                if !delta_pitch_scm.is_nil() {
                    delta_pitch = scm_to_int(delta_pitch_scm)?;
                } else {
                    primitive.programming_error("Vaticana_ligature: delta-position undefined -> ignoring grob");
                    continue;
                }
            }

            // Now determine the width and the x-offset of the head.

            let (head_width, head_x_offset) = if context_info & STACKED_HEAD != 0 {
                // This head is stacked upon the previous one: it does not
                // contribute to the total width of the ligature, and its
                // width is taken to be 0.  It is shifted to the left by
                // its width, so that the right sides of this and the
                // other head are aligned.
                (0.0, join_thickness - glyph_width(primitive, &glyph_name)?)
            } else if glyph_name == "flexa" || glyph_name.is_empty() {
                // This head is either half of a flexa shape, and gets
                // half the width of this shape.
                (0.5 * flexa_width, 0.0)
            } else {
                // A regular head, placed right of the previous one; its
                // width comes from the font.
                (glyph_width(primitive, &glyph_name)?, 0.0)
            };

            // Save the head's final x-offset.
            primitive.set_property(sym!("head-x-offset"), Value::real(head_x_offset))?;

            // If the head is the 2nd head of a pes or flexa (but not of a
            // flexa shape), the left-side neighbour head (i.e. the
            // previous head) is marked to be joined with it by a vertical
            // beam.
            if (context_info & PES_UPPER != 0) || ((context_info & FLEXA_RIGHT != 0) && (context_info & PES_LOWER == 0)) {
                match prev_primitive {
                    None => primitive.programming_error("Vaticana ligature: add-join: missing previous primitive"),
                    Some(prev_primitive) => {
                        prev_primitive.set_property(sym!("add-join"), Value::TRUE)?;

                        // A small overlap of adjacent heads lets the join
                        // be drawn perfectly between them.
                        ligature_width -= join_thickness;
                    }
                }
            }
            // Otherwise, an empty glyph name means the 2nd (virtual) head
            // of a flexa shape, which is joined tightly with the 1st head:
            // no space is added, so that the next head is not off from the
            // flexa shape.

            if need_extra_horizontal_space(prev_prefix_set, prefix_set, context_info, delta_pitch) {
                ligature_width += extra_space;
            }

            // Horizontally line up this head to form a ligature.

            move_related_items_to_column(primitive, Some(column), ligature_width)?;
            ligature_width += head_width;

            prev_primitive = Some(primitive);
            prev_prefix_set = prefix_set;
        }

        // Extra horizontal padding after the ligature keeps neighbouring
        // ligatures from touching each other.
        ligature_width += extra_space;

        Ok(ligature_width)
    }

    /// Depending on the typographical features of a ligature style, some
    /// prefixes may be ignored.  In particular, if a curved flexa shape
    /// is produced, any prefix of either of its two heads that would
    /// select a head other than a punctum is ignored by definition.
    ///
    /// This warns if the primitive has such a prefix.
    fn check_for_prefix_loss(&self, primitive: Option<Item>) -> R<()> {
        let Some(primitive) = primitive else {
            return null_dereference("Vaticana_ligature_engraver::check_for_prefix_loss", "no head before the second head of a flexa");
        };
        let prefix_set = scm_to_int(primitive.get_property(sym!("prefix-set"))?)?;
        if prefix_set & !PES_OR_FLEXA != 0 {
            let prefs = gregorian_ligature::prefixes_to_str(primitive.grob())?;
            primitive
                .warning(&format!("ignored prefix(es) `{prefs}' of this head according to restrictions of the selected ligature style"));
        }
        Ok(())
    }

    fn add_mora_column(&self, tr: &'static Translator, column: Option<PaperColumn>) -> R<()> {
        let augmented_primitives: Vec<Item> = self.augmented_primitives.borrow().clone();
        // No dot for the column.
        let Some(first) = augmented_primitives.first() else { return Ok(()) };
        // An empty ligature???
        let Some(column) = column else {
            first.programming_error("no paper column to add dot");
            return Ok(());
        };
        let dotcol = make_item(tr, "DotColumn", Value::NIL)?;
        dotcol.set_x_parent(Some(column.grob()));
        for primitive in augmented_primitives {
            let dot = make_item(tr, "Dots", primitive.self_scm())?;
            dot.set_property(sym!("dot-count"), Value::int(1))?;
            dot.set_y_parent(Some(primitive.grob()));
            primitive.set_object(sym!("dot"), dot.self_scm());
            dot_column::add_head(dotcol.grob(), primitive.grob())?;

            // FIXME upstream: why isn't the dot picked up by
            // Paper_column_engraver?
            separation_item::add_item(column.grob(), dot)?;
        }
        Ok(())
    }

    /// Warns if the primitive has the pitch of one of the primitives in
    /// `augmented_primitives` already.
    ///
    /// With two dotted primitives of the same pitch, collecting all dots
    /// in a dot column behind the ligature makes it ambiguous which head
    /// a dot refers to.  Such a ligature is badly specified; the user
    /// should split it.
    fn check_for_ambiguous_dot_pitch(&self, primitive: Item) -> R<()> {
        // TODO upstream: this is O (n^2) over the ligature, but could be
        // O (n); n is typically small, though.
        let new_pitch = pitch_steps(primitive)?;
        let augmented_primitives: Vec<Item> = self.augmented_primitives.borrow().clone();
        for augmented in augmented_primitives {
            let pitch = pitch_steps(augmented)?;
            if pitch == new_pitch {
                primitive.warning(
                    "Ambiguous use of dots in ligature: there are multiple dotted notes with the same pitch.  The ligature should be split.",
                );
                // Suppress multiple identical warnings.
                return Ok(());
            }
        }
        Ok(())
    }

    fn listen_pes_or_flexa(&self, _tr: &'static Translator, ev: &'static Prob) -> R<()> {
        self.base.listen_pes_or_flexa(ev);
        Ok(())
    }

    fn listen_ligature(&self, _tr: &'static Translator, ev: &'static Prob) -> R<()> {
        self.base.base.base.listen_ligature(ev);
        Ok(())
    }

    fn acknowledge_rest(&self, tr: &'static Translator, info: GrobInfo) -> R<()> {
        self.base.base.base.acknowledge_rest(tr, info)
    }

    fn acknowledge_ligature_head(&self, tr: &'static Translator, info: GrobInfo) -> R<()> {
        self.base.base.base.acknowledge_ligature_head(tr, info)
    }
}

impl LigatureEngraverImpl for VaticanaLigatureEngraver {
    fn create_ligature_spanner(&self, tr: &'static Translator) -> R<Spanner> {
        make_spanner(tr, "VaticanaLigature", Value::NIL)
    }

    fn typeset_ligature(&self, tr: &'static Translator, ligature: Spanner, primitives: &[Item]) -> R<()> {
        self.base.base.typeset_ligature(tr, self, ligature, primitives)
    }
}

impl CoherentLigatureEngraverImpl for VaticanaLigatureEngraver {
    fn build_ligature(&self, tr: &'static Translator, ligature: Spanner, primitives: &[Item]) -> R<()> {
        self.base.build_ligature(tr, self, ligature, primitives)
    }
}

impl GregorianLigatureEngraverImpl for VaticanaLigatureEngraver {
    fn transform_heads(&self, tr: &'static Translator, ligature: Spanner, primitives: &[Item]) -> R<()> {
        let flexa_width = ligature.get_property_real(sym!("flexa-width"), 2.0)?;

        let thickness = ligature.get_property_real(sym!("thickness"), 1.0)?;

        let mut prev_primitive: Option<Item> = None;
        let mut prev_prefix_set = 0;
        let mut prev_context_info = 0;
        let mut prev_delta_pitch = 0;
        let mut prev_glyph_name = "";
        self.augmented_primitives.borrow_mut().clear();
        for (i, &primitive) in primitives.iter().enumerate() {
            let delta_pitch_scm = primitive.get_property(sym!("delta-position"))?;
            let delta_pitch = if !delta_pitch_scm.is_nil() {
                scm_to_int(delta_pitch_scm)?
            } else {
                primitive.programming_error("Vaticana_ligature: delta-position undefined -> ignoring grob");
                continue;
            };

            // Retrieve and complete prefix_set and context_info.
            let prefix_set = scm_to_int(primitive.get_property(sym!("prefix-set"))?)?;
            let mut context_info = scm_to_int(primitive.get_property(sym!("context-info"))?)?;

            if rhythmic_head::dot_count(primitive.grob())? > 0 {
                // Remove the dots from the primitive, and remember the
                // primitive for creating a dot column.
                let Some(dots) = rhythmic_head::get_dots(primitive.grob())? else {
                    return null_dereference("Vaticana_ligature_engraver::transform_heads", "dotted head without dots");
                };
                dots.set_property(sym!("dot-count"), Value::int(0))?;
                // TODO upstream: maybe remove the grob "Dots" completely
                // rather than setting "dot-count" to 0.

                self.check_for_ambiguous_dot_pitch(primitive)?;
                self.augmented_primitives.borrow_mut().push(primitive);
            } else if !self.augmented_primitives.borrow().is_empty() {
                primitive.warning(
                    "This ligature has a dotted head followed by a non-dotted head.  The ligature should be split after the last dotted head before this head.",
                );
            }

            if is_stacked_head(prefix_set, context_info) {
                context_info |= STACKED_HEAD;
                primitive.set_property(sym!("context-info"), Value::int(i64::from(context_info)))?;
            }

            // Now determine which head to typeset.  This depends on the
            // neighbouring heads, so the decision is made here in the
            // engraver rather than in the backend.
            let mut glyph_name = "";
            if prefix_set & VIRGA != 0 {
                glyph_name = "vaticana.punctum";
                primitive.set_property(sym!("add-stem"), Value::TRUE)?;
            } else if prefix_set & QUILISMA != 0 {
                glyph_name = "vaticana.quilisma";
            } else if prefix_set & ORISCUS != 0 {
                glyph_name = "solesmes.oriscus";
            } else if prefix_set & STROPHA != 0 {
                if prefix_set & AUCTUM != 0 {
                    glyph_name = "solesmes.stropha.aucta";
                } else {
                    glyph_name = "solesmes.stropha";
                }
            } else if prefix_set & INCLINATUM != 0 {
                if prefix_set & AUCTUM != 0 {
                    glyph_name = "solesmes.incl.auctum";
                } else if prefix_set & DEMINUTUM != 0 {
                    glyph_name = "solesmes.incl.parvum";
                } else {
                    glyph_name = "vaticana.inclinatum";
                }
            } else if prefix_set & DEMINUTUM != 0 {
                if i == 0 {
                    // initio debilis
                    glyph_name = "vaticana.reverse.plica";
                } else if prev_delta_pitch > 0 {
                    // epiphonus
                    if prev_context_info & FLEXA_RIGHT == 0 {
                        // Correct the head of the previous primitive.
                        if prev_delta_pitch > 1 {
                            prev_glyph_name = "vaticana.epiphonus";
                        } else {
                            prev_glyph_name = "vaticana.vepiphonus";
                        }
                    }
                    if prev_delta_pitch > 1 {
                        glyph_name = "vaticana.plica";
                    } else {
                        glyph_name = "vaticana.vplica";
                    }
                } else if prev_delta_pitch < 0 {
                    // cephalicus
                    if prev_context_info & FLEXA_RIGHT == 0 {
                        // Correct the head of the previous primitive.
                        if i > 1 {
                            // A cephalicus head with a fixed size cauda.
                            prev_glyph_name = "vaticana.inner.cephalicus";
                        } else {
                            // A cephalicus head without a cauda.
                            prev_glyph_name = "vaticana.cephalicus";
                        }

                        // A flexa has no variable size cauda if its left
                        // head is stacked on the right head.  This is
                        // true for a cephalicus, so the cauda is removed.
                        //
                        // Urgh upstream: in the current implementation
                        // this rule applies to the cephalicus only, but
                        // it is a fundamental rule, and belongs somewhere
                        // else.
                        let Some(prev_primitive) = prev_primitive else {
                            return null_dereference("Vaticana_ligature_engraver::transform_heads", "no head before a cephalicus");
                        };
                        prev_primitive.set_property(sym!("add-cauda"), Value::FALSE)?;
                    }
                    if prev_delta_pitch < -1 {
                        glyph_name = "vaticana.reverse.plica";
                    } else {
                        glyph_name = "vaticana.reverse.vplica";
                    }
                } else {
                    // (prev_delta_pitch == 0)
                    primitive.programming_error("Vaticana_ligature: deminutum head must have different pitch -> ignoring grob");
                }
            } else if prefix_set & (CAVUM | LINEA) != 0 {
                if (prefix_set & CAVUM != 0) && (prefix_set & LINEA != 0) {
                    glyph_name = "vaticana.linea.punctum.cavum";
                } else if prefix_set & CAVUM != 0 {
                    glyph_name = "vaticana.punctum.cavum";
                } else {
                    glyph_name = "vaticana.linea.punctum";
                }
            } else if prefix_set & AUCTUM != 0 {
                if prefix_set & ASCENDENS != 0 {
                    glyph_name = "solesmes.auct.asc";
                } else {
                    glyph_name = "solesmes.auct.desc";
                }
            } else if (context_info & STACKED_HEAD != 0) && (context_info & PES_UPPER != 0) {
                if prev_delta_pitch > 1 {
                    glyph_name = "vaticana.upes";
                } else {
                    glyph_name = "vaticana.vupes";
                }
            } else {
                glyph_name = "vaticana.punctum";
            }

            // This head needs a cauda if it starts a flexa, is not the
            // upper head of a pes, and is a punctum.
            if (context_info & FLEXA_LEFT != 0) && (context_info & PES_UPPER == 0) && glyph_name == "vaticana.punctum" {
                primitive.set_property(sym!("add-cauda"), Value::TRUE)?;
            }

            // Exceptional rule for the porrectus:
            //
            // If the current head is preceded by a \flexa and succeeded
            // by a \pes (e.g. "a \flexa g \pes a"), the current head and
            // the previous head are joined into a single curved flexa
            // shape.
            if (context_info & FLEXA_RIGHT != 0) && (context_info & PES_LOWER != 0) {
                self.check_for_prefix_loss(prev_primitive)?;
                prev_glyph_name = "flexa";
                // `check_for_prefix_loss` has found the previous head.
                let prev = prev_primitive.expect("the previous head was just used");
                prev.set_property(sym!("flexa-height"), Value::int(i64::from(prev_delta_pitch)))?;
                prev.set_property(sym!("flexa-width"), Value::real(flexa_width))?;
                let add_cauda = prev_prefix_set & PES_OR_FLEXA == 0;
                prev.set_property(sym!("add-cauda"), Value::bool(add_cauda))?;
                self.check_for_prefix_loss(Some(primitive))?;
                glyph_name = "";
                primitive.set_property(sym!("flexa-width"), Value::real(flexa_width))?;
            }

            // Exceptional rule for the pes:
            //
            // If this head is stacked on the previous one due to a \pes,
            // the previous head gets the glyph for this special case,
            // which avoids a vertical collision with the current head.
            if prefix_set & PES_OR_FLEXA != 0
                && (context_info & PES_UPPER != 0)
                && (context_info & STACKED_HEAD != 0)
                && prev_glyph_name == "vaticana.punctum"
            {
                if prev_delta_pitch > 1 {
                    prev_glyph_name = "vaticana.lpes";
                } else {
                    prev_glyph_name = "vaticana.vlpes";
                }
            }

            if let Some(prev_primitive) = prev_primitive {
                prev_primitive.set_property(sym!("glyph-name"), Value::str(prev_glyph_name))?;
            }

            // In the backend, flexa shapes and joins need to know the
            // line thickness.  For simplicity, the ligature grob's value
            // for thickness goes to each ligature head (even if not all
            // of them need it).
            primitive.set_property(sym!("thickness"), Value::real(thickness))?;

            prev_primitive = Some(primitive);
            prev_prefix_set = prefix_set;
            prev_context_info = context_info;
            prev_delta_pitch = delta_pitch;
            prev_glyph_name = glyph_name;
        }

        // Upstream uses the last head unchecked.
        let Some(prev_primitive) = prev_primitive else {
            return null_dereference("Vaticana_ligature_engraver::transform_heads", "ligature without a usable head");
        };
        prev_primitive.set_property(sym!("glyph-name"), Value::str(prev_glyph_name))?;

        self.align_heads(primitives, flexa_width, thickness)?;

        // Append all dots to the paper column of the ligature's last head.
        self.add_mora_column(tr, prev_primitive.get_column())
    }
}

fn listeners() -> Value {
    translator_listeners!(VaticanaLigatureEngraver, "Vaticana_ligature_engraver";
        "pes_or_flexa" => listen_pes_or_flexa,
        "ligature" => listen_ligature,
    )
}

impl TranslatorImpl for VaticanaLigatureEngraver {
    fn class_name(&self) -> &'static str {
        "Vaticana_ligature_engraver"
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
        let table = engraver_acknowledgers!(VaticanaLigatureEngraver, "Vaticana_ligature_engraver";
            "rest" => acknowledge_rest,
            "ligature_head" => acknowledge_ligature_head,
        );
        lookup_acknowledger(table, sym)
    }

    fn finalize(&self, tr: &'static Translator) -> R<()> {
        self.base.base.base.finalize(tr, self)
    }

    fn pre_process_music(&self, tr: &'static Translator) -> R<()> {
        self.base.base.base.pre_process_music(tr)
    }

    fn process_music(&self, tr: &'static Translator) -> R<()> {
        self.base.base.base.process_music(tr, self)
    }

    fn stop_translation_timestep(&self, tr: &'static Translator) -> R<()> {
        self.base.stop_translation_timestep(tr, self)
    }
}

pub(crate) fn init() {
    add_translator("Vaticana_ligature_engraver", listeners(), VaticanaLigatureEngraver::create);
}
