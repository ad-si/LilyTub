//! lily/vertical-align-engraver.cc

use std::any::Any;
use std::cell::Cell;

use lilytub_scheme::hashtable::{Mode, make_table, table_ref, table_set};
use lilytub_scheme::{R, Value, number, sym};

use crate::context::Context;
use crate::engraver::{GrobInfo, lookup_acknowledger, make_spanner, property_grob};
use crate::engraver_acknowledgers;
use crate::geometry::{DOWN, Direction, LEFT, RIGHT, START, UP};
use crate::grob::{Grob, GrobArray, Spanner, pointer_group_interface};
use crate::layout::align_interface;
use crate::scm::to_bool;
use crate::translator::{Translator, TranslatorImpl, add_translator};
use crate::warn;

// TODO upstream: consider splitting out a Staff_grouper_engraver.  The
// code paths for `top_level` being true or false share very little.
pub struct VerticalAlignEngraver {
    valign: Cell<Option<Spanner>>,
    /// From context id to the axis group of the context; `()` before
    /// `initialize` and once the engraver has found itself ignored.
    id_to_group_hashtab: Cell<Value>,
    top_level: Cell<bool>,
}

/// The error for a use of `valign_` where upstream does not check it.
fn no_valign<T>() -> R<T> {
    lilytub_scheme::error::misc(
        "Vertical_align_engraver",
        "axis group acknowledged before the alignment was created: GNU LilyPond dereferences a null pointer",
        &[],
    )
}

impl VerticalAlignEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(VerticalAlignEngraver {
            valign: Cell::new(None),
            id_to_group_hashtab: Cell::new(Value::NIL),
            top_level: Cell::new(false),
        }))
    }

    fn acknowledge_hara_kiri_group_spanner(&self, _tr: &'static Translator, i: GrobInfo) -> R<()> {
        let hashtab = self.id_to_group_hashtab.get();
        if hashtab.is_nil() {
            return Ok(());
        }

        if self.top_level.get() {
            let origin_ctx = i.origin_engraver().context();
            let id = origin_ctx.id_string();

            table_set(hashtab, Value::string(id), i.grob().self_scm(), Mode::Equal);

            let before_id = origin_ctx.get_property(sym!("alignAboveContext"));
            let after_id = origin_ctx.get_property(sym!("alignBelowContext"));

            let Some(valign) = self.valign.get() else { return no_valign() };
            align_interface::add_element(valign.grob(), i.grob())?;

            if before_id.is_nil() && after_id.is_nil() {
                return Ok(());
            }

            let before = table_ref(hashtab, before_id, Mode::Equal).unwrap_or(Value::FALSE);
            let after = table_ref(hashtab, after_id, Mode::Equal).unwrap_or(Value::FALSE);

            if before == Value::FALSE && after == Value::FALSE {
                if let Some(before_id) = before_id.as_string() {
                    warn::warning(&format!("alignAboveContext not found: {before_id}"), "");
                } else {
                    // `from_scm<std::string>` asserts that it gets a string.
                    let Some(after_id) = after_id.as_string() else {
                        return lilytub_scheme::error::misc(
                            "Vertical_align_engraver::acknowledge_hara_kiri_group_spanner",
                            "alignBelowContext is not a string: ~s (GNU LilyPond fails an assertion)",
                            &[after_id],
                        );
                    };
                    warn::warning(&format!("alignBelowContext not found: {after_id}"), "");
                }
                return Ok(());
            }

            let before_grob = Grob::unsmob(before);
            let after_grob = Grob::unsmob(after);

            // `Align_interface::add_element` has made the array.
            let Some(ga) = GrobArray::unsmob(valign.get_object(sym!("elements"))?) else {
                return lilytub_scheme::error::misc(
                    "Vertical_align_engraver::acknowledge_hara_kiri_group_spanner",
                    "the alignment has no elements: GNU LilyPond dereferences a null pointer",
                    &[],
                );
            };
            // Quirk: if neither grob is found among the elements, the new
            // one is not put back.
            let mut placed: Option<(&'static Grob, Direction)> = None;
            {
                let mut arr = ga.array_reference_mut();
                let Some(added) = arr.pop() else {
                    return lilytub_scheme::error::misc(
                        "Vertical_align_engraver::acknowledge_hara_kiri_group_spanner",
                        "the alignment has no elements: GNU LilyPond reads past the end of a vector",
                        &[],
                    );
                };
                for i in 0..arr.len() {
                    if Some(arr[i]) == before_grob {
                        arr.insert(i, added);
                        placed = Some((added, DOWN));
                        break;
                    } else if Some(arr[i]) == after_grob {
                        arr.insert(i + 1, added);
                        placed = Some((added, UP));
                        break;
                    }
                }
            }
            // The staff affinity is set only if there is one already, so
            // as not to give one to things that do not want it (like
            // staves).
            if let Some((added, affinity)) = placed
                && number::is_number(added.get_property(sym!("staff-affinity"))?)
            {
                added.set_property(sym!("staff-affinity"), affinity.to_value())?;
            }
        } else {
            let Some(valign) = self.valign.get() else { return no_valign() };
            pointer_group_interface::add_grob(valign.grob(), sym!("elements"), i.grob())?;
            if Grob::unsmob(i.grob().get_object(sym!("staff-grouper"))?).is_none() {
                i.grob().set_object(sym!("staff-grouper"), valign.self_scm());
            }
        }
        Ok(())
    }

    fn acknowledge_outside_staff(&self, tr: &'static Translator, i: GrobInfo) -> R<()> {
        // Otherwise `valign` is no staff grouper.
        if !self.top_level.get() {
            match self.valign.get() {
                Some(valign) => {
                    // Claim outside-staff grobs created by engravers in
                    // this immediate context.
                    if std::ptr::eq(i.origin_engraver().context(), tr.context()) {
                        i.grob().set_y_parent(Some(valign.grob()));
                    }
                }
                None => warn::programming_error("cannot claim outside-staff grob before creating staff grouper", ""),
            }
        }
        Ok(())
    }
}

impl TranslatorImpl for VerticalAlignEngraver {
    fn class_name(&self) -> &'static str {
        "Vertical_align_engraver"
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
        let table = engraver_acknowledgers!(VerticalAlignEngraver, "Vertical_align_engraver";
            "hara_kiri_group_spanner" => acknowledge_hara_kiri_group_spanner,
            "outside_staff" => acknowledge_outside_staff,
        );
        lookup_acknowledger(table, sym)
    }

    fn initialize(&self, _tr: &'static Translator) -> R<()> {
        self.id_to_group_hashtab.set(make_table());
        Ok(())
    }

    fn process_music(&self, tr: &'static Translator) -> R<()> {
        if self.valign.get().is_none() && !self.id_to_group_hashtab.get().is_nil() {
            if to_bool(tr.get_property(sym!("hasAxisGroup"))) {
                warn::warning("Ignoring Vertical_align_engraver in VerticalAxisGroup", "");
                self.id_to_group_hashtab.set(Value::NIL);
                return Ok(());
            }

            self.top_level.set(to_bool(tr.get_property(sym!("topLevelAlignment"))));

            let valign = make_spanner(tr, if self.top_level.get() { "VerticalAlignment" } else { "StaffGrouper" }, Value::NIL)?;
            self.valign.set(Some(valign));
            let col = property_grob(tr, sym!("currentCommandColumn"))?;
            valign.set_bound(LEFT, col)?;
        }
        Ok(())
    }

    fn finalize(&self, tr: &'static Translator) -> R<()> {
        if let Some(valign) = self.valign.get() {
            let col = property_grob(tr, sym!("currentCommandColumn"))?;
            valign.set_bound(RIGHT, col)?;
            self.valign.set(None);
        }
        Ok(())
    }
}

pub(crate) fn init() {
    add_translator("Vertical_align_engraver", Value::NIL, VerticalAlignEngraver::create);
}
