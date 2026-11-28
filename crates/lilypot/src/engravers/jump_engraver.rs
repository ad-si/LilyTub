//! lily/jump-engraver.cc
//!
//! Creates marks such as "D.C. al Fine" outside the system.

use std::any::Any;
use std::cell::Cell;

use lilypot_scheme::{R, Value, apply, number, sym};

use crate::context::Context;
use crate::engraver::make_item;
use crate::font::text_interface;
use crate::grob::{Item, grob_list_to_grob_array, vsize_to_scm};
use crate::mark_engraver::get_current_performance_mark_text;
use crate::prob::{Prob, assign_event_once};
use crate::scm::to_bool;
use crate::translator::{Translator, TranslatorImpl, add_translator};
use crate::translator_listeners;

pub struct JumpEngraver {
    first_time: Cell<bool>,
    printed_fine: Cell<bool>,
    final_fine_text_visibility: Cell<bool>,
    ad_hoc_jump_text: Cell<Option<Item>>,
    ds_text: Cell<Option<Item>>,
    fine_text: Cell<Option<Item>>,
    ad_hoc_jump_ev: Cell<Option<&'static Prob>>,
    ds_ev: Cell<Option<&'static Prob>>,
    fine_ev: Cell<Option<&'static Prob>>,
}

/// `from_scm<size_t> (v, 0)`: only a non-negative exact integer counts.
fn to_size(v: Value) -> usize {
    if !number::is_exact_integer(v) {
        return 0;
    }
    number::to_i64(v).and_then(|n| usize::try_from(n).ok()).unwrap_or(0)
}

impl JumpEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(JumpEngraver {
            first_time: Cell::new(true),
            printed_fine: Cell::new(false),
            final_fine_text_visibility: Cell::new(false),
            ad_hoc_jump_text: Cell::new(None),
            ds_text: Cell::new(None),
            fine_text: Cell::new(None),
            ad_hoc_jump_ev: Cell::new(None),
            ds_ev: Cell::new(None),
            fine_ev: Cell::new(None),
        }))
    }

    fn listen_ad_hoc_jump(&self, _tr: &'static Translator, ev: &'static Prob) -> R<()> {
        assign_event_once(&self.ad_hoc_jump_ev, ev);
        Ok(())
    }

    fn listen_dal_segno(&self, _tr: &'static Translator, ev: &'static Prob) -> R<()> {
        assign_event_once(&self.ds_ev, ev);
        Ok(())
    }

    fn listen_fine(&self, _tr: &'static Translator, ev: &'static Prob) -> R<()> {
        assign_event_once(&self.fine_ev, ev);
        Ok(())
    }
}

fn listeners() -> Value {
    translator_listeners!(JumpEngraver, "Jump_engraver";
        "ad_hoc_jump" => listen_ad_hoc_jump,
        "dal_segno" => listen_dal_segno,
        "fine" => listen_fine,
    )
}

impl TranslatorImpl for JumpEngraver {
    fn class_name(&self) -> &'static str {
        "Jump_engraver"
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

    fn start_translation_timestep(&self, _tr: &'static Translator) -> R<()> {
        self.fine_text.set(None);
        Ok(())
    }

    fn process_music(&self, tr: &'static Translator) -> R<()> {
        if let Some(ad_hoc_jump_ev) = self.ad_hoc_jump_ev.get() {
            let text = make_item(tr, "JumpScript", ad_hoc_jump_ev.value())?;
            self.ad_hoc_jump_text.set(Some(text));

            let m = ad_hoc_jump_ev.get_property(sym!("text"));
            if text_interface::is_markup(m)? {
                text.set_property(sym!("text"), m)?;
            } else {
                ad_hoc_jump_ev.warning("jump text must be a markup object");
            }
        }

        if let Some(ds_ev) = self.ds_ev.get() {
            let ds_text = make_item(tr, "JumpScript", ds_ev.value())?;
            self.ds_text.set(Some(ds_text));

            // D.S. goes to the most recent segno mark.  This would not be
            // correct for nested segno repeats, which are not supported.
            let mut body_start_markup = Value::FALSE; // D.C.
            let segno_count = to_size(tr.get_property(sym!("segnoMarkCount")));
            if segno_count > 0 {
                let proc = tr.get_property(sym!("segnoMarkFormatter"));
                if proc.is_procedure() {
                    body_start_markup = apply(proc, &[vsize_to_scm(segno_count), tr.context().value()])?;
                }
            }

            let mut body_end_markup = Value::FALSE;
            let mut next_markup = Value::FALSE;
            let alt_num = to_size(ds_ev.get_property(sym!("alternative-number")));
            if alt_num > 0 {
                // Assuming that the coda marks of the current group of
                // alternatives are sequential, this is the sequence number
                // of the first one.  The unsigned subtraction wraps around
                // as upstream's does.
                let mut coda_mark_count = to_size(tr.get_property(sym!("codaMarkCount")));
                coda_mark_count = coda_mark_count.wrapping_sub(alt_num - 1);
                let proc = tr.get_property(sym!("codaMarkFormatter"));
                if proc.is_procedure() {
                    body_end_markup = apply(proc, &[vsize_to_scm(coda_mark_count), tr.context().value()])?;
                }

                next_markup = get_current_performance_mark_text(tr.context())?;
                // The mark text may be () like a failed property lookup,
                // but the formatter expects either markup or #f.
                if next_markup.is_nil() {
                    next_markup = Value::FALSE;
                }
            }

            if next_markup.is_false() && self.printed_fine.get() {
                // "al Fine" is printed if there was a "Fine" at any prior
                // point.  This heuristic might not be correct in scores
                // with multiple segno repeats.
                body_end_markup = tr.get_property(sym!("fineText"));
            }

            let mut m = Value::NIL;
            let proc = tr.get_property(sym!("dalSegnoTextFormatter"));
            if proc.is_procedure() {
                let count = ds_ev.get_property(sym!("return-count"));
                let count = if number::is_exact_integer(count) && number::to_i64(count).is_some() { count } else { Value::int(1) };
                m = apply(proc, &[tr.context().value(), count, Value::list(&[body_start_markup, body_end_markup, next_markup])])?;
            }

            if text_interface::is_markup(m)? {
                ds_text.set_property(sym!("text"), m)?;
            } else {
                ds_ev.warning("jump text must be a markup object");
            }
        }

        if let Some(fine_ev) = self.fine_ev.get() {
            let fine_text = make_item(tr, "JumpScript", fine_ev.value())?;
            self.fine_text.set(Some(fine_text));
            let m = tr.get_property(sym!("fineText"));
            if text_interface::is_markup(m)? {
                fine_text.set_property(sym!("text"), m)?;
            } else {
                fine_ev.warning("jump text must be a markup object");
            }

            // Whether this is the last time step is not known yet; if it
            // is, finalFineTextVisibility has to be honoured.
            self.final_fine_text_visibility.set(to_bool(tr.get_property(sym!("finalFineTextVisibility"))));
        }
        Ok(())
    }

    fn stop_translation_timestep(&self, tr: &'static Translator) -> R<()> {
        let mut staves_found = None;
        for text in [self.ds_text.get(), self.fine_text.get(), self.ad_hoc_jump_text.get()].into_iter().flatten() {
            let staves_found = *staves_found.get_or_insert_with(|| tr.get_property(sym!("stavesFound")));
            text.set_object(sym!("side-support-elements"), grob_list_to_grob_array(staves_found));
        }

        if self.fine_ev.get().is_some() {
            self.printed_fine.set(true);
        }

        self.ds_ev.set(None);
        self.ds_text.set(None);
        self.fine_ev.set(None);
        self.first_time.set(false);
        self.ad_hoc_jump_ev.set(None);
        self.ad_hoc_jump_text.set(None);
        Ok(())
    }

    fn finalize(&self, _tr: &'static Translator) -> R<()> {
        // By default, "Fine" is not printed at the written end of the
        // music.  These cases are noteworthy:
        //
        // * Repeats have been unfolded.  No other repeat notation remains,
        //   so leaving "Fine" would look strange.
        //
        // * It is more convenient to code an optionally unfoldable piece as
        //       \repeat volta 2 { ... } \fine
        //   than
        //       \repeat volta 2 { ... \volta 2 \unfolded \bar "|." }
        if let Some(fine_text) = self.fine_text.get()
            && !self.final_fine_text_visibility.get()
        {
            fine_text.suicide();
            self.fine_text.set(None);
        }
        Ok(())
    }
}

pub(crate) fn init() {
    add_translator("Jump_engraver", listeners(), JumpEngraver::create);
}
