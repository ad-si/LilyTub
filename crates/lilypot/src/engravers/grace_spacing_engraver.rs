//! lily/grace-spacing-engraver.cc

use std::any::Any;
use std::cell::Cell;

use lilypot_scheme::{R, Value, sym};

use crate::context::Context;
use crate::engraver::{make_spanner, non_null};
use crate::geometry::{LEFT, RIGHT};
use crate::grob::{Grob, Spanner, pointer_group_interface};
use crate::moment::Moment;
use crate::translator::{Translator, TranslatorImpl, add_translator};

pub struct GraceSpacingEngraver {
    last_moment: Cell<Moment>,
    grace_spacing: Cell<Option<Spanner>>,
}

impl GraceSpacingEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(GraceSpacingEngraver { last_moment: Cell::new(Moment::ZERO), grace_spacing: Cell::new(None) }))
    }
}

impl TranslatorImpl for GraceSpacingEngraver {
    fn class_name(&self) -> &'static str {
        "Grace_spacing_engraver"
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

    fn process_music(&self, tr: &'static Translator) -> R<()> {
        let now = tr.now_mom();
        let last_moment = self.last_moment.get();
        if last_moment.grace_part.is_zero() && !now.grace_part.is_zero() {
            self.grace_spacing.set(Some(make_spanner(tr, "GraceSpacing", Value::NIL)?));
        }

        if let Some(grace_spacing) = self.grace_spacing.get()
            && (!now.grace_part.is_zero() || !last_moment.grace_part.is_zero())
        {
            let column = Grob::unsmob(tr.get_property(sym!("currentMusicalColumn")));
            let column = non_null(column, "Grace_spacing_engraver::process_music", "currentMusicalColumn")?;
            pointer_group_interface::add_grob(grace_spacing.grob(), sym!("columns"), column)?;

            column.set_object(sym!("grace-spacing"), grace_spacing.self_scm());

            if grace_spacing.get_bound(LEFT)?.is_none() {
                grace_spacing.set_bound(LEFT, column)?;
            } else {
                grace_spacing.set_bound(RIGHT, column)?;
            }
        }
        Ok(())
    }

    fn stop_translation_timestep(&self, tr: &'static Translator) -> R<()> {
        self.last_moment.set(tr.now_mom());

        if self.last_moment.get().grace_part.is_zero() {
            self.grace_spacing.set(None);
        }
        Ok(())
    }
}

pub(crate) fn init() {
    add_translator("Grace_spacing_engraver", Value::NIL, GraceSpacingEngraver::create);
}
