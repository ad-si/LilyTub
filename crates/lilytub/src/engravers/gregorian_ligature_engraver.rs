//! lily/gregorian-ligature-engraver.cc
//! (lily/include/gregorian-ligature-engraver.hh)
//!
//! The abstract `Gregorian_ligature_engraver` is the common base of the
//! ligature engravers for Gregorian chant notation.  It handles the
//! musical side of the neumes, such as checking for valid combinations and
//! providing context information.  Notational aspects, such as the glyphs
//! to use or the total width of a ligature, are left to the concrete
//! engraver (upstream has one: `Vaticana_ligature_engraver`).
//!
//! A concrete engraver embeds a [`GregorianLigatureEngraver`], implements
//! [`GregorianLigatureEngraverImpl`] for `transform_heads`, and implements
//! `build_ligature` of `CoherentLigatureEngraverImpl` by calling
//! [`GregorianLigatureEngraver::build_ligature`].

use std::cell::Cell;

use lilytub_scheme::{R, Value, sym};

use crate::engraver::non_null;
use crate::engravers::coherent_ligature_engraver::CoherentLigatureEngraver;
use crate::engravers::ligature_engraver::LigatureEngraverImpl;
use crate::grob::{Grob, Item, Spanner};
use crate::pitch::Pitch;
use crate::prob::{Prob, assign_event_once};
use crate::translator::Translator;
use crate::warn;

// The constants of lily/include/gregorian-ligature.hh.  They are defined
// here because the layout module of that header does not have them (yet).

// Head prefixes: attributes immediately derived from user input (a
// Gregorian ligature grob property, or the `\~` operator, which counts as
// a prefix of the head that follows it).
pub const VIRGA: i32 = 0x0001;
pub const STROPHA: i32 = 0x0002;
pub const INCLINATUM: i32 = 0x0004;
pub const AUCTUM: i32 = 0x0008;
pub const DESCENDENS: i32 = 0x0010;
pub const ASCENDENS: i32 = 0x0020;
pub const ORISCUS: i32 = 0x0040;
pub const QUILISMA: i32 = 0x0080;
pub const DEMINUTUM: i32 = 0x0100;
pub const CAVUM: i32 = 0x0200;
pub const LINEA: i32 = 0x0400;
pub const PES_OR_FLEXA: i32 = 0x0800;

// Ligature context info: attributes derived from the head prefixes of a
// head and its neighbours.  More specific Gregorian ligatures (Vaticana)
// extend these.
/// A head before `\~` in an ascending melody.
pub const PES_LOWER: i32 = 0x0001;
/// A head after `\~` in an ascending melody.
pub const PES_UPPER: i32 = 0x0002;
/// A head before `\~` in a descending melody.
pub const FLEXA_LEFT: i32 = 0x0004;
/// A head after `\~` in a descending melody.
pub const FLEXA_RIGHT: i32 = 0x0008;
/// The previous head was a deminutum.
pub const AFTER_DEMINUTUM: i32 = 0x0020;

/// The pure virtual function of `Gregorian_ligature_engraver`.
pub trait GregorianLigatureEngraverImpl {
    /// The style-specific transformation of the heads, including lining
    /// them up.
    fn transform_heads(&self, tr: &'static Translator, ligature: Spanner, primitives: &[Item]) -> R<()>;
}

/// The state of `Gregorian_ligature_engraver`.
pub struct GregorianLigatureEngraver {
    pub base: CoherentLigatureEngraver,
    pes_or_flexa_req: Cell<Option<&'static Prob>>,
}

impl Default for GregorianLigatureEngraver {
    fn default() -> GregorianLigatureEngraver {
        GregorianLigatureEngraver::new()
    }
}

// The messages and the corrections look swapped; this is upstream's code.
fn fix_prefix(name: &str, mask: i32, current_set: &mut i32, min_set: i32, max_set: i32, primitive: &Grob) {
    let current = *current_set & mask != 0;
    let min = min_set & mask != 0;
    let max = max_set & mask != 0;
    if !max && min {
        warn::programming_error("min_set > max_set", "");
        return;
    }
    if min && !current {
        primitive.warning(&format!("\\{name} ignored"));
        *current_set &= !mask;
    }
    if !max && current {
        primitive.warning(&format!("implied \\{name} added"));
        *current_set |= mask;
    }
}

fn fix_prefix_set(current_set: &mut i32, min_set: i32, max_set: i32, primitive: &Grob) {
    fix_prefix("virga", VIRGA, current_set, min_set, max_set, primitive);
    fix_prefix("stropha", STROPHA, current_set, min_set, max_set, primitive);
    fix_prefix("inclinatum", INCLINATUM, current_set, min_set, max_set, primitive);
    fix_prefix("auctum", AUCTUM, current_set, min_set, max_set, primitive);
    fix_prefix("descendens", DESCENDENS, current_set, min_set, max_set, primitive);
    fix_prefix("ascendens", ASCENDENS, current_set, min_set, max_set, primitive);
    fix_prefix("oriscus", ORISCUS, current_set, min_set, max_set, primitive);
    fix_prefix("quilisma", QUILISMA, current_set, min_set, max_set, primitive);
    fix_prefix("deminutum", DEMINUTUM, current_set, min_set, max_set, primitive);
    fix_prefix("cavum", CAVUM, current_set, min_set, max_set, primitive);
    fix_prefix("linea", LINEA, current_set, min_set, max_set, primitive);
    // Upstream checks LINEA here, not PES_OR_FLEXA.
    fix_prefix("pes_or_flexa", LINEA, current_set, min_set, max_set, primitive);
}

fn check_and_fix_all_prefixes(primitives: &[Item]) -> R<()> {
    // Check for invalid head modifier combinations.
    for &primitive in primitives {
        let flag = |name: Value, mask: i32| -> R<i32> { Ok(if primitive.get_property_bool(name)? { mask } else { 0 }) };

        // Compute the head prefix set by inspecting the grob properties of
        // the primitive.
        let mut prefix_set = flag(sym!("virga"), VIRGA)?
            | flag(sym!("stropha"), STROPHA)?
            | flag(sym!("inclinatum"), INCLINATUM)?
            | flag(sym!("auctum"), AUCTUM)?
            | flag(sym!("descendens"), DESCENDENS)?
            | flag(sym!("ascendens"), ASCENDENS)?
            | flag(sym!("oriscus"), ORISCUS)?
            | flag(sym!("quilisma"), QUILISMA)?
            | flag(sym!("deminutum"), DEMINUTUM)?
            | flag(sym!("cavum"), CAVUM)?
            | flag(sym!("linea"), LINEA)?
            | flag(sym!("pes-or-flexa"), PES_OR_FLEXA)?;
        let g = primitive.grob();

        // Check: ascendens and descendens exclude each other; same with
        // auctum and deminutum.
        if prefix_set & DESCENDENS != 0 {
            let set = prefix_set & !ASCENDENS;
            fix_prefix_set(&mut prefix_set, set, set, g);
        }
        if prefix_set & AUCTUM != 0 {
            let set = prefix_set & !DEMINUTUM;
            fix_prefix_set(&mut prefix_set, set, set, g);
        }

        // Check: virga, quilisma and oriscus cannot be combined with any
        // other prefix, but may be part of a pes or flexa.
        if prefix_set & VIRGA != 0 {
            fix_prefix_set(&mut prefix_set, VIRGA, VIRGA | PES_OR_FLEXA, g);
        }
        if prefix_set & QUILISMA != 0 {
            fix_prefix_set(&mut prefix_set, QUILISMA, QUILISMA | PES_OR_FLEXA, g);
        }
        if prefix_set & ORISCUS != 0 {
            fix_prefix_set(&mut prefix_set, ORISCUS, ORISCUS | PES_OR_FLEXA, g);
        }

        // Check: auctum is the only valid optional prefix for stropha.
        if prefix_set & STROPHA != 0 {
            fix_prefix_set(&mut prefix_set, STROPHA, STROPHA | AUCTUM, g);
        }

        // Check: inclinatum may be prefixed with auctum or deminutum only.
        if prefix_set & INCLINATUM != 0 {
            fix_prefix_set(&mut prefix_set, INCLINATUM, INCLINATUM | AUCTUM | DEMINUTUM, g);
        }
        // Check: semivocalis (deminutum but not inclinatum) must occur in
        // combination with and only with pes or flexa.
        else if prefix_set & DEMINUTUM != 0 {
            fix_prefix_set(&mut prefix_set, DEMINUTUM | PES_OR_FLEXA, DEMINUTUM | PES_OR_FLEXA, g);
        }

        // Check: cavum and linea (either or both) may be applied only upon
        // core punctum.
        if prefix_set & (CAVUM | LINEA) != 0 {
            fix_prefix_set(&mut prefix_set, 0, CAVUM | LINEA, g);
        }

        // All other combinations should be valid (unless I made a
        // mistake).

        primitive.set_property(sym!("prefix-set"), Value::int(prefix_set as i64))?;
    }
    Ok(())
}

/// Marks those heads that participate in a pes or flexa.
fn provide_context_info(primitives: &[Item]) -> R<()> {
    const FUNCTION: &str = "provide_context_info";
    let mut prev_primitive: Option<Item> = None;
    let mut prev_prefix_set = 0;
    let mut prev_context_info = 0;
    let mut prev_pitch = 0;

    for (i, &primitive) in primitives.iter().enumerate() {
        let event_cause = non_null(primitive.event_cause()?, FUNCTION, "the event of a ligature primitive")?;
        let mut context_info = 0;
        let pitch =
            non_null(event_cause.get_property(sym!("pitch")).downcast::<Pitch>(), FUNCTION, "the pitch of a ligature primitive")?.steps();
        let prefix_set = primitive.get_property_int(sym!("prefix-set"), 0)?;

        if prefix_set & PES_OR_FLEXA != 0 {
            if i == 0 {
                // A ligature may not start with the 2nd head of a pes or
                // flexa.
                primitive.warning("cannot apply `\\~' on first head of ligature");
            } else if pitch > prev_pitch {
                // pes
                prev_context_info |= PES_LOWER;
                context_info |= PES_UPPER;
            } else if pitch < prev_pitch {
                // flexa
                prev_context_info |= FLEXA_LEFT;
                context_info |= FLEXA_RIGHT;
            } else {
                primitive.warning("cannot apply `\\~' on heads with identical pitch");
            }
        }
        if prev_prefix_set & DEMINUTUM != 0 {
            context_info |= AFTER_DEMINUTUM;
        }

        if let Some(prev_primitive) = prev_primitive {
            prev_primitive.set_property(sym!("context-info"), Value::int(prev_context_info as i64))?;
        }
        prev_primitive = Some(primitive);
        prev_prefix_set = prefix_set;
        prev_context_info = context_info;
        prev_pitch = pitch;
    }
    if let Some(prev_primitive) = prev_primitive {
        prev_primitive.set_property(sym!("context-info"), Value::int(prev_context_info as i64))?;
    }
    Ok(())
}

impl GregorianLigatureEngraver {
    pub fn new() -> GregorianLigatureEngraver {
        GregorianLigatureEngraver { base: CoherentLigatureEngraver::new(), pes_or_flexa_req: Cell::new(None) }
    }

    pub fn listen_pes_or_flexa(&self, ev: &'static Prob) {
        assign_event_once(&self.pes_or_flexa_req, ev);
    }

    /// `build_ligature`, the override of the virtual function of
    /// `Coherent_ligature_engraver`; `derived` is the concrete engraver.
    pub fn build_ligature(
        &self,
        tr: &'static Translator,
        derived: &dyn GregorianLigatureEngraverImpl,
        ligature: Spanner,
        primitives: &[Item],
    ) -> R<()> {
        // Apply style-independent checking and transformation.
        check_and_fix_all_prefixes(primitives)?;
        provide_context_info(primitives)?;

        // Apply style-specific transformation (including line-up).
        derived.transform_heads(tr, ligature, primitives)
    }

    /// `stop_translation_timestep`; `derived` is the concrete engraver.
    pub fn stop_translation_timestep(&self, tr: &'static Translator, derived: &dyn LigatureEngraverImpl) -> R<()> {
        self.base.base.stop_translation_timestep(tr, derived)?;
        self.pes_or_flexa_req.set(None);
        Ok(())
    }
}
