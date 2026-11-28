//! lily/coherent-ligature-engraver.cc
//! (lily/include/coherent-ligature-engraver.hh)
//!
//! STAND-IN: this file belongs to another porter's list.  It exists here
//! so that the engravers derived from `Coherent_ligature_engraver` in this
//! work package (Gregorian, Kievan and Mensural ligature engravers)
//! compile; it shows the interface they are written against.
//!
//! The abstract `Coherent_ligature_engraver` is the common base of the
//! ligature engravers that produce a single connected object of fixed
//! width.  It puts all grobs of a ligature into one paper column and
//! leaves building the ligature to the concrete engraver.

use lilytub_scheme::{R, Value, sym};

use crate::engraver::non_null;
use crate::engravers::ligature_engraver::LigatureEngraver;
use crate::geometry::Axis;
use crate::grob::{Item, PaperColumn, Spanner, extract_grob_set};
use crate::layout::staff_symbol_referencer;
use crate::pitch::Pitch;
use crate::translator::Translator;

/// The pure virtual function of `Coherent_ligature_engraver`.
pub trait CoherentLigatureEngraverImpl {
    /// Builds the ligature by transforming the array of note heads.
    fn build_ligature(&self, tr: &'static Translator, ligature: Spanner, primitives: &[Item]) -> R<()>;
}

/// The state of `Coherent_ligature_engraver`: that of its base class.
#[derive(Default)]
pub struct CoherentLigatureEngraver {
    pub base: LigatureEngraver,
}

/// Moves the grobs in the column of `item` that belong to its staff into
/// `target_column`, shifted by `offset`.
///
/// FIXME upstream: this is very ugly.  Instead of moving items around
/// between columns, exact spacing constraints should be set between these
/// columns.  It also changes some grob relationships by setting the parent
/// of all these grobs to the paper column, e.g. disconnecting Dots from
/// their DotColumn.  The engravers rely on this.
///
/// (A virtual member function upstream, which no engraver overrides.)
pub fn move_related_items_to_column(item: Item, target_column: Option<PaperColumn>, offset: f64) -> R<()> {
    let source_column = item.get_column();
    let staff_symbol = staff_symbol_referencer::get_staff_symbol(item.grob())?;
    let elements = extract_grob_set(source_column.map(PaperColumn::grob), sym!("elements"))?;

    for &sibling in elements.iter().rev() {
        if staff_symbol_referencer::get_staff_symbol(sibling)? != staff_symbol {
            // The sibling is from a staff different than that of the item
            // of interest.
            continue;
        }

        sibling.set_x_parent(target_column.map(PaperColumn::grob));
        sibling.translate_axis(offset, Axis::X);
    }
    Ok(())
}

/// The steps of the pitch of the event that caused a primitive; upstream
/// takes the event and its pitch for granted.
fn pitch_steps(primitive: Item) -> R<i32> {
    const FUNCTION: &str = "calc_delta_pitches";
    let cause = non_null(primitive.event_cause()?, FUNCTION, "the event of a ligature primitive")?;
    let pitch = non_null(cause.get_property(sym!("pitch")).downcast::<Pitch>(), FUNCTION, "the pitch of a ligature primitive")?;
    Ok(pitch.steps())
}

fn calc_delta_pitches(primitives: &[Item]) -> R<()> {
    let Some((&first, rest)) = primitives.split_first() else { return Ok(()) };
    let mut prev_pitch = pitch_steps(first)?;
    let mut prev_item = first;
    for &primitive in rest {
        let pitch = pitch_steps(primitive)?;
        prev_item.set_property(sym!("delta-position"), Value::int((pitch - prev_pitch) as i64))?;
        prev_pitch = pitch;
        prev_item = primitive;
    }
    prev_item.set_property(sym!("delta-position"), Value::int(0))
}

impl CoherentLigatureEngraver {
    pub fn new() -> CoherentLigatureEngraver {
        CoherentLigatureEngraver::default()
    }

    /// `typeset_ligature`, the override of the virtual function of
    /// `Ligature_engraver`; `derived` is the concrete engraver.
    pub fn typeset_ligature(
        &self,
        tr: &'static Translator,
        derived: &dyn CoherentLigatureEngraverImpl,
        ligature: Spanner,
        primitives: &[Item],
    ) -> R<()> {
        // Compute some commonly needed context info stored as grob
        // properties.
        calc_delta_pitches(primitives)?;

        // Prepare the ligature for typesetting.
        derived.build_ligature(tr, ligature, primitives)?;
        self.collect_accidentals(ligature, primitives);
        Ok(())
    }

    /// TODO upstream: collect all accidentals that occur within the
    /// ligature and place them at its left (not in Kievan notation, where
    /// the B-flat prints immediately before its note head).
    fn collect_accidentals(&self, _ligature: Spanner, _primitives: &[Item]) {}
}
